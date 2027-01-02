//! The test commands that the person approved to run outside the sandbox for checks (`check_sandbox`): ones that need a
//! browser, a simulator or a sandbox of their own. The list that counts is in the driver's folder of the project, where no
//! session can write. A copy in the state folder tells a session which checks it leaves to lbo-loop; what a session does
//! to that copy is undone (`put_back`).
//!
//! Such a check runs as the person, so nothing keeps it out of lbo-loop's records. `Watched` sees whether they changed.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::IsTerminal;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::context::Ctx;
use crate::out::Out;
use crate::{Failure, config, desk, git, lock, looks, owner, rules, secrets};

/// A JSON array of commands. No file: none is approved.
const FILE: &str = "approved-checks.json";
/// Held while such a check runs, and while the person's commands write in the driver's records.
const CALM: &str = "calm.lock";
/// The exit code of an lbo command that stopped because something changed while such a check ran.
pub const CHANGED: u8 = 86;
/// How the message of that begins.
pub const SAID: &str = "while a check ran outside the sandbox, this changed, and lbo-loop did not do that:";
const USAGE: &str = "usage: lbo.sh approved-checks [add \"<command>\" | remove \"<command>\"]   (the whole command, in quotes)";

pub fn list(folder: &Path) -> Vec<String> {
    fs::read(folder.join(FILE)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// Only the whole command counts, exactly as it was approved.
pub fn has(folder: &Path, command: &str) -> bool {
    list(folder).iter().any(|approved| approved == command)
}

/// In a session of an unattended loop: does lbo-loop run this check itself, outside the sandbox? The session's own sandbox
/// would stop it, and what a session records is no proof anyway.
pub fn left_to_driver(state: &Path, command: &str) -> bool {
    desk::served().is_some() && has(state, command)
}

fn text_of(list: &[String]) -> String {
    format!("{}\n", serde_json::to_string_pretty(list).unwrap_or_default())
}

/// Makes the copy for the sessions say what the driver's own list says. True when it did not.
pub fn put_back(desk: &Path, state: &Path) -> bool {
    let own = list(desk);
    if own == list(state) {
        return false;
    }
    looks::write_own(&state.join(FILE), &text_of(&own));
    true
}

/// Waits until no check runs outside the sandbox. What the person changes meanwhile would look like the work of that check.
pub fn calm(desk: &Path) -> Result<File, Failure> {
    let path = desk.join(CALM);
    let cannot = |e: std::io::Error| Failure::new(1, format!("cannot lock {}: {e}", path.display()));
    if let Some(file) = config::try_exclusive(&path).map_err(cannot)? {
        return Ok(file);
    }
    eprintln!("lbo: lbo-loop runs a check outside the sandbox now, and its records may not change meanwhile. This goes on when that check has ended");
    let file = config::lock_file(&path).map_err(cannot)?;
    file.lock().map_err(cannot)?;
    Ok(file)
}

// ---- the command of the person -------------------------------------------------------------------

/// `lbo approved-checks [add | remove "<command>"]`
pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let folder = desk::folder_of(&ctx.home, &project.state);
    let (add, command) = match args {
        [] => {
            show(&list(if rules::in_session() { &project.state } else { &folder }), out);
            return Ok(ExitCode::SUCCESS);
        }
        [action, command] if action == "add" || action == "remove" => (action == "add", command),
        _ => return Err(Failure::new(1, USAGE)),
    };
    let is_person = std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && !rules::in_session() && owner::owner_proc().is_none() && owner::unattended(&project.state).is_none();
    if !is_person {
        return Err(Failure::new(1, "only the person changes which checks may run outside the sandbox, in a terminal of their own: not in a session of Claude Code or Codex, and not through a pipe. Nothing was changed"));
    }
    if add && (command.is_empty() || command.trim() != command || command.chars().any(char::is_control)) {
        return Err(Failure::new(1, "nothing was approved: the command has to be one line, without a space before or after it"));
    }
    if add && secrets::has_one(command) {
        return Err(Failure::new(1, "nothing was approved: the command has something like a key, a token or a password in it, and lbo runs no such check"));
    }
    let cannot = |e: std::io::Error| Failure::new(1, format!("cannot write in {}: {e}", folder.display()));
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).map_err(cannot)?;
    let _calm = calm(&folder)?;
    lock::state(&ctx.home)?;
    let mut approved = list(&folder);
    if add == approved.contains(command) {
        out.say(if add { "it was approved already" } else { "it was not on the list" });
    } else {
        approved.retain(|one| one != command);
        approved.extend(add.then(|| command.clone()));
        let part = folder.join(format!("{FILE}.part"));
        fs::write(&part, text_of(&approved)).and_then(|()| fs::rename(&part, folder.join(FILE))).map_err(cannot)?;
    }
    put_back(&folder, &project.state);
    show(&approved, out);
    Ok(ExitCode::SUCCESS)
}

fn show(approved: &[String], out: &mut Out) {
    if approved.is_empty() {
        out.say("no check may run outside the sandbox");
    } else {
        out.say(warning(approved));
    }
}

/// The list, and what it means.
pub fn warning(approved: &[String]) -> String {
    let lines: String = approved.iter().map(|command| format!("\n    {command}")).collect();
    format!("you approved these checks to run OUTSIDE the sandbox in an unattended loop:{lines}\n  They can run code that an agent wrote, with access to your files and the internet. To take one off: lbo.sh approved-checks remove \"<command>\"")
}

// ---- did something change meanwhile? -------------------------------------------------------------

/// What tells that a file is another one or was written. Nobody can set the last one back.
type Mark = (u32, u64, u64, (i64, i64), (i64, i64));

/// What only lbo-loop and the person change, as it was before a check: the driver's records and clone, and the lbo that runs.
pub struct Watched {
    roots: Vec<PathBuf>,
    /// The check's own: its checkout, its log and the temporary folder.
    own: Vec<PathBuf>,
    before: BTreeMap<PathBuf, Mark>,
    _calm: File,
}

fn mark(about: &fs::Metadata) -> Mark {
    if about.is_dir() {
        return (about.mode(), about.ino(), 0, (0, 0), (0, 0)); // what is in it is looked at one by one
    }
    (about.mode(), about.ino(), about.len(), (about.mtime(), about.mtime_nsec()), (about.ctime(), about.ctime_nsec()))
}

fn look(path: &Path, own: &[PathBuf], seen: &mut BTreeMap<PathBuf, Mark>) {
    let Ok(about) = path.symlink_metadata() else { return };
    let is_own = own.iter().any(|one| one == path);
    if is_own && !about.is_dir() || path.file_name().is_some_and(|name| name == ".DS_Store") {
        return;
    }
    seen.insert(path.to_path_buf(), mark(&about));
    if about.is_dir() && !is_own {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            look(&entry.path(), own, seen);
        }
    }
}

impl Watched {
    /// Before the check runs in `folder`. `logs` are the files that this run itself writes.
    pub fn begin(ctx: &Ctx, desk: &Path, folder: &Path, logs: &[&Path]) -> Result<Watched, Failure> {
        let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let desk = real(desk);
        let calm = calm(&desk)?;
        let top = git::read(folder, &["rev-parse", "--show-toplevel"]).map_or_else(|| real(folder), |top| real(Path::new(&top)));
        let mut own = vec![desk.join("tmp"), top.clone()];
        own.extend(logs.iter().map(|log| log.parent().map_or_else(|| log.to_path_buf(), |parent| real(parent).join(log.file_name().unwrap_or_default()))));
        if let Some((data, _)) = git::git_folder(&top) {
            own.extend([data.join("index"), data.join("index.lock")]); // `git status` writes it
        }
        // The launchers by the path that the driver uses: a link on the way may lead elsewhere afterwards.
        let program = std::env::current_exe().unwrap_or_default();
        let parts = ["scripts", "templates", "references", "SKILL.md"].map(|part| ctx.skill_dir.join(part));
        let roots = [desk, top.join(".git"), program].into_iter().chain(parts).collect();
        let mut watched = Watched { roots, own, before: BTreeMap::new(), _calm: calm };
        watched.before = watched.now();
        Ok(watched)
    }

    fn now(&self) -> BTreeMap<PathBuf, Mark> {
        let mut seen = BTreeMap::new();
        for root in &self.roots {
            look(root, &self.own, &mut seen);
        }
        seen
    }

    /// What changed since, one line each.
    pub fn changed(&self) -> Option<String> {
        let now = self.now();
        let mut lines: Vec<String> = now.iter().filter_map(|(path, mark)| match self.before.get(path) {
            None => Some(format!("\n    new: {}", path.display())),
            Some(was) => (was != mark).then(|| format!("\n    changed: {}", path.display())),
        }).collect();
        lines.extend(self.before.keys().filter(|path| !now.contains_key(*path)).map(|path| format!("\n    gone: {}", path.display())));
        let more = lines.len().saturating_sub(10);
        lines.truncate(10);
        if more > 0 {
            lines.push(format!("\n    and {more} more"));
        }
        (!lines.is_empty()).then(|| lines.concat())
    }
}

#[cfg(test)]
mod tests {
    use super::{has, look, text_of};
    use std::collections::BTreeMap;
    use std::fs;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("lbo-outside-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let _ = fs::create_dir_all(&folder);
        folder
    }

    #[test]
    fn only_the_whole_command() {
        let folder = folder("list");
        assert!(!has(&folder, "npm test"));
        let _ = fs::write(folder.join(super::FILE), text_of(&["npm test".to_string(), "a*".to_string()]));
        assert!(has(&folder, "npm test") && has(&folder, "a*"));
        for other in ["npm test ", " npm test", "npm  test", "npm test -- x", "npm test; true", "true; npm test", "NPM test", "npm", "ab", ""] {
            assert!(!has(&folder, other), "{other}");
        }
        let _ = fs::write(folder.join(super::FILE), "\"npm test\"");
        assert!(!has(&folder, "npm test"), "damaged: none");
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_file_that_was_written_and_set_back_is_seen() {
        let folder = folder("look");
        let (file, log) = (folder.join("records"), folder.join("log"));
        let _ = fs::write(&file, "a");
        let all = || {
            let mut seen = BTreeMap::new();
            look(&folder, std::slice::from_ref(&log), &mut seen);
            seen
        };
        let before = all();
        let _ = fs::write(&log, "its own");
        assert!(before == all());
        let time = fs::metadata(&file).and_then(|about| about.modified());
        let _ = fs::write(&file, "b");
        if let (Ok(time), Ok(open)) = (time, fs::File::options().write(true).open(&file)) {
            let _ = open.set_modified(time);
        }
        assert!(before != all());
        let _ = fs::remove_dir_all(folder);
    }
}
