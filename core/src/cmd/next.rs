//! `lbo next [id]`: start the next requirement. Check, then git, then the state: when this is stopped in between, the
//! item is still PENDING and `next` can be repeated.

use std::fs;
use std::path::Path;
use std::process::{ExitCode, Stdio};

use crate::context::{Ctx, Project};
use crate::landing::{Repo, branch_in, shown, stdout_of};
use crate::out::Out;
use crate::{Failure, front, git, one_worktree};

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let in_loop = std::env::var_os("LBO_LOOP_SESSION").is_some_and(|value| !value.is_empty());
    let session: &[(&str, &str)] = if in_loop { &[("session", "yes")] } else { &[] };
    let mut result = String::new();
    let mut options = vec![("check", "yes")];
    options.extend_from_slice(session);
    let _ = front::internal(ctx, &project, "next", &options, args, &mut result)?;
    let result = result.trim_end_matches('\n');
    let (id, notes) = result.split_once('\n').map_or((result, None), |(id, notes)| (id, Some(notes)));
    if let Some(notes) = notes {
        out.raw(format!("{notes}\n"));
    }
    resume(&Repo::new(ctx, &project)?, id, out)?;
    let mut text = String::new();
    let _ = front::internal(ctx, &project, "next", session, &[id.to_string()], &mut text)?;
    out.text(&text);
    let repo = Repo::new(ctx, &project)?;
    repo.trace("next", &git::run(&repo.root, &["rev-parse", "HEAD"])?, &branch_in(&repo.root))?;
    put_old_away(ctx, &project, id, out)?;
    Ok(ExitCode::SUCCESS)
}

/// What a requirement that was landed by hand left behind; its branches stay.
fn put_old_away(ctx: &Ctx, project: &Project, id: &str, out: &mut Out) -> Result<(), Failure> {
    let repo = Repo::new(ctx, project)?;
    let own = format!("lbo/{id}/");
    for folder in repo.worktrees() {
        if !folder.is_dir() || branch_in(&folder).starts_with(&own) || (one_worktree::is_on() && (!repo.is_int(&folder) || repo.is_at_rest(&folder))) {
            continue;
        }
        if repo.put_away(&folder) {
            out.say(format!("  {} {}", if one_worktree::is_on() { "emptied the worktree" } else { "removed the old worktree" }, folder.display()));
        } else if !repo.set_aside(&folder, out) {
            out.say(format!("  git cannot remove or move the old worktree {}: it has work that is not saved", folder.display()));
        }
    }
    repo.agent_note(out);
    repo.show_waiting(out);
    Ok(())
}

fn remove_all(path: &Path) {
    if fs::remove_dir_all(path).is_err() {
        let _ = fs::remove_file(path);
    }
}

/// Before `next` starts a requirement: bring work from before it was parked up to date, or set it aside under lbo-old/.
fn resume(repo: &Repo, id: &str, out: &mut Out) -> Result<(), Failure> {
    let int = format!("lbo/{id}/integration");
    let w = repo.state.join("wt/_next");
    let w_text = w.to_string_lossy().into_owned();
    let listed = git::output(&repo.root, &["for-each-ref", "--format=%(refname)", &format!("refs/heads/lbo/{id}/")]);
    let Some(listed) = listed.ok().filter(|answer| answer.status.success()) else { return die(format!("git could not list the branches of {id}")) };
    let refs: Vec<String> = String::from_utf8_lossy(&listed.stdout).lines().map(String::from).collect();
    if refs.is_empty() {
        return Ok(());
    }
    let folder = repo.int_folder();
    if one_worktree::is_on() && branch_in(&folder).starts_with(&format!("lbo/{id}/")) && !repo.rest_keeping(&folder, out) {
        return die(format!("{} has work that git could not save", folder.display()));
    }
    // Git would rename a branch under a leftover worktree, and work done there would then not reach the integration branch.
    let used = git::output(&repo.root, &["worktree", "list", "--porcelain"]);
    let Some(used) = used.ok().filter(|answer| answer.status.success()) else { return die("git could not list the worktrees") };
    let own = format!("branch refs/heads/lbo/{id}/");
    let mut folder = "";
    let used = String::from_utf8_lossy(&used.stdout);
    for line in used.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            folder = path;
        }
        if line.starts_with(&own) {
            let branch = line.strip_prefix("branch refs/heads/").unwrap_or_default();
            return die(format!("{branch} is checked out in {folder}; save what you need there and remove that worktree (lbo.sh clean removes lbo's own), then try again"));
        }
    }
    let head = git::run(&repo.root, &["rev-parse", "HEAD"])?;
    let tip = repo.rev(&format!("refs/heads/{int}")).unwrap_or_default();
    let mut n = 1;
    while !git::read(&repo.root, &["for-each-ref", &format!("refs/heads/lbo-old/{id}/{n}/")]).unwrap_or_default().is_empty() {
        n += 1;
    }
    if tip.is_empty() {
        out.say(format!("{id} starts from the checked-out branch: its earlier integration branch is gone"));
    } else if repo.holds(&head, &tip) {
        out.say(format!("{id} continues on {int}, with its earlier work"));
    } else {
        bring_up_to_date(repo, id, n, &head, &tip, &w_text, out)?;
    }
    // Task branches: what is merged goes, the rest is kept where neither `wt` nor `land` touches it.
    let old = if tip.is_empty() { &head } else { &tip };
    for name in &refs {
        let branch = name.strip_prefix("refs/heads/").unwrap_or(name);
        if branch == int {
            continue;
        }
        if repo.holds(&format!("refs/heads/{branch}"), old) {
            if shown(&mut repo.git(&["branch", "-q", "-D", branch])).is_err() {
                return die(format!("git could not delete {branch}, which is merged; try again"));
            }
        } else {
            let prefix = format!("lbo/{id}/");
            let left = format!("lbo-old/{id}/{n}/{}", branch.strip_prefix(&prefix).unwrap_or(branch));
            if repo.rename_branch(branch, &left).is_err() {
                return die(format!("git could not rename {branch} to {left}; try again"));
            }
            out.say(format!("  not merged before, kept: {left}"));
        }
    }
    let parked = repo.state.join(format!("parked/{id}.board.json"));
    if parked.is_file() {
        out.say(format!("  its earlier tasks: {}", parked.display()));
    }
    Ok(())
}

/// Merges the earlier integration branch with the checked-out one in a worktree of its own. HEAD is the first parent, as
/// if this requirement had started from it. The branch moves only when the merge is complete.
fn bring_up_to_date(repo: &Repo, id: &str, n: u32, head: &str, tip: &str, w: &str, out: &mut Out) -> Result<(), Failure> {
    let folder = Path::new(w);
    let message = format!("{id}: continue on {}", stdout_of(&mut repo.git(&["rev-parse", "--short", head])));
    if one_worktree::is_on() {
        let (merged, left) = merge_without_worktree(repo, head, tip, &message)?;
        return move_branch(repo, id, n, &merged, &left, out);
    }
    if !repo.ok(&["worktree", "remove", "--force", w]) {
        remove_all(folder);
    }
    if shown(&mut repo.git(&["-c", "core.hooksPath=/dev/null", "worktree", "add", "-q", "-f", "--detach", w, head])).is_err() {
        return die(format!("git could not make a worktree for {id}; nothing was changed"));
    }
    let merge = ["-c", "core.hooksPath=/dev/null", "-c", "rerere.enabled=false", "merge", "-q", "--no-ff", "-m", &message, tip];
    let (mut merged, mut left) = (String::new(), String::new());
    if git::ok(folder, &merge) {
        merged = git::run(folder, &["rev-parse", "HEAD"])?;
    } else {
        let conflicts = git::command(folder, &["diff", "--name-only", "--diff-filter=U"]).stdin(Stdio::null()).stderr(Stdio::inherit()).output();
        let conflicts = conflicts.map(|answer| answer.stdout).unwrap_or_default();
        left = String::from_utf8_lossy(&conflicts).replace('\n', " ");
    }
    if shown(&mut repo.git(&["worktree", "remove", "--force", w])).is_err() {
        remove_all(folder);
    }
    move_branch(repo, id, n, &merged, &left, out)
}

/// The same merge, in git's objects alone: the commit, or the files that conflict.
fn merge_without_worktree(repo: &Repo, head: &str, tip: &str, message: &str) -> Result<(String, String), Failure> {
    let answer = repo.git(&["merge-tree", "--write-tree", "--name-only", "--no-messages", head, tip]).stdin(Stdio::null()).stderr(Stdio::inherit()).output();
    let answer = answer.map_err(|e| Failure::new(127, format!("cannot run git: {e}")))?;
    let text = String::from_utf8_lossy(&answer.stdout).into_owned();
    let mut lines = text.lines().filter(|line| !line.is_empty());
    let tree = lines.next().unwrap_or_default();
    match answer.status.code() {
        Some(0) => Ok((git::run(&repo.root, &["commit-tree", tree, "-p", head, "-p", tip, "-m", message])?, String::new())),
        Some(1) => Ok((String::new(), lines.map(|file| format!("{file} ")).collect())),
        _ => Ok((String::new(), String::new())),
    }
}

/// The integration branch goes on with this merge, or is set aside when there was none.
fn move_branch(repo: &Repo, id: &str, n: u32, merged: &str, left: &str, out: &mut Out) -> Result<(), Failure> {
    let int = format!("lbo/{id}/integration");
    if !merged.is_empty() {
        if shown(repo.git(&["branch", "-f", &int, merged]).stdout(Stdio::null())).is_err() {
            return die(format!("git could not move {int}; nothing was changed"));
        }
        out.say(format!("{id} continues on {int}, brought up to date with the checked-out branch"));
    } else {
        if left.is_empty() {
            return die(format!("git could not bring {int} up to date (see: git merge {int}); nothing was changed"));
        }
        let old = format!("lbo-old/{id}/{n}/integration");
        if repo.rename_branch(&int, &old).is_err() {
            return die(format!("git could not rename {int} to {old}; nothing was changed"));
        }
        out.say(format!("{id} starts again: its earlier work conflicts with the checked-out branch in {left}"));
        out.say(format!("  kept: {old}"));
    }
    Ok(())
}
