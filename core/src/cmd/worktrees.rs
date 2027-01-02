//! The folders that lbo keeps for a project: `wt`, `set-aside`, `clean` and `try`.

use std::ffi::OsStr;
use std::fs;
use std::io::{IsTerminal, Write};
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::Value;

use crate::context::{Ctx, glob};
use crate::landing::{Repo, array, branch_in, field, name_of, shown};
use crate::out::Out;
use crate::{Failure, as_typed, git, one_worktree, process};

/// The disposable checkouts of lbo, `build-<kind>.XXXXXX`.
pub const KINDS: [&str; 5] = ["batch", "verify", "red", "before", "examples"];

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

fn repo(ctx: &Ctx) -> Result<Repo<'_>, Failure> {
    let project = ctx.project()?;
    Repo::new(ctx, &project)
}

/// `>&2`: what git writes to standard output does not become part of the answer.
fn to_stderr(command: &mut Command) -> &mut Command {
    if let Ok(errors) = std::io::stderr().as_fd().try_clone_to_owned() {
        command.stdout(Stdio::from(errors));
    }
    command
}

/// `[ -z "$(git status --porcelain --untracked-files=no)" ]`: a git that fails says why and counts as clean.
fn unchanged(folder: &Path) -> bool {
    let mut status = git::command(folder, &["status", "--porcelain", "--untracked-files=no"]);
    status.stdin(Stdio::null()).stderr(Stdio::inherit()).output().map_or(true, |answer| answer.stdout.is_empty())
}

/// What is changed, new or ignored in this checkout, with the size and the time of each file; None when git cannot tell.
fn loose_files(folder: &Path) -> Option<String> {
    let mut text = String::new();
    for args in [&["diff", "--name-only", "--no-renames", "-z", "HEAD"][..], &["ls-files", "-z", "--others"]] {
        let mut list = git::command(folder, &["--no-optional-locks"]);
        let answer = list.args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok().filter(|answer| answer.status.success())?;
        for file in answer.stdout.split(|byte| *byte == 0).filter(|file| !file.is_empty()) {
            let about = fs::symlink_metadata(folder.join(OsStr::from_bytes(file))).ok().map(|about| (about.len(), about.modified().ok()));
            text.push_str(&format!("{} {about:?}\n", String::from_utf8_lossy(file)));
        }
    }
    Some(text)
}

fn left_file(state: &Path, folder: &Path) -> PathBuf {
    state.join("logs").join(format!("left.{}", name_of(folder)))
}

/// Called after each check in a disposable checkout: what is there now is the check's, and what is different later is not.
pub fn note_left(state: &Path, folder: &Path) {
    let parent = fs::canonicalize(state).unwrap_or_else(|_| state.to_path_buf());
    let Some(first) = folder.strip_prefix(&parent).ok().and_then(|inside| inside.components().next()) else { return };
    let top = parent.join(first);
    if ["build-batch.", "build-verify."].iter().any(|kind| name_of(&top).starts_with(kind)) || name_of(&top) == "full" {
        let _ = fs::write(left_file(state, &top), loose_files(&top).unwrap_or_default());
    }
}

/// Did somebody change something here since the last check? When git cannot tell, that counts as yes.
fn has_edits(repo: &Repo, folder: &Path) -> bool {
    if has_own_commits(repo, folder) {
        return true;
    }
    let left = fs::read_to_string(left_file(&repo.state, folder)).unwrap_or_default();
    loose_files(folder).is_none_or(|now| now != left && !now.is_empty())
}

/// Commits made in a clone are in its own folder alone, and would go with it.
fn has_own_commits(repo: &Repo, folder: &Path) -> bool {
    if !one_worktree::is_clone(folder) {
        return false;
    }
    let listed = [&["rev-parse", "HEAD"][..], &["for-each-ref", "--format=%(objectname)"], &["log", "-g", "--format=%H", "HEAD"]].map(|args| git::read(folder, args).unwrap_or_default());
    let mut commits: Vec<&str> = listed.iter().flat_map(|text| text.lines()).collect();
    commits.sort_unstable();
    commits.dedup();
    commits.iter().any(|commit| repo.rev(&format!("{commit}^{{object}}")).is_none())
}

/// `lbo wt <task|_int>`: the worktree of a task, made when it is not there.
pub fn wt(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let Some(id) = args.first().filter(|id| !id.is_empty()) else { return die("usage: lbo.sh wt <task|_int>") };
    let repo = repo(ctx)?;
    if repo.fid.is_empty() {
        return die("feature.id is not set on the board");
    }
    let int = repo.integration();
    if !repo.ok(&["rev-parse", "-q", "--verify", &format!("refs/heads/{int}")]) {
        let board = repo.board();
        let feature = board.get("feature").unwrap_or(&Value::Null);
        let mut base = field(feature, "base");
        // A deleted integration branch may already have been merged.
        if !base.is_empty() && repo.holds(base, "HEAD") {
            base = "HEAD";
        }
        if field(feature, "gate") == "LAND" || base.is_empty() {
            base = "HEAD";
        }
        shown(repo.git(&["branch", &int, base]).stdout(Stdio::null()))?;
        repo.trace_made()?;
    }
    if one_worktree::is_on() {
        // the one that this session started in, for every task
        let mut said = Out::collect();
        let done = repo.int_on(&int, &mut said);
        let _ = std::io::stderr().write_all(said.take().as_bytes());
        done?;
        out.say(repo.int_folder().display().to_string());
        return Ok(ExitCode::SUCCESS);
    }
    let branch = repo.branch_of(id);
    if !repo.ok(&["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}")]) {
        shown(repo.git(&["branch", &branch, &int]).stdout(Stdio::null()))?;
    }
    let path = format!("{}/wt/{id}", repo.state.display());
    let folder = Path::new(&path);
    if folder.is_dir() {
        let on = branch_in(folder);
        if on != branch && !repo.put_away(folder) {
            let mut said = Out::collect();
            let kept = repo.set_aside(folder, &mut said);
            let said = said.take();
            let said = if std::io::stderr().is_terminal() { as_typed(&said) } else { said };
            let _ = std::io::stderr().write_all(said.as_bytes());
            if !kept {
                let on = if on.is_empty() { "no branch" } else { &on };
                return die(format!("{path} is on {on}, not on {branch}, has work that is not saved, and git cannot move it to {}/kept. Move it away by hand", repo.state.display()));
            }
        }
    }
    if !folder.is_dir() {
        shown(to_stderr(&mut repo.git(&["worktree", "add", "-q", &path, &branch])))?;
    }
    out.say(path);
    Ok(ExitCode::SUCCESS)
}

/// `lbo set-aside <task>`: the way out when `land` names a task whose work is not needed: its branch stays, where
/// neither `land` nor `wt` looks.
pub fn set_aside(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let Some(id) = args.first().filter(|id| !id.is_empty()) else { return die("usage: lbo.sh set-aside <task>") };
    let repo = repo(ctx)?;
    let fid = &repo.fid;
    if fid.is_empty() {
        return die("no active feature");
    }
    let worktree = repo.wt_of(id);
    let branch = repo.branch_of(&worktree);
    if worktree == "_int" {
        return die(format!("{id} is a serial task: it has no branch of its own; its work is on {branch}"));
    }
    if !repo.ok(&["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}^{{commit}}")]) {
        return die(format!("no branch {branch}"));
    }
    let board = repo.board();
    let busy = array(&board, "tasks").iter().any(|task| {
        let own = task.get("wt").and_then(Value::as_str).unwrap_or_else(|| field(task, "id"));
        own == worktree && field(task, "status") == "IN_PROGRESS"
    });
    if busy {
        return die(format!("a task is running in the worktree {worktree}; finish it first"));
    }
    let mut n = 1;
    while repo.ok(&["rev-parse", "-q", "--verify", &format!("refs/heads/lbo-old/{fid}/{n}/{worktree}")]) {
        n += 1;
    }
    let old = format!("lbo-old/{fid}/{n}/{worktree}");
    if repo.rename_branch(&branch, &old).is_err() {
        return die(format!("git could not rename {branch} to {old}"));
    }
    out.say(format!("kept: {old}; {fid} lands without it"));
    Ok(ExitCode::SUCCESS)
}

/// The disposable checkouts that a failed `batch` or `verify` (`which`) kept. One with edits, or with commits that no branch
/// has, moves to kept/.
pub fn leftovers(repo: &Repo, which: &str, out: &mut Out) {
    let prefix = format!("build-{which}.");
    for folder in glob(&repo.state).into_iter().filter(|folder| name_of(folder).starts_with(&prefix) && folder.is_dir()) {
        if !folder.join(".git").exists() {
            let _ = fs::remove_dir(&folder);
            continue;
        }
        let is_clone = one_worktree::is_clone(&folder);
        if is_clone && git::pinned().is_some() || !is_clone && one_worktree::is_on() {
            continue; // a clone is the sessions', a worktree the driver's or the person's
        }
        let _quiet = is_clone.then(git::quiet);
        let head = git::read(&folder, &["rev-parse", "HEAD"]).unwrap_or_default();
        let saved = matches!(which, "red" | "before" | "examples")
            || (!repo.read(&["for-each-ref", "--count=1", "--contains", &head, "refs/heads", "refs/tags"]).unwrap_or_default().is_empty() && !has_edits(repo, &folder));
        let path = folder.to_string_lossy();
        let done = if saved {
            let removed = if is_clone { fs::remove_dir_all(&folder).is_ok() } else { shown(&mut repo.git(&["worktree", "remove", "--force", &path])).is_ok() };
            if removed {
                out.say(format!("removed the old checkout {path}"));
            }
            removed
        } else {
            repo.set_aside_with(&folder, true, out)
        };
        if done {
            let _ = fs::remove_file(left_file(&repo.state, &folder));
        } else {
            eprintln!("cannot remove the old checkout {path}");
        }
    }
}

/// `lbo clean`: removes the worktrees of this project, keeping what is saved nowhere else.
pub fn clean(ctx: &Ctx, _args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let repo = repo(ctx)?;
    let board: Option<Value> = crate::model::read(&repo.state.join("board.json")).ok();
    let full_step = |step: &Value| field(step, "id") == "full";
    let quiet = board.as_ref().is_some_and(|board| {
        array(board, "tasks").iter().all(|task| field(task, "status") != "IN_PROGRESS") && array(board, "steps").iter().all(full_step)
    });
    if !quiet {
        return die("finish running tasks and steps before cleaning");
    }
    let mut any = false;
    for folder in repo.worktrees().into_iter().filter(|folder| folder.is_dir()) {
        any = true;
        if one_worktree::is_on() && repo.is_at_rest(&folder) {
            continue;
        }
        if repo.put_away(&folder) {
            out.say(format!("{} {}", if one_worktree::is_on() { "emptied" } else { "removed" }, folder.display()));
        } else if !repo.set_aside(&folder, out) {
            return die(format!("could not preserve {}; inspect it before cleaning", folder.display()));
        }
    }
    let full = repo.state.join("full");
    if full.is_dir() && !array(&repo.board(), "steps").iter().any(full_step) {
        let path = full.to_string_lossy();
        let is_clone = one_worktree::is_clone(&full);
        let _quiet = is_clone.then(git::quiet);
        if !is_clone && one_worktree::is_on() {
            out.say(format!("not removed: {path} (a worktree, and this session cannot remove one)"));
        } else if has_edits(&repo, &full) {
            if !repo.set_aside_with(&full, true, out) {
                return die(format!("could not preserve {path}; inspect it before cleaning"));
            }
        } else if if is_clone { fs::remove_dir_all(&full).is_ok() } else { shown(&mut repo.git(&["worktree", "remove", "--force", &path])).is_ok() } {
            out.say(format!("removed {path}"));
        }
    }
    // else a batch or a verification may be working there
    let holder = fs::read_link(repo.state.join("controller/.lock")).map(|link| link.to_string_lossy().into_owned()).unwrap_or_default();
    if holder.is_empty() || process::is_gone(&holder) {
        for kind in KINDS {
            leftovers(&repo, kind, out);
        }
    }
    let _ = fs::remove_dir_all(repo.state.join("graph-int"));
    repo.prune()?;
    if !any {
        out.say("no worktree of this project to remove");
    }
    for folder in glob(&repo.state.join("kept")).into_iter().filter(|folder| folder.is_dir()) {
        let path = folder.display();
        let way = if folder.join(".git").is_file() { "git worktree remove --force" } else { "rm -rf" };
        out.say(format!("not removed: {path} (work that is saved nowhere else; {way} '{path}' deletes it)"));
    }
    Ok(ExitCode::SUCCESS)
}

/// `lbo try <id|commit> [--before]` and `lbo try --done`: open an older version in one reused folder, so a rollback can
/// be tested before it is done. Switching keeps untracked build output there, so the next build is incremental.
pub fn try_version(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let Some(id) = args.first().filter(|id| !id.is_empty()) else { return die("usage: lbo.sh try <id|commit> [--before]  |  lbo.sh try --done") };
    let repo = repo(ctx)?;
    let folder = repo.state.join("try");
    let path = folder.to_string_lossy().into_owned();
    let is_clone = one_worktree::is_clone(&folder);
    let _quiet = is_clone.then(git::quiet);
    if folder.is_dir() && !is_clone && one_worktree::is_on() {
        return die(format!("{path} is a worktree that this session cannot change; the person closes it: lbo.sh try --done"));
    }
    let changed = || format!("{path} has changes to tracked files; save or undo them first");
    if id == "--done" {
        if !folder.is_dir() {
            return die("no version is open");
        }
        if !unchanged(&folder) {
            return die(changed());
        }
        if has_own_commits(&repo, &folder) {
            return if repo.set_aside_with(&folder, true, out) { Ok(ExitCode::SUCCESS) } else { die(format!("could not preserve the commits in {path}")) };
        }
        if is_clone {
            fs::remove_dir_all(&folder).map_err(|e| Failure::new(1, format!("cannot remove {path}: {e}")))?;
        } else {
            shown(&mut repo.git(&["worktree", "remove", "--force", &path]))?;
        }
        out.say(format!("removed {path}"));
        return Ok(ExitCode::SUCCESS);
    }
    let before = match args.get(1).map_or("", String::as_str) {
        "" => false,
        "--before" => true,
        _ => return die("usage: lbo.sh try <id|commit> [--before]"),
    };
    let at = if before { "before" } else { "after" };
    let backlog = repo.backlog().unwrap_or(Value::Null);
    let item = array(&backlog, "items").iter().find(|item| field(item, "id") == id);
    let mut commit = item.and_then(|item| item.get("checkpoint")).map_or("", |checkpoint| field(checkpoint, at)).to_string();
    if commit.is_empty() {
        commit = if before { format!("{id}^") } else { id.clone() };
    }
    let Some(commit) = repo.read(&["rev-parse", "-q", "--verify", "--end-of-options", &format!("{commit}^{{commit}}")]) else {
        return die(format!("'{id}' is not a landed requirement with a checkpoint, a tag or a commit"));
    };
    if folder.is_dir() {
        if !unchanged(&folder) {
            return die(changed());
        }
        shown(&mut git::command(&folder, &["checkout", "-q", "--detach", &commit]))?;
    } else if one_worktree::is_on() {
        repo.clone_at(&folder, &commit)?;
    } else {
        shown(&mut repo.git(&["worktree", "prune"]))?;
        shown(to_stderr(&mut repo.git(&["worktree", "add", "-q", "--detach", &path, &commit])))?;
    }
    out.say(&path);
    let last = git::command(&folder, &["log", "-1", "--format=%h %s (%cs)"]).stderr(Stdio::inherit()).output();
    let last = last.map(|answer| String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string()).unwrap_or_default();
    out.say(format!("version: {last}   your checkout is unchanged"));
    out.say("when finished: lbo.sh try --done");
    Ok(ExitCode::SUCCESS)
}
