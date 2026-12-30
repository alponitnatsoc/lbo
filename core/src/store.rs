//! The one way to change state files: under one lock, each file replaced whole, and several files together or not at
//! all. A change of several files is written to a journal first; if the command is killed while it copies the files
//! into place, the next command that takes the lock finishes the work.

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
use crate::folders::Folders;
use crate::model;

const PATIENCE: Duration = Duration::from_secs(60);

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
        Store::open_within(folders, PATIENCE)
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

    pub fn save(&self, change: Change) -> Result<(), Failure> {
        let mut writes = Writes::default();
        if change.files.len() < 2 {
            for (path, text) in &change.files {
                writes.replace(path, text)?;
            }
            return Ok(());
        }
        // Every folder is there before the journal is, because finishing it skips a file whose folder is gone.
        for folder in change.files.iter().filter_map(|(path, _)| path.parent()) {
            fs::create_dir_all(folder).map_err(|e| cannot_write(folder, &e))?;
        }
        let journal: BTreeMap<String, &String> =
            change.files.iter().map(|(path, text)| (path.to_string_lossy().into_owned(), text)).collect();
        let text = serde_json::to_string(&journal).map_err(|e| Failure::new(1, format!("cannot write the journal: {e}")))?;
        writes.replace(&self.journal(), &text)?;
        for (path, text) in &change.files {
            writes.replace(path, text)?;
        }
        self.remove_journal()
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
            writes.replace(path, text)?;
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
    Store::open_home(home, PATIENCE).map(drop)
}

impl Drop for Store {
    fn drop(&mut self) {
        if self.own_lock {
            let _ = fs::remove_file(lock_path(&self.home));
        }
    }
}

/// Replaces files one by one, and counts them for LBO_STOP_AFTER_WRITES.
#[derive(Default)]
struct Writes(u32);

impl Writes {
    /// Under the lock there is one writer, so the temporary name can be fixed: what a killed command leaves is used
    /// again by the next write.
    fn replace(&mut self, path: &Path, text: &str) -> Result<(), Failure> {
        let mut name = path.as_os_str().to_owned();
        name.push(".tmp");
        let temporary = PathBuf::from(name);
        let write = || -> std::io::Result<()> {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let mut file = File::create(&temporary)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&temporary, path)
        };
        write().map_err(|e| cannot_write(path, &e))?;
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
    let shared = std::env::var("LBO_LOCK").ok();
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
                1,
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
    let quiet = |command: &mut Command| command.stdin(Stdio::null()).stderr(Stdio::null()).output();
    if pid.parse::<u32>().is_err() || quiet(Command::new("kill").args(["-0", pid])).is_ok_and(|a| !a.status.success()) {
        return true;
    }
    match quiet(Command::new("ps").args(["-o", "command=", "-p", pid])) {
        Ok(answer) if answer.status.success() => {
            let command = String::from_utf8_lossy(&answer.stdout).into_owned();
            !command.trim().is_empty() && !command.contains("lbo")
        }
        _ => false, // cannot tell: leave it to the person
    }
}
