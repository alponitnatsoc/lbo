//! `lbo park "<reason>"`: set the active requirement aside for the person, keep its branch, and free the board for the
//! next one.

use std::path::Path;
use std::process::{ExitCode, Stdio};

use serde_json::Value;

use crate::context::Ctx;
use crate::landing::{Repo, array, branch_in, fed, in_paths, name_of, nul_list, nul_names, shown, writes_in};
use crate::out::Out;
use crate::{Failure, cmd, front, git, one_worktree};

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let Some(reason) = args.first().filter(|reason| !reason.is_empty()) else { return die("usage: lbo.sh park \"<reason>\"") };
    let project = ctx.project()?;
    let repo = Repo::new(ctx, &project)?;
    let fid = repo.fid.clone();
    if fid.is_empty() {
        return die("no active feature");
    }
    let board: Value = repo.board();
    let running = array(&board, "tasks").iter().filter(|task| task.get("status").and_then(Value::as_str) == Some("IN_PROGRESS")).count();
    if running + array(&board, "steps").len() != 0 {
        return die("a task or step is still running; finish it first");
    }
    let record = |options: &[(&str, &str)], out: &mut Out| -> Result<(), Failure> {
        let mut text = String::new();
        let _ = front::internal(ctx, &project, "park", options, std::slice::from_ref(reason), &mut text)?;
        out.text(&text);
        Ok(())
    };
    record(&[("check", "yes")], out)?;
    repo.finish_landing_first(&fid, out)?;
    // Keep the unfinished work of every worktree on its branch, because clean removes them all: changes to tracked files,
    // and new files where the tasks of that worktree may write.
    let worktrees: Vec<_> = repo.worktrees().into_iter().filter(|folder| folder.join(".git").exists()).collect();
    for folder in &worktrees {
        let branch = branch_in(folder);
        if branch.is_empty() && one_worktree::is_on() && repo.is_int(folder) {
            continue; // no work began yet; `clean` keeps what is there all the same
        }
        if !branch.starts_with("lbo/") && !branch.starts_with("lbo-old/") {
            return die(format!("{} is not on a branch of lbo, so its work could be lost; nothing was removed. Switch it back to its branch, then park again", folder.display()));
        }
    }
    for folder in &worktrees {
        let wtn = name_of(folder);
        let branch = branch_in(folder);
        if branch.is_empty() {
            continue;
        }
        let (name, of) = if wtn == "_int" { (fid.as_str(), String::new()) } else { (wtn.as_str(), format!(" from {wtn}")) };
        let (saved, left) = save(&board, folder, &format!("WIP {name} (parked): {reason}"))?;
        if saved && wtn != "_int" {
            out.say(format!("kept on {branch}: the unfinished work of {wtn}"));
        }
        if !left.is_empty() {
            let shown: Vec<_> = left.iter().take(5).map(|file| String::from_utf8_lossy(file)).collect();
            out.say(format!("not kept{of} (untracked, e.g. build output): {}", shown.join(" ")));
        }
    }
    let _ = cmd::run(ctx, "clean", &[], &mut Out::collect())?;
    record(&[], out)?;
    Ok(ExitCode::SUCCESS)
}

/// Commits the unfinished work of a worktree on its branch: changes to tracked files, and new files where its tasks may
/// write. Whether there was any, and the new files that it left.
pub fn save(board: &Value, folder: &Path, message: &str) -> Result<(bool, Vec<Vec<u8>>), Failure> {
    let patterns = writes_in(board, &name_of(folder));
    let mut list = git::command(folder, &["ls-files", "-z", "--others", "--exclude-standard"]);
    let untracked = list.stdin(Stdio::null()).stderr(Stdio::inherit()).output().map(|answer| answer.stdout).unwrap_or_default();
    let (files, left): (Vec<_>, Vec<_>) = nul_names(&untracked).into_iter().partition(|file| in_paths(&String::from_utf8_lossy(file), &patterns));
    let mut status = git::command(folder, &["status", "--porcelain", "--untracked-files=no"]);
    let answer = status.stderr(Stdio::inherit()).output().ok().filter(|answer| answer.status.success());
    let Some(answer) = answer else { return die(format!("git cannot read {}; nothing was removed", folder.display())) };
    let has_work = !files.is_empty() || !answer.stdout.is_empty();
    if has_work {
        let mut add = git::command(folder, &["--literal-pathspecs", "add", "--pathspec-from-file=-", "--pathspec-file-nul"]);
        let kept = shown(&mut git::command(folder, &["add", "-u"])).is_ok()
            && (files.is_empty() || fed(&mut add, &nul_list(&files), false).is_some_and(|answer| answer.status.success()))
            && shown(&mut git::command(folder, &["commit", "-q", "-m", message])).is_ok();
        if !kept {
            return die(format!("git refused to commit the unfinished work in {}; nothing was removed. Commit it by hand, then park again", folder.display()));
        }
    }
    Ok((has_work, left))
}
