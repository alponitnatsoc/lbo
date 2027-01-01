//! `lbo rollback <id> [--reset | --done]`: undo a landed requirement on its branch, locally. By default its commits are
//! reverted (history kept). --reset moves the branch back to the checkpoint instead, only when nothing landed after it.
//! --done is for the person: it only records an undo that lbo cannot prove, and is refused when all of the landing is
//! still there.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::{ExitCode, Stdio};

use serde_json::Value;

use crate::context::Ctx;
use crate::landing::{Repo, array, fed, field, nul_list, plain, shown, stop_at, strings};
use crate::out::Out;
use crate::{Failure, front, git, owner};

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

/// Takes back what a revert staged.
fn reset(repo: &Repo) -> Result<(), Failure> {
    shown(&mut repo.git(&["reset", "-q", "--merge"]))
}

/// The files that a hook put into the squash commit of `id`: added by before..after, and not in the integration branch
/// that landed (the tag lbo/<id> names it). Undoing the landing leaves them on disk, untracked, as they were before it.
fn swept_in(repo: &Repo, id: &str, before: &str, after: &str) -> Vec<Vec<u8>> {
    let tip = repo.landed_tip(id);
    if tip.is_empty() || tip.contains('\n') || tip == after || repo.rev(&format!("refs/tags/lbo/{id}^{{commit}}")).as_deref() != Some(after) {
        return Vec::new();
    }
    super::land::swept(repo, &[before, after], &tip)
}

/// The checkout has changes that stop the rollback. Untracked files that a hook had put into the landing do not: an
/// earlier run that was stopped left them there.
fn changed(repo: &Repo, swept: &[Vec<u8>]) -> Result<bool, Failure> {
    if swept.is_empty() {
        return Ok(!git::run(&repo.root, &["status", "--porcelain"])?.is_empty());
    }
    if !git::run(&repo.root, &["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
        return Ok(true);
    }
    let swept: BTreeSet<&Vec<u8>> = swept.iter().collect();
    Ok(super::land::names(repo, &["ls-files", "-z", "--others", "--exclude-standard"]).iter().any(|file| !swept.contains(file)))
}

/// Puts back on disk, untracked, the swept files that the undo removed; a file that is there, or tracked, is left alone.
fn put_back(repo: &Repo, swept: &[Vec<u8>], after: &str, out: &mut Out) {
    if swept.is_empty() {
        return;
    }
    let tracked: BTreeSet<Vec<u8>> = super::land::names(repo, &["ls-files", "-z"]).into_iter().collect();
    let gone: Vec<&Vec<u8>> = swept.iter().filter(|file| !tracked.contains(*file) && repo.root.join(OsStr::from_bytes(file)).symlink_metadata().is_err()).collect();
    let listed = swept.iter().map(|file| String::from_utf8_lossy(file).into_owned()).collect::<Vec<_>>().join(", ");
    if !gone.is_empty() {
        let mut command = repo.git(&["--literal-pathspecs", "restore", "-q", &format!("--source={after}"), "--worktree", "--pathspec-from-file=-", "--pathspec-file-nul"]);
        command.stderr(Stdio::inherit());
        if !fed(&mut command, &nul_list(&gone), false).is_some_and(|answer| answer.status.success()) {
            out.say(format!("a hook had put files into the landing, and git could not put them back on disk: {listed}. They are in git show {after}"));
            return;
        }
    }
    out.say(format!("left on disk, untracked, as a hook had put them into the landing: {listed}"));
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let given = |at: usize| args.get(at).map(String::as_str).filter(|word| !word.is_empty());
    let Some(id) = given(0) else { return die("usage: lbo.sh rollback <id> [--reset | --done]") };
    let mut how = given(1).unwrap_or("revert").to_string();
    if crate::desk::served().is_some() {
        return die("in an unattended loop only lbo-loop moves the person's branch, so this session rolls nothing back. Build a fix as a requirement, or ask: lbo.sh decide <id> \"<question>\" \"ASK: <question>\" \"<why>\"");
    }
    let project = ctx.project()?;
    let repo = Repo::new(ctx, &project)?;
    let backlog = repo.backlog().unwrap_or_default();
    let items = array(&backlog, "items");
    let item = items.iter().find(|item| field(item, "id") == id);
    let checkpoint = item.and_then(|item| item.get("checkpoint")).filter(|checkpoint| !matches!(checkpoint, Value::Null | Value::Bool(false)));
    let (Some(item), Some(checkpoint)) = (item, checkpoint) else {
        return die(format!("{id} has no checkpoint: only a requirement landed with lbo.sh land (ff or squash) can be rolled back"));
    };
    if !["revert", "--reset", "--done"].contains(&how.as_str()) {
        return die("usage: lbo.sh rollback <id> [--reset | --done]");
    }
    let said = how == "--done";
    if said {
        if let Some(way_out) = owner::unattended(&repo.state) {
            return die(format!("only the person can say that {id} is undone (--done), and this session is unattended; go on with other work. {way_out}"));
        }
        how = "revert".to_string();
    }
    let look = format!(". When the person sees that nothing of it is left: lbo.sh rollback {id} --done");
    if field(item, "status") == "ROLLED_BACK" {
        return die(format!("{id} is ROLLED_BACK already"));
    }
    let part = |name: &str| plain(checkpoint.get(name).unwrap_or(&Value::Null));
    let (before, after, branch) = (part("before"), part("after"), part("branch"));
    if before == after {
        return die(format!("the checkpoint of {id} is empty (up to 0.9.0 an interrupted landing could leave that), so lbo cannot tell what to undo; revert its commits by hand"));
    }
    if git::run(&repo.root, &["rev-parse", "--abbrev-ref", "HEAD"])? != branch {
        return die(format!("check out {branch} first; {id} landed there"));
    }
    let swept = swept_in(&repo, id, &before, &after);
    let mut mid = String::new();
    for name in ["REVERT_HEAD", "MERGE_HEAD", "CHERRY_PICK_HEAD", "sequencer", "rebase-merge", "rebase-apply"] {
        let path = git::run(&repo.root, &["rev-parse", "--path-format=absolute", "--git-path", name])?;
        if std::path::Path::new(&path).exists() {
            mid.push(' ');
            mid.push_str(name);
        }
    }
    // A rollback that was stopped before its commit: git still names the helper commit made below, and all is staged.
    if mid == " REVERT_HEAD" && repo.read(&["show", "-s", "--format=%T %P", "REVERT_HEAD"]) == Some(format!("{} {before}", repo.tree_of(&after))) && repo.only_staged() {
        how = "staged".to_string();
    } else if !mid.is_empty() {
        return die("git is in the middle of a revert, merge or rebase in the checkout; finish or abort it (see: git status), then run this again");
    } else if changed(&repo, &swept)? {
        return die("the checkout has uncommitted changes; rollback refuses to touch it");
    } else if !repo.holds(&after, "HEAD") {
        how = "revert".to_string(); // tried, but only to see whether anything is left of it
    }
    let undone_by = repo.undo_commit(&before, &after, "HEAD");
    let mut later = String::new();
    for other in items.iter().filter(|other| matches!(field(other, "status"), "DONE" | "PARTIAL")) {
        let landed = other.get("checkpoint").map_or("", |checkpoint| field(checkpoint, "after"));
        let name = field(other, "id");
        if !name.is_empty() && name != id && landed != after && repo.holds(&after, landed) && repo.holds(landed, "HEAD") {
            later.push(' ');
            later.push_str(name);
        }
    }
    let landed_later = if later.is_empty() { String::new() } else { format!(" (landed later:{later})") };
    match how.as_str() {
        "--reset" => {
            if git::run(&repo.root, &["rev-parse", "HEAD"])? != after {
                return die(format!("commits were added after {id}{landed_later}; use: lbo.sh rollback {id}"));
            }
            if repo.read(&["for-each-ref", "--contains", &after, "refs/remotes"]).is_some_and(|found| !found.is_empty()) {
                return die(format!("{id} was already pushed, and --reset would rewrite shared history; use: lbo.sh rollback {id}"));
            }
            shown(&mut repo.git(&["reset", "-q", "--keep", &before]))?;
        }
        _ => {
            // The whole difference as one commit: git cannot revert merges one by one, and main may have been merged in.
            let title = item.get("title").filter(|title| !matches!(title, Value::Null | Value::Bool(false))).map_or(String::new(), |title| format!(": {}", plain(title)));
            let what = collapsed(&format!("{id}{title}"));
            let Some(whole) = repo.read(&["commit-tree", &format!("{after}^{{tree}}"), "-p", &before, "-m", &what]) else {
                return die(format!("git could not prepare the revert of {id}; nothing was changed"));
            };
            if how == "staged" || repo.ok(&["revert", "--no-commit", &whole]) {
                stop_at("reverted");
                how = "revert".to_string();
                if repo.ok(&["diff", "--cached", "--quiet"]) {
                    // nothing left to undo where it landed; but is it elsewhere?
                    reset(&repo)?;
                    how = "undone earlier".to_string();
                    let from = if undone_by.is_empty() { &before } else { &undone_by };
                    if !said && repo.traces(&before, &after, from, "HEAD") {
                        return die(format!("{id} is not where it landed, but lines or files like it are on {branch}, moved there or part of later work; undo what is left by hand{look}"));
                    }
                } else if !repo.holds(&after, "HEAD") {
                    reset(&repo)?;
                    return die(format!("{id}'s commits are no longer on {branch}, but parts of it are (rebased?); undo it by hand{look}"));
                } else if said {
                    reset(&repo)?;
                    return die(format!("{id} is still on {branch}; undo it with: lbo.sh rollback {id}"));
                } else {
                    let subject = format!("Revert \"{what}\"");
                    let body = format!("This undoes {before}..{after}.");
                    if shown(&mut repo.git(&["commit", "-q", "--no-verify", "-m", &subject, "-m", &body])).is_err() {
                        let _ = reset(&repo);
                        return die(format!("git could not commit the revert of {id}; nothing was changed"));
                    }
                }
            } else {
                let _ = reset(&repo);
                // Undone by lbo, and then the same lines edited: that conflicts too.
                if said || (!undone_by.is_empty() && !repo.traces(&before, &after, &undone_by, "HEAD")) {
                    how = "undone earlier".to_string();
                } else if !repo.holds(&after, "HEAD") {
                    return die(format!("{id}'s commits are no longer on {branch}, but parts of it are (rebased?); undo it by hand{look}"));
                } else {
                    let hint = if undone_by.is_empty() { "" } else { &look };
                    return die(format!("reverting {id} conflicts with later work{landed_later}; roll those back first, or resolve it by hand{hint}"));
                }
            }
        }
    }
    put_back(&repo, &swept, &after, out);
    stop_at("undone");
    repo.no_longer_deferred(|record| field(record, "req") == id, &format!("{id} was rolled back"))?;
    let mut text = String::new();
    let _ = front::internal(ctx, &project, "rolled-back", &[], &[id.to_string()], &mut text)?;
    out.text(&text);
    let backlog = repo.backlog().unwrap_or_default();
    let dependents = array(&backlog, "items")
        .iter()
        .filter(|item| strings(item, "deps").iter().any(|dep| dep == id) && matches!(field(item, "status"), "DONE" | "PARTIAL"))
        .map(|item| field(item, "id"))
        .collect::<Vec<_>>()
        .join(" ");
    out.say(format!("rolled back {id} on {branch} ({how}, not pushed); it is ROLLED_BACK in the backlog and will not start again by itself"));
    if !later.is_empty() || !dependents.is_empty() {
        let dependents = if dependents.is_empty() { String::new() } else { format!(" {dependents}") };
        out.say(format!("check these, landed after it or depending on it:{later}{dependents}"));
    }
    Ok(ExitCode::SUCCESS)
}

/// Each run of white space as one space.
fn collapsed(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if !c.is_whitespace() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}
