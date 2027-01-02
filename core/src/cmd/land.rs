//! `lbo land [ff | squash "<commit message>"]`: bring a finished requirement into the checked-out branch. Local only; never
//! pushes. Git holds the plan (the tag) before the branch moves, and the backlog has the checkpoint before anything is
//! removed, so a stopped `land` can be repeated.
//!
//! One rule for a squash that git or a hook refuses, and for `rollback`: a file that the landing did not bring is never
//! deleted from disk, also when a hook put it into the commit.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::{ExitCode, Stdio};

use crate::context::Ctx;
use crate::folders::Folders;
use crate::landing::{LandingState, Repo, agent_files, array, branch_in, fed, field, nul_list, nul_names, shown, stop_at, strings};
use crate::out::Out;
use crate::{Failure, desk, front, git, looks, owner};

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

struct Plan<'a> {
    on: &'a str,
    before: &'a str,
    tip: &'a str,
}

/// The tag lbo/<id> on `target`, which says how far the landing got.
fn tag(repo: &Repo, plan: &Plan, target: &str) -> Result<(), Failure> {
    let fid = &repo.fid;
    let name = format!("lbo/{fid}");
    let subject = format!("lbo checkpoint {fid}: landed on {}, before {}", plan.on, plan.before);
    let mut command = repo.git(&["tag", "-f", "-a", &name, "-m", &subject]);
    if !plan.tip.is_empty() {
        command.args(["-m", &format!("integration {}", plan.tip)]);
    }
    command.arg(target).stdout(Stdio::null());
    if command.status().is_ok_and(|status| status.success()) {
        Ok(())
    } else {
        die(format!("git could not write the tag {name}; when the cause is fixed, run the same command again"))
    }
}

fn record(repo: &Repo, before: &str, after: &str, branch: &str, mode: &str, out: &mut Out) -> Result<(), Failure> {
    let options = [("before", before), ("after", after), ("branch", branch), ("mode", mode)];
    let mut text = String::new();
    let _ = front::internal(repo.ctx, &repo.project(), "landed", &options, std::slice::from_ref(&repo.fid), &mut text)?;
    out.text(&text);
    Ok(())
}

fn all_landed(repo: &Repo, after: &str, more: &str) -> Result<(), Failure> {
    if more.is_empty() {
        return Ok(());
    }
    die(format!("{} landed at {after}, but {more} has commits that did not. Merge {more} by hand, then run lbo.sh land again", repo.fid))
}

/// The names a git command lists with -z.
pub(super) fn names(repo: &Repo, args: &[&str]) -> Vec<Vec<u8>> {
    let answer = repo.git(args).stdin(Stdio::null()).stderr(Stdio::inherit()).output();
    nul_names(&answer.map(|answer| answer.stdout).unwrap_or_default())
}

/// Of the files that `diff` lists as added, those that the integration commit does not have: a hook put them there.
pub(super) fn swept(repo: &Repo, diff: &[&str], tip: &str) -> Vec<Vec<u8>> {
    let mut args = vec!["diff", "--name-only", "--no-renames", "--diff-filter=A", "-z"];
    args.extend(diff);
    let mut added = names(repo, &args);
    if added.is_empty() {
        return added;
    }
    let own: BTreeSet<Vec<u8>> = names(repo, &["ls-tree", "-r", "--name-only", "--full-tree", "-z", tip]).into_iter().collect();
    added.retain(|name| !own.contains(name));
    added
}

/// Takes files out of the index, so that no reset removes them from disk.
fn unstage(repo: &Repo, files: &[Vec<u8>]) -> bool {
    let mut command = repo.git(&["--literal-pathspecs", "reset", "-q", "HEAD", "--pathspec-from-file=-", "--pathspec-file-nul"]);
    fed(&mut command, &nul_list(files), false).is_some_and(|answer| answer.status.success())
}

/// git or a hook refused the squash commit: takes the staged landing back and leaves the checkout as it was.
fn refused(repo: &Repo, tip: &str, here: &str, was_untracked: &[Vec<u8>]) -> Result<Failure, Failure> {
    let fid = &repo.fid;
    // The reset deletes what is staged and not in HEAD, so what a hook staged is unstaged first.
    let found = swept(repo, &["--cached", "HEAD"], tip);
    if !found.is_empty() && !unstage(repo, &found) {
        return die(format!("git refused the commit of {fid}, and a hook added files that git cannot unstage; nothing was removed (see: git status)"));
    }
    let _ = repo.ok(&["reset", "-q", "--merge"]);
    if repo.dirty()?.is_empty() {
        return die(format!("git refused the commit of {fid} (a hook?); {here} is as it was. When the cause is fixed, run the same command again"));
    }
    // it was clean, so this is what lbo staged and what the hook did; untracked files that were there before stay
    let mut stay: BTreeSet<Vec<u8>> = was_untracked.iter().cloned().collect();
    if repo.clean_repo() {
        let mut command = repo.git(&["ls-files", "-z", "--others", "--exclude-standard", "--"]);
        command.args(agent_files()).stdin(Stdio::null()).stderr(Stdio::inherit());
        stay.extend(nul_names(&command.output().map(|answer| answer.stdout).unwrap_or_default()));
    }
    let mut command = repo.git(&["stash", "push", "-q", "-u", "-m", &format!("lbo land {fid}")]);
    let done = if stay.is_empty() {
        command.status().is_ok_and(|status| status.success())
    } else {
        command.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        let mut paths = vec![b".".to_vec()];
        paths.extend(stay.iter().map(|file| [b":(exclude,literal)".as_slice(), file].concat()));
        fed(&mut command, &nul_list(&paths), false).is_some_and(|answer| answer.status.success())
    };
    if !done {
        return die(format!("git refused the commit of {fid}, and a hook changed files that git cannot set aside (see: git status)"));
    }
    die(format!("git refused the commit of {fid}, and a hook (or you, meanwhile) changed files. {here} is as it was; the changes are in git stash, as \"lbo land {fid}\". Commit what the hook changes on {}, then land again", repo.integration()))
}

/// A hook changed what was landed, in its commit or with commits of its own: moves the branch back to `before`. Gives the files that the hook had
/// put into the commit and that stay on disk; None when git could not take the commit back.
fn take_back(repo: &Repo, before: &str, after: &str, tip: &str) -> Option<Vec<Vec<u8>>> {
    if !repo.holds(before, after) {
        return None;
    }
    // What somebody staged meanwhile stays on disk, unstaged: a reset would delete it.
    if !repo.ok(&["diff", "--cached", "--quiet", after]) && !repo.ok(&["reset", "-q", after]) {
        return None;
    }
    let found = swept(repo, &[before, after], tip);
    if found.is_empty() {
        return repo.ok(&["reset", "-q", "--keep", before]).then_some(found);
    }
    // `reset --keep` would delete them: move the branch alone, unstage them, and then take the landing back.
    if !repo.ok(&["reset", "-q", "--soft", before]) {
        return None;
    }
    if unstage(repo, &found) && repo.ok(&["reset", "-q", "--merge"]) {
        return Some(found);
    }
    let _ = repo.ok(&["reset", "-q", "--soft", after]);
    let _ = repo.ok(&["reset", "-q", after]);
    None
}

/// In an unattended loop nothing that the session recorded counts: lbo-loop runs the checks itself, and lands.
fn by_driver(repo: &Repo, tip: &str, want: &str, msg: &str, out: &mut Out) -> Result<(), Failure> {
    let checks = repo.board().get("feature").map(|feature| strings(feature, "checks")).unwrap_or_default();
    let about = serde_json::json!({"id": repo.fid, "tip": tip, "mode": want, "message": msg, "checks": checks});
    let answer = desk::ask(&repo.state, "land", &about)?;
    // A second look that lbo-loop asked for before the landing: the person reads it in these records.
    if !array(&answer.more, "decisions").is_empty() {
        let folders = Folders { home: repo.ctx.home.clone(), ..looks::folders_of(&repo.state, &repo.root) };
        super::ask::keep(&folders, &answer.more)?;
    }
    if answer.code == 0 {
        out.say(answer.said);
        return Ok(());
    }
    super::ask::set_aside(repo.ctx, &answer, out)?;
    die(answer.said)
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let given = |at: usize| args.get(at).map(String::as_str).filter(|word| !word.is_empty());
    let (want, msg) = (given(0).unwrap_or("ff"), given(1).unwrap_or_default());
    let project = ctx.project()?;
    let repo = Repo::new(ctx, &project)?;
    let fid = repo.fid.clone();
    if fid.is_empty() {
        return die("no active feature");
    }
    match want {
        "ff" => {}
        "squash" if !msg.is_empty() => {}
        "squash" => return die("usage: lbo.sh land squash \"<commit message>\""),
        _ => return die("usage: lbo.sh land [ff | squash \"<commit message>\"]"),
    }
    let integration = repo.integration();
    let backlog = repo.backlog().unwrap_or_default();
    let item = array(&backlog, "items").iter().find(|item| field(item, "id") == fid);
    if item.is_some_and(|item| field(item, "status") == "ROLLED_BACK") {
        return die(format!("{fid} was rolled back; free the board with: lbo.sh park \"<reason>\""));
    }
    let landed = item.and_then(|item| item.get("checkpoint")).map_or("", |checkpoint| field(checkpoint, "after"));
    if !landed.is_empty() {
        let more = repo.after_landing(&fid, landed, out)?;
        all_landed(&repo, landed, &more)?;
        out.say(format!("{fid} has landed already, at {landed}; go on with: lbo.sh gate next"));
        return Ok(ExitCode::SUCCESS);
    }
    let mut landing = repo.landing(&fid);
    let (on, after) = (landing.on.clone(), landing.after.clone());
    match landing.state {
        LandingState::Landed => {
            let tip = repo.landed_tip(&fid);
            tag(&repo, &Plan { on: &on, before: &landing.before, tip: &tip }, &after)?;
            repo.record_deferred(&after)?;
            record(&repo, &landing.before, &after, &on, &landing.how, out)?;
            repo.reconcile_checks(out);
            let more = repo.after_landing(&fid, &after, out)?;
            let what = if desk::served().is_some() { "recorded" } else { "finished an interrupted landing" };
            out.say(format!("{what}: {fid} is on {on} at {after} (not pushed); undo with: lbo.sh rollback {fid}"));
            all_landed(&repo, &after, &more)?;
            return Ok(ExitCode::SUCCESS);
        }
        LandingState::CannotTell => {
            return die(format!("a landing of {fid} on {on} was interrupted, and {on} has moved since. Look at: git show {after}\n  If that is {fid} (a hook may have changed it), it has landed: go on with lbo.sh verify, which checks what is there now, then lbo.sh gate next. There is no checkpoint, so rollback will not work.\n  If it is other work, {fid} may still have landed after it: check git log {on}. If it did not, merge {integration} into {on} by hand, then lbo.sh land records it"));
        }
        // it is all in the integration branch
        LandingState::Staged => {
            if shown(&mut repo.git(&["reset", "-q", "--merge"])).is_err() {
                return die(format!("git could not take back the staged landing of {fid} (see: git status)"));
            }
        }
        LandingState::NotMerged => {}
    }
    let here = branch_in(&repo.root);
    if here.is_empty() {
        return die(format!("no branch is checked out; check out the one that {fid} belongs on"));
    }
    let tip = repo.rev(&format!("refs/heads/{integration}^{{commit}}")).unwrap_or_default();
    if tip.is_empty() || repo.holds(&tip, "HEAD") || (want == "squash" && repo.tree_of(&tip) == repo.tree_of("HEAD")) {
        let from = if tip.is_empty() { "HEAD" } else { &tip };
        let left = repo.not_landed(&fid, from);
        if !left.is_empty() {
            return die(format!("there is nothing to land on {integration}, but there is work that is not in it:{left}. Commit it and merge it into {integration}, then land again"));
        }
        repo.prove(&format!("{fid} cannot land"), None)?;
        repo.record_deferred(from)?;
        repo.after_landing(&fid, "HEAD", out)?;
        out.say(format!("nothing to land; go on with: lbo.sh gate next   ({here} has everything of {fid}: merged by hand, or it needed no change. There is no checkpoint, so nothing for rollback)"));
        return Ok(ExitCode::SUCCESS);
    }
    let head = git::run(&repo.root, &["rev-parse", "HEAD"])?;
    let begun = if format!("{} {}", landing.before, landing.on) == format!("{head} {here}") {
        " A landing of {fid} was stopped or refused here before, so part of them may be lbo's.".replace("{fid}", &fid)
    } else {
        String::new()
    };
    if !repo.dirty()?.is_empty() {
        return die(format!("the checkout has uncommitted changes; land refuses to touch it.{begun} Ask the person to commit or stash them; unattended: lbo.sh park \"<reason>\""));
    }
    if !repo.holds("HEAD", &tip) {
        return die(format!("the checked-out branch has moved since the feature started; merge {integration} by hand"));
    }
    if repo.clean_repo() {
        let mut command = repo.git(&["-c", "core.quotePath=false", "diff-tree", "-r", "--name-status", "--no-renames", "--diff-filter=d", "HEAD", &tip, "--"]);
        command.args(agent_files()).stdin(Stdio::null()).stderr(Stdio::inherit());
        let answer = command.output().ok().filter(|answer| answer.status.success());
        let Some(answer) = answer else { return die(format!("git could not compare {integration} with {here}; nothing was landed")) };
        let found = String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string();
        let n = found.lines().filter(|line| !line.is_empty()).count();
        if n > 0 {
            let listed: Vec<String> = found
                .lines()
                .take(20)
                .map(|line| match line.split_once('\t') {
                    Some(("A", file)) => format!("  new:     {file}"),
                    Some((_, file)) => format!("  changed: {file}"),
                    None => line.to_string(),
                })
                .collect();
            let more = if n <= 20 { String::new() } else { format!("\n  and {} more", n - 20) };
            let short = git::run(&repo.root, &["rev-parse", "--short", "HEAD"])?;
            return die(format!("clean_repo is on, and {fid} adds or changes agent files, which this project keeps out of its repository. Nothing was landed:\n{}{more}\n  Fix it once: a Worker task on the integration branch (\"wt\": \"_int\", \"writes\": these paths) that deletes the new ones and puts the changed ones back to git show {short}:<path>. Then the same lbo.sh land command again.\n  If {fid} needs such a file, or one is still named after that task: ask the person; unattended: lbo.sh park \"<reason>\"", listed.join("\n")));
        }
    }
    owner::not_halted(&repo.state, &format!("{fid} was not landed"))?;
    repo.prove(&format!("{fid} cannot land"), None)?;
    owner::not_halted(&repo.state, &format!("{fid} was not landed"))?;
    if owner::session_over() {
        return die(format!("the session that started this has ended; {fid} was not landed"));
    }
    if desk::served().is_some() {
        by_driver(&repo, &tip, want, msg, out)?;
        return run(ctx, args, out); // the landing is there, and is recorded as one that was interrupted
    }
    if landing.before.is_empty() || landing.on != here {
        landing.before = git::run(&repo.root, &["rev-parse", "HEAD"])?;
    }
    let before = landing.before;
    let plan = Plan { on: &here, before: &before, tip: &tip };
    tag(&repo, &plan, &tip)?;
    stop_at("tagged");
    match want {
        "ff" => shown(&mut repo.git(&["merge", "-q", "--ff-only", &tip]))?,
        _ => {
            let was_untracked = names(&repo, &["ls-files", "-z", "--others", "--exclude-standard"]);
            shown(&mut repo.git(&["merge", "-q", "--squash", &tip]))?;
            stop_at("staged");
            // git runs `post-merge` here, before there is a commit: one that commits takes the staged landing with it.
            let after = git::run(&repo.root, &["rev-parse", "HEAD"])?;
            if after != before {
                let Some(stayed) = take_back(&repo, &before, &after, &tip) else {
                    return die(format!("a hook committed while git merged {fid} ({after}), and git could not take it back. Look at: git show {after}"));
                };
                return die(format!("a hook changed files while git merged {fid}: it made a commit of its own. {here} is as it was. See: git show {}. Commit what the hook changes on {integration}, run the checks there, then land again{}", short(&after), left_on_disk(&stayed)));
            }
            let mut commit = repo.git(&["commit", "-q", "-m"]);
            commit.arg(OsStr::from_bytes(msg.as_bytes()));
            if !commit.status().is_ok_and(|status| status.success()) {
                return Err(refused(&repo, &tip, &here, &was_untracked)?);
            }
        }
    }
    stop_at("merged");
    // A checkpoint per requirement: a local tag, and where the branch was before, so `rollback` can undo it.
    let after = git::run(&repo.root, &["rev-parse", "HEAD"])?;
    // `ff` lands the very commit that was checked, and `squash` one commit on top of where the branch was.
    let is_own = if want == "ff" { after == tip } else { repo.rev(&format!("{after}^1")).as_deref() == Some(before.as_str()) };
    let same = repo.same_content(&repo.tree_of(&after), &after, &repo.tree_of(&tip));
    // Without checks there is none that a hook's change to lbo's own commit could have missed.
    let differs = same.err().filter(|_| !is_own || !repo.needed_checks().is_empty()).or((!is_own).then(|| " it made a commit of its own".to_string()));
    if after != tip && let Some(differs) = differs {
        // A hook changed the files while git committed or merged, or added a commit, and no check has run on that. Nothing
        // is lost: git still has the commits.
        let did = if want == "squash" { "committed" } else { "merged" };
        let Some(stayed) = take_back(&repo, &before, &after, &tip) else {
            return die(format!("a hook changed files when git {did} {fid} ({after}), no check has run on that, and git could not take it back. Look at: git diff {tip} {after}"));
        };
        let stayed = left_on_disk(&stayed);
        return die(format!("a hook changed files while git {did} {fid}, and no check has run on that:{differs}. {here} is as it was. See: git diff {} {}. Commit what the hook changes on {integration}, run the checks there, then land again{stayed}", short(&tip), short(&after)));
    }
    if after != tip {
        tag(&repo, &plan, &after)?;
    }
    stop_at("moved");
    repo.record_deferred(&after)?;
    stop_at("deferred");
    record(&repo, &before, &after, &here, want, out)?;
    stop_at("recorded");
    repo.reconcile_checks(out);
    repo.after_landing(&fid, &after, out)?;
    stop_at("cleaned");
    out.say(format!("landed {fid} on {here} at {after} (not pushed); checkpoint tag lbo/{fid}; undo with: lbo.sh rollback {fid}"));
    repo.proof_note(&after, out);
    repo.agent_note(out);
    Ok(ExitCode::SUCCESS)
}

fn left_on_disk(files: &[Vec<u8>]) -> String {
    let files: Vec<String> = files.iter().map(|file| String::from_utf8_lossy(file).into_owned()).collect();
    if files.is_empty() { String::new() } else { format!(". Left on disk, untracked, as the hook had put them into the commit: {}", files.join(", ")) }
}

fn short(commit: &str) -> &str {
    commit.get(..9).unwrap_or(commit)
}
