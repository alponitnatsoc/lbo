//! Running git. A folder of `.` is the current one.
//!
//! What lbo-loop itself runs outside a session's sandbox is guarded (`guard_driver`): a session could have written the
//! repository's hooks, its settings or the `.git` file of a worktree, and none of them may start a program there.

use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use crate::Failure;
use crate::process;

/// In the environment of what the driver starts, except a session: the git folder that all of its git has to use.
pub const DRIVER: &str = "LBO_DRIVER_GIT";

static PINNED: OnceLock<PathBuf> = OnceLock::new();

thread_local! {
    static QUIET: Cell<usize> = const { Cell::new(0) };
}

/// From now on this process, and the lbo commands it starts, run no hook and no program that the repository's settings
/// name, and use no other git folder than this one.
pub fn guard_driver(common: &Path) {
    let _ = PINNED.set(fs::canonicalize(common).unwrap_or_else(|_| common.to_path_buf()));
}

pub fn pinned() -> Option<PathBuf> {
    PINNED.get().cloned().or_else(|| std::env::var_os(DRIVER).filter(|folder| !folder.is_empty()).map(PathBuf::from))
}

/// While this lives, git starts nothing that a repository's settings name: for a clone that a session made.
pub struct Quiet;

pub fn quiet() -> Quiet {
    QUIET.with(|count| count.set(count.get() + 1));
    Quiet
}

impl Drop for Quiet {
    fn drop(&mut self) {
        QUIET.with(|count| count.set(count.get().saturating_sub(1)));
    }
}

/// The driver's own folder, and the clone in it: in there, and nowhere else, git uses that clone.
static OWN: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

pub fn guard_own(folder: &Path, common: &Path) {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let _ = OWN.set((real(folder), real(common)));
}

fn own_clone(folder: &Path) -> Option<PathBuf> {
    let (own, common) = OWN.get()?;
    fs::canonicalize(folder).is_ok_and(|folder| folder.starts_with(own)).then(|| common.clone())
}

/// Is this a checkout of lbo-loop's own clone, in which checks run?
pub fn in_desk(folder: &Path) -> bool {
    own_clone(folder).is_some() || crate::check_sandbox::on().is_some()
}

/// `git -C <folder> <args>`, to set up further.
pub fn command(folder: &Path, args: &[&str]) -> Command {
    let mut command = process::command("git");
    let pinned = own_clone(folder).or_else(pinned);
    if pinned.as_ref().is_some_and(|common| git_folder(folder).is_none_or(|(_, its)| its != *common)) {
        // Somebody made this folder lead to another repository: git says that it is none.
        command.arg("--git-dir=/dev/null").args(args);
        return command;
    }
    if pinned.is_some() || QUIET.with(Cell::get) > 0 {
        silence(folder, &mut command);
    }
    command.arg("-C").arg(folder).args(args);
    command
}

/// The git folder of the checkout around `folder`, and the one it shares with its other worktrees, from the files alone.
pub fn git_folder(folder: &Path) -> Option<(PathBuf, PathBuf)> {
    let folder = fs::canonicalize(folder).ok()?;
    let top = folder.ancestors().find(|parent| parent.join(".git").symlink_metadata().is_ok())?;
    let at = top.join(".git");
    let own = if at.is_dir() {
        fs::canonicalize(at).ok()?
    } else {
        let text = fs::read_to_string(&at).ok()?;
        fs::canonicalize(top.join(text.strip_prefix("gitdir: ")?.trim_end_matches(['\n', '\r']))).ok()?
    };
    let common = match fs::read_to_string(own.join("commondir")) {
        Ok(text) => fs::canonicalize(own.join(text.trim_end_matches(['\n', '\r']))).ok()?,
        Err(_) => own.clone(),
    };
    Some((own, common))
}

/// Settings of a repository or a worktree that name a program, each with the value that starts none.
fn neutral(name: &str) -> Option<&'static str> {
    let (section, last) = (name.split('.').next().unwrap_or_default(), name.rsplit('.').next().unwrap_or_default());
    match (section, last) {
        ("filter", "clean" | "smudge" | "process") | ("diff", "command" | "textconv" | "external") | ("credential", "helper") => Some(""),
        ("filter", "required") => Some("false"),
        ("merge", "driver") => Some("false"), // a conflict, not a merge that leaves one side out
        ("hook", _) => Some("false"),
        ("pager", _) => Some("false"),
        ("submodule", "update") => Some("none"),
        ("lfs", "path" | "args" | "clean" | "smudge" | "standalonetransferagent") => Some(""),
        ("gpg", "program" | "defaultkeycommand") => Some("false"),
        ("log", "showsignature") => Some("false"),
        _ => None,
    }
}

/// The names of the settings in the repository's own files, and the worktree's. Git runs nothing to list them.
fn own_settings(folder: &Path) -> Vec<String> {
    let mut list = process::command("git");
    list.arg("-C").arg(folder).args(["config", "--list", "--name-only", "--show-scope", "-z"]);
    let text = list.stdin(Stdio::null()).stderr(Stdio::null()).output().map(|answer| answer.stdout).unwrap_or_default();
    let words: Vec<String> = text.split(|byte| *byte == 0).map(|word| String::from_utf8_lossy(word).into_owned()).collect();
    words.chunks(2).filter_map(|pair| match pair {
        [scope, name] if matches!(scope.as_str(), "local" | "worktree") => Some(name.clone()),
        _ => None,
    }).collect()
}

/// Those of the repositories inside this one (submodules): `git status` looks into them, with their settings.
fn nested_settings(folder: &Path, depth: u8, names: &mut Vec<String>) {
    let mut list = process::command("git");
    list.args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-C"]).arg(folder).args(["ls-files", "-s", "-z", "--full-name", "--", ":/"]);
    let index = list.stdin(Stdio::null()).stderr(Stdio::null()).output().map(|answer| answer.stdout).unwrap_or_default();
    let links = index.split(|byte| *byte == 0).filter(|entry| entry.starts_with(b"160000 ")).filter_map(|entry| entry.splitn(2, |byte| *byte == b'\t').nth(1));
    let Some(top) = fs::canonicalize(folder).ok().and_then(|folder| folder.ancestors().find(|parent| parent.join(".git").exists()).map(Path::to_path_buf)) else { return };
    for link in links {
        let inside = top.join(OsStr::from_bytes(link));
        if depth < 8 && inside.join(".git").exists() {
            names.extend(own_settings(&inside));
            nested_settings(&inside, depth + 1, names);
        }
    }
}

/// The filter programs that the repository's own settings name: a checkout without them would have other content.
pub fn own_filters(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = own_settings(folder).into_iter().filter(|name| name.starts_with("filter.") && neutral(name) == Some("")).collect();
    found.sort();
    found.dedup();
    found
}

fn silence(folder: &Path, command: &mut Command) {
    let mut set: Vec<(String, &str)> = [
        ("core.hooksPath", "/dev/null"), ("core.fsmonitor", "false"), ("core.sshCommand", "false"), ("core.gitProxy", ""), ("core.askPass", ""), ("core.pager", "cat"),
        ("core.editor", "false"), ("sequence.editor", "false"), ("core.alternateRefsCommand", "false"), ("commit.gpgSign", "false"), ("tag.gpgSign", "false"), ("log.showSignature", "false"),
        // maintenance that git starts by itself can run gc.recentObjectsHook
        ("gc.auto", "0"), ("maintenance.auto", "false"), ("gc.recentObjectsHook", "false"),
        ("advice.graftFileDeprecated", "false"), // it is /dev/null, below
    ].map(|(name, value)| (name.to_string(), value)).to_vec();
    if in_desk(folder) {
        // A check could make one in its checkout, and change its settings at any moment. lbo-loop's clone fills none.
        set.push(("diff.ignoreSubmodules".to_string(), "dirty"));
    }
    let mut names = own_settings(folder);
    nested_settings(folder, 0, &mut names);
    for name in names {
        if name.starts_with("hook.") {
            // a hook of its own has a command, and is off with this
            let hook = name.rsplit_once('.').map_or(name.as_str(), |(hook, _)| hook);
            set.push((format!("{hook}.enabled"), "false"));
        } else if let Some(value) = neutral(&name) {
            set.push((name, value));
        }
    }
    // Variables, not `-c`: a name can have a `=`, and git hands them to what it does in submodules.
    let had: usize = std::env::var("GIT_CONFIG_COUNT").ok().and_then(|count| count.parse().ok()).unwrap_or(0);
    for (at, (name, value)) in set.iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{}", had + at), name).env(format!("GIT_CONFIG_VALUE_{}", had + at), OsString::from(*value));
    }
    command.env("GIT_CONFIG_COUNT", (had + set.len()).to_string());
    // No transport, so none that is a command; and a missing object is missing.
    command.env("GIT_ALLOW_PROTOCOL", "none").env("GIT_NO_LAZY_FETCH", "1").env("GIT_TERMINAL_PROMPT", "0");
    // Nor does an object stand in for another one, or a commit have other parents than it says.
    command.env("GIT_NO_REPLACE_OBJECTS", "1").env("GIT_GRAFT_FILE", "/dev/null");
}

/// Standard output, without the line ends after it; None when git fails. Its messages are not shown.
pub fn read(folder: &Path, args: &[&str]) -> Option<String> {
    process::read(&mut command(folder, args))
}

/// Whether git succeeds; nothing is shown.
pub fn ok(folder: &Path, args: &[&str]) -> bool {
    let mut command = command(folder, args);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

/// Everything: both outputs and the status, whatever it is.
pub fn output(folder: &Path, args: &[&str]) -> Result<Output, Failure> {
    let answer = command(folder, args).stdin(Stdio::null()).output();
    answer.map_err(|e| Failure::new(127, format!("cannot run git: {e}")))
}

/// As a line of a script under `set -e`: git's messages are shown, and when it fails the command ends with its code and
/// says nothing of its own.
pub fn run(folder: &Path, args: &[&str]) -> Result<String, Failure> {
    let answer = command(folder, args).stderr(Stdio::inherit()).output();
    let answer = answer.map_err(|e| Failure::new(127, format!("cannot run git: {e}")))?;
    if !answer.status.success() {
        return Err(Failure::silent(u8::try_from(process::exit_code(answer.status)).unwrap_or(1)));
    }
    Ok(String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string())
}
