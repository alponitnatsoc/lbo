//! The one way to change state files: under one lock, each file replaced whole, and several files together or not at
//! all. The new files are written next to the old ones first, so a full disk or a folder that refuses them changes
//! nothing. A change of several files then gets a journal; if the command is killed while it moves the files into
//! place, the next command that takes the lock finishes the work.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::Failure;
use crate::secrets::hide;
use crate::folders::Folders;
use crate::lock;
use crate::model;
use crate::process::is_gone;

/// The exit code for "not now": nothing is wrong and nothing was changed, and the same command can succeed later. Another
/// command holds the lock (loop.sh tries again), or `start` has no room for one more agent.
pub const BUSY: u8 = 75;

/// How long to wait for the lock. Tests shorten it.
pub fn patience() -> Duration {
    let given = std::env::var("LBO_LOCK_WAIT_MS").ok().and_then(|wait| wait.parse().ok());
    Duration::from_millis(given.unwrap_or(60_000))
}

/// Holds the lock while it lives, unless the lock belongs to the lbo command that called this one.
pub struct Store {
    home: PathBuf,
    own_lock: bool,
}

/// Files to replace together: path and new content.
#[derive(Default)]
pub struct Change {
    files: Vec<(PathBuf, String)>,
}

impl Change {
    pub fn json(mut self, path: PathBuf, value: &impl Serialize) -> Result<Change, Failure> {
        let mut text = serde_json::to_string_pretty(value)
            .map_err(|e| Failure::new(1, format!("cannot write {}: {e}", path.display())))?;
        text.push('\n');
        self.files.push((path, text));
        Ok(self)
    }

    pub fn text(mut self, path: PathBuf, text: String) -> Change {
        self.files.push((path, text));
        self
    }

    /// Adds records to a file with one JSON value per line. What is there stays as it is, damaged lines included.
    pub fn append(self, path: PathBuf, records: &[impl Serialize]) -> Result<Change, Failure> {
        let mut text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            Err(e) => return Err(Failure::new(5, format!("cannot read {}: {e}", path.display()))),
        };
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        for record in records {
            let line = serde_json::to_string(record)
                .map_err(|e| Failure::new(1, format!("cannot write {}: {e}", path.display())))?;
            text.push_str(&line);
            text.push('\n');
        }
        Ok(self.text(path, text))
    }
}

impl Store {
    pub fn open(folders: &Folders) -> Result<Store, Failure> {
        Store::open_within(folders, patience())
    }

    pub fn open_within(folders: &Folders, patience: Duration) -> Result<Store, Failure> {
        Store::open_home(&folders.home, patience)
    }

    fn open_home(home: &Path, patience: Duration) -> Result<Store, Failure> {
        let own_lock = take_lock(home, std::process::id(), patience)?;
        let store = Store { home: home.to_path_buf(), own_lock };
        store.finish_interrupted()?;
        Ok(store)
    }

    /// Replaces the files of a change, all or none. After a failure every file is as it was, unless putting one back
    /// failed too: then the journal stays, and the next command finishes the change.
    pub fn save(&self, change: Change) -> Result<(), Failure> {
        let files: Vec<(PathBuf, String)> = change.files.into_iter().map(|(path, text)| (path, hide(&text).into_owned())).collect();
        let several = files.len() > 1;
        let mut writes = Writes::default();
        let prepared = stage_all(&files).and_then(|()| if several { self.write_journal(&files, &mut writes) } else { Ok(()) });
        if let Err(failure) = prepared {
            discard(&files);
            return Err(failure);
        }
        let mut replaced: Vec<(&PathBuf, Option<Vec<u8>>)> = Vec::new();
        for (path, _) in &files {
            let old = match contents(path).and_then(|old| writes.replace(path).map(|()| old)) {
                Ok(old) => old,
                Err(mut failure) => {
                    discard(&files);
                    if replaced.iter().rev().any(|(path, old)| put_back(path, old).is_err()) {
                        failure.message.push_str(". The change is half made; the next lbo command that can write finishes it");
                    } else if several {
                        let _ = self.remove_journal();
                    }
                    return Err(failure);
                }
            };
            replaced.push((path, old));
        }
        if several { self.remove_journal() } else { Ok(()) }
    }

    fn write_journal(&self, files: &[(PathBuf, String)], writes: &mut Writes) -> Result<(), Failure> {
        let entries: BTreeMap<String, &String> =
            files.iter().map(|(path, text)| (path.to_string_lossy().into_owned(), text)).collect();
        let text = serde_json::to_string(&entries).map_err(|e| Failure::new(1, format!("cannot write the journal: {e}")))?;
        let journal = self.journal();
        stage(&journal, text.as_bytes()).and_then(|()| writes.replace(&journal)).inspect_err(|_| {
            let _ = fs::remove_file(temporary(&journal));
        })
    }

    /// Copies the files of a change whose command was killed. Copying one again does no harm.
    fn finish_interrupted(&self) -> Result<(), Failure> {
        if !self.journal().exists() {
            return Ok(());
        }
        let files: BTreeMap<PathBuf, String> = model::read(&self.journal())?;
        let mut writes = Writes::default();
        // A project folder that was deleted since then has nothing left to finish.
        for (path, text) in files.iter().filter(|(path, _)| path.parent().is_some_and(Path::is_dir)) {
            stage(path, text.as_bytes())?;
            writes.replace(path)?;
        }
        self.remove_journal()
    }

    fn journal(&self) -> PathBuf {
        self.home.join(".unfinished.json")
    }

    fn remove_journal(&self) -> Result<(), Failure> {
        let journal = self.journal();
        fs::remove_file(&journal).map_err(|e| Failure::new(1, format!("cannot remove {}: {e}", journal.display())))
    }
}

/// Finishes the change of a killed command. lbo.sh calls it before it reads any state itself, or it would see half of
/// that change.
pub fn settle(home: &Path) -> Result<(), Failure> {
    Store::open_home(home, patience()).map(drop)
}

impl Drop for Store {
    fn drop(&mut self) {
        let lock = lock_path(&self.home);
        if self.own_lock && holder(&lock) == Some(std::process::id().to_string()) {
            let _ = fs::remove_file(lock);
        }
    }
}

/// Where a file's new content waits. Under the lock there is one writer, so the name can be fixed: what a killed command
/// leaves is used again by the next write.
fn temporary(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Writes the new content next to the file, and makes its folder when that is missing.
fn stage(path: &Path, text: &[u8]) -> Result<(), Failure> {
    let write = || -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut file = File::create(temporary(path))?;
        file.write_all(text)?;
        file.sync_all()
    };
    write().map_err(|e| cannot_write(path, &e))
}

fn stage_all(files: &[(PathBuf, String)]) -> Result<(), Failure> {
    files.iter().try_for_each(|(path, text)| stage(path, text.as_bytes()))
}

fn discard(files: &[(PathBuf, String)]) {
    for (path, _) in files {
        let _ = fs::remove_file(temporary(path)); // it may be in place already, or never written
    }
}

/// What a file holds now; None when it does not exist.
fn contents(path: &Path) -> Result<Option<Vec<u8>>, Failure> {
    match fs::read(path) {
        Ok(old) => Ok(Some(old)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(cannot_write(path, &e)),
    }
}

fn put_back(path: &Path, old: &Option<Vec<u8>>) -> Result<(), Failure> {
    match old {
        Some(old) => {
            stage(path, old)?;
            fs::rename(temporary(path), path).map_err(|e| cannot_write(path, &e))
        }
        None => fs::remove_file(path).map_err(|e| cannot_write(path, &e)),
    }
}

/// Moves staged files into place one by one, and counts them for LBO_STOP_AFTER_WRITES.
#[derive(Default)]
struct Writes(u32);

impl Writes {
    fn replace(&mut self, path: &Path) -> Result<(), Failure> {
        fs::rename(temporary(path), path).map_err(|e| cannot_write(path, &e))?;
        self.0 += 1;
        // Tests stop a command between two files this way; like `kill -9`, it leaves the lock and the journal.
        if std::env::var("LBO_STOP_AFTER_WRITES").is_ok_and(|count| count == self.0.to_string()) {
            std::process::exit(137);
        }
        Ok(())
    }
}

fn cannot_write(path: &Path, error: &std::io::Error) -> Failure {
    Failure::new(1, format!("cannot write {}: {error}. If a sandbox refused it, report BLOCKED: sandbox", path.display()))
}

fn lock_path(home: &Path) -> PathBuf {
    home.join(".lock")
}

/// The lock is a link that names its holder's process id, so taking it and saying who has it are one step.
/// lbo.sh takes it through `lbo-core lock <pid>`, so there is one version of these rules.
/// False when the lbo command that called this one already holds it.
pub fn take_lock(home: &Path, pid: u32, patience: Duration) -> Result<bool, Failure> {
    let lock = lock_path(home);
    let shared = lock::shared_with_caller(home);
    let deadline = Instant::now() + patience;
    fs::create_dir_all(home).map_err(|e| cannot_write(home, &e))?;
    loop {
        match symlink(pid.to_string(), &lock) {
            Ok(()) => return Ok(true),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(cannot_write(&lock, &e)),
        }
        let holder = holder(&lock);
        if holder.is_some() && holder == shared {
            return Ok(false);
        }
        if holder.as_deref().is_some_and(is_dead) {
            clear_dead(home, &lock)?;
            continue;
        }
        if Instant::now() >= deadline {
            return Err(Failure::new(
                BUSY,
                format!(
                    "another lbo command (pid {}) has been writing the state for over a minute; nothing was changed. Try again; if no lbo command is running, remove {}",
                    holder.as_deref().unwrap_or("unknown"),
                    lock.display()
                ),
            ));
        }
        sleep(Duration::from_millis(25));
    }
}

fn holder(lock: &Path) -> Option<String> {
    Some(fs::read_link(lock).ok()?.to_string_lossy().into_owned())
}

/// One command at a time clears a dead lock, or a second could remove the lock a third has just taken. The system
/// itself frees the guard when its holder is killed, so it can never be left behind.
/// The lock is read again after its holder is found dead: a holder that finished in between has removed its lock, and
/// what is there now belongs to another command. A lock that still names a dead process can only be removed here.
fn clear_dead(home: &Path, lock: &Path) -> Result<(), Failure> {
    let path = home.join(".lock.guard");
    let guard = File::create(&path).map_err(|e| cannot_write(&path, &e))?;
    guard.lock().map_err(|e| cannot_write(&path, &e))?;
    let named = holder(lock);
    if named.as_deref().is_some_and(is_dead) && holder(lock) == named {
        fs::remove_file(lock).map_err(|e| cannot_write(lock, &e))?;
    }
    let _ = fs::remove_file(home.join(".lock.takeover")); // left by a command of 0.8.1 or older that was killed
    Ok(())
}

/// Whether no lbo command runs under this process id any more; the system may have given the number to another program.
fn is_dead(pid: &str) -> bool {
    if pid.parse::<u32>().is_err() || is_gone(pid) {
        return true;
    }
    match Command::new("ps").args(["-o", "command=", "-p", pid]).stdin(Stdio::null()).output() {
        Ok(answer) if answer.status.success() => {
            let command = String::from_utf8_lossy(&answer.stdout).into_owned();
            !command.trim().is_empty() && !command.contains("lbo")
        }
        _ => false, // cannot tell: leave it to the person
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_that_another_command_has_now_stays() {
        let home = std::env::temp_dir().join(format!("lbo-core-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let store = Store::open_home(&home, Duration::ZERO).ok().unwrap();
        fs::remove_file(lock_path(&home)).unwrap();
        symlink("1", lock_path(&home)).unwrap();
        drop(store);
        assert_eq!(holder(&lock_path(&home)).as_deref(), Some("1"));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_failed_replacement_puts_back_the_files_before_it() {
        let home = std::env::temp_dir().join(format!("lbo-core-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let [old, new, refused] = ["old", "new", "refused"].map(|name| home.join(name));
        fs::create_dir_all(refused.join("a folder, which no file can replace")).unwrap();
        fs::write(&old, "before").unwrap();
        {
            let store = Store { home: home.clone(), own_lock: false };
            let change = [&old, &new, &refused].into_iter().fold(Change::default(), |c, path| c.text(path.clone(), "after".to_string()));
            assert!(store.save(change).is_err());
        }
        let mut left: Vec<_> = fs::read_dir(&home).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["old", "refused"]);
        assert_eq!(fs::read_to_string(&old).unwrap(), "before");
        fs::remove_dir_all(&home).unwrap();
    }
}
