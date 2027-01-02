//! `lbo flow`, `lbo verify` and `lbo batch`. Check commands are passed as data. The other commands that
//! these call run in this process (`front::call`).

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;

use super::worktrees::leftovers;
use crate::check_lines::Check;
use crate::context::Ctx;
use crate::landing::{Repo, array, branch_in, field, plain, shown};
use crate::exec::{self, Request};
use crate::out::Out;
use crate::proof::Run;
use crate::trust::{Kind, Red};
use crate::{Failure, desk, examples, front, git, lock, one_worktree, outside, owner};

/// Why a command ends before its last line: `die`, or a command that it called has said why and gave this code.
enum Stop {
    Failure(Failure),
    Code(ExitCode),
}

impl From<Failure> for Stop {
    fn from(failure: Failure) -> Stop {
        Stop::Failure(failure)
    }
}

fn die<T>(message: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Failure(Failure::new(1, message.into())))
}

/// `set -e`.
fn succeeded(code: ExitCode) -> Result<(), Stop> {
    // ExitCode cannot be compared.
    if format!("{code:?}") == format!("{:?}", ExitCode::SUCCESS) { Ok(()) } else { Err(Stop::Code(code)) }
}

pub fn run(ctx: &Ctx, command: &str, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    match controller(ctx, command, args, out) {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(Stop::Code(code)) => Ok(code),
        Err(Stop::Failure(failure)) => Err(failure),
    }
}

fn controller(ctx: &Ctx, action: &str, args: &[String], out: &mut Out) -> Result<(), Stop> {
    let project = ctx.project()?;
    let folder = project.state.join("controller");
    crate::context::make_folder(&folder)?;
    lock::other(&folder)?;
    let repo = Repo::new(ctx, &project)?;
    match action {
        "verify" if !args.is_empty() => die("usage: lbo verify"),
        "verify" => verify_plan(&repo, out),
        "examples" if args.len() > 1 => die(EXAMPLES_USAGE),
        "examples" => try_examples(&repo, args.first().map_or("", String::as_str), out),
        "batch" if !args.is_empty() => die("usage: lbo batch"),
        "batch" => verify_batch(&repo, out),
        _ if args.len() > 1 => die("usage: lbo flow [task]"),
        _ => flow(&repo, args.first().map_or("", String::as_str), out),
    }
}

// ---- running the checks ------------------------------------------------------------------------

/// Runs the command of another one of lbo, and stops when it fails.
fn call(repo: &Repo, command: &str, args: &[&str], out: &mut Out) -> Result<(), Stop> {
    succeeded(front::call(repo.ctx, command, args, out)?)
}

/// The same, for what the shell took as `$(...)`.
fn said(repo: &Repo, command: &str, args: &[&str]) -> Result<String, Stop> {
    let mut out = Out::collect();
    call(repo, command, args, &mut out)?;
    Ok(out.take().trim_end_matches('\n').to_string())
}

/// Runs one line of the checks in `folder`, as `exec` does. A refusal of `exec` is said here, and gives its code.
fn run_check(repo: &Repo, check: &Check, folder: &Path, label: &str, out: &mut Out) -> Result<Result<(), ExitCode>, Stop> {
    let Some(command) = check.cmd.as_deref().filter(|command| !command.is_empty()) else {
        return die(format!("unsupported exec wrapper; rewrite it as a plain check: {}", check.check));
    };
    let mut args = vec!["-n".to_string(), check.repeat.to_string()];
    for (option, value) in [("--max", check.max), ("--quiet", check.quiet)] {
        if let Some(value) = value {
            args.extend([option.to_string(), value.to_string()]);
        }
    }
    let name = if check.wrapped && !check.name.is_empty() { &check.name } else { label };
    args.extend([name.to_string(), command.to_string()]);
    let code = match super::exec::run_in(repo.ctx, folder, &args, out) {
        Err(failure) if failure.code == outside::CHANGED => return Err(Stop::Failure(failure)), // nothing more is run or compared
        ran => ran.unwrap_or_else(|failure| front::complain(&failure)),
    };
    Ok(match succeeded(code) {
        Ok(()) => Ok(()),
        Err(_) => Err(code),
    })
}

/// A new file that a listed check left behind is no change, as for `land` and `gate next`.
fn check_checkout(repo: &Repo, folder: &Path, tip: &str, branch: &str) -> Result<(), Stop> {
    repo.forget_made(); // by_check remembers the files of earlier runs, and a check may just have run
    let head = git::read(folder, &["rev-parse", "HEAD"]).unwrap_or_default();
    if head == tip && branch_in(folder) == branch && repo.same_content(&repo.content(folder), tip, &repo.tree_of(tip)).is_ok() {
        return Ok(());
    }
    die(format!("check content changed or is uncommitted in {}; inspect it before retrying", folder.display()))
}

/// `mktemp -d "<state>/build-<kind>.XXXXXX"` with a checkout of `commit` in it.
fn checkout(repo: &Repo, kind: &str, commit: &str) -> Result<PathBuf, Stop> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.subsec_nanos());
    let mut seed = u64::from(clock) ^ (u64::from(std::process::id()) << 30);
    let folder = loop {
        let mut rest = seed;
        let mut ending = String::new();
        for _ in 0..6 {
            let at = (rest % LETTERS.len() as u64) as usize;
            ending.push(char::from(LETTERS.get(at).copied().unwrap_or(b'x')));
            rest /= LETTERS.len() as u64;
        }
        let folder = repo.state.join(format!("build-{kind}.{ending}"));
        match fs::DirBuilder::new().mode(0o700).create(&folder) {
            Ok(()) => break folder,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => seed = seed.wrapping_add(1),
            Err(e) => return die(format!("cannot create {}: {e}", folder.display())),
        }
    };
    if one_worktree::is_on() {
        repo.clone_at(&folder, commit)?;
        return Ok(folder);
    }
    let path = folder.to_string_lossy();
    shown(&mut repo.git(&["-c", "core.hooksPath=/dev/null", "worktree", "add", "-q", "--detach", &path, commit]))?;
    Ok(folder)
}

fn remove_checkout(repo: &Repo, folder: &Path) -> Result<(), Stop> {
    if one_worktree::is_clone(folder) {
        return fs::remove_dir_all(folder).or_else(|e| die(format!("cannot remove {}: {e}", folder.display())));
    }
    shown(&mut repo.git(&["worktree", "remove", "--force", &folder.to_string_lossy()]))?;
    Ok(())
}

/// For a check that lbo-loop runs itself: a checkout for this one run. What another check left behind, a file or a process
/// that still runs, can't reach it there. None elsewhere.
fn apart(repo: &Repo, kind: &str, commit: &str) -> Result<Option<PathBuf>, Stop> {
    if crate::check_sandbox::on().is_some() { checkout(repo, kind, commit).map(Some) } else { Ok(None) }
}

fn leave(repo: &Repo, folder: Option<PathBuf>) {
    if let Some(folder) = folder {
        let _ = repo.ok(&["worktree", "remove", "--force", &folder.to_string_lossy()]); // what stays is removed before the next landing
    }
}

// ---- verify ------------------------------------------------------------------------------------

fn gate_of(board: &Value) -> &str {
    board.get("feature").map_or("", |feature| field(feature, "gate"))
}

fn verify_plan(repo: &Repo, out: &mut Out) -> Result<(), Stop> {
    let fid = &repo.fid;
    if fid.is_empty() {
        return die("no active requirement");
    }
    let mut branch = repo.integration();
    let board = repo.board();
    if !array(&board, "tasks").iter().all(|task| field(task, "status") == "DONE") || !array(&board, "steps").is_empty() {
        return die("finish running tasks and steps before verification");
    }
    let mut folder = repo.state.join("wt/_int");
    if branch_in(&folder) != branch {
        folder = PathBuf::from(said(repo, "wt", &["_int"])?);
    }
    let mut tip = git::run(&folder, &["rev-parse", "HEAD"])?;
    let mut extra = None;
    if gate_of(&repo.board()) == "LAND" {
        tip = repo.landing_tip()?;
        if repo.tree_of(&tip) != repo.tree_of(&branch) {
            leftovers(repo, "verify", out);
            folder = checkout(repo, "verify", &tip)?;
            extra = Some(folder.clone());
            branch = String::new();
            out.say(format!("Verifying manual landing {tip} in {}", folder.display()));
        } else {
            tip = git::run(&folder, &["rev-parse", "HEAD"])?;
        }
    }
    let tree = repo.tree_of(&tip);
    let plan = repo.needed_checks();
    check_checkout(repo, &folder, &tip, &branch)?;
    for (index, check) in plan.iter().enumerate().map(|(at, check)| (at + 1, check)) {
        if check.cmd.as_deref().is_some_and(|command| outside::left_to_driver(&repo.state, command)) {
            out.say(format!("check {index}: lbo-loop runs it itself at the landing, outside the sandbox, as the person approved"));
            continue;
        }
        let passed = repo.passed(check, &tree, None);
        if passed.ok {
            out.say(format!("check {index}: recorded pass"));
            continue;
        }
        if passed.waits(check) {
            out.say(format!("check {index}: deferred to batch"));
            continue;
        }
        if repo.baseline_approved(check, &tip, &passed) {
            out.say(format!("check {index}: recorded baseline exception"));
            continue;
        }
        let own = apart(repo, "verify", &tip)?;
        let (here, on) = own.as_ref().map_or((&folder, branch.as_str()), |own| (own, ""));
        let ran = run_check(repo, check, here, &format!("check-{index}"), out)?;
        let kept = if ran.is_ok() { check_checkout(repo, here, &tip, on) } else { Ok(()) };
        let here = here.clone();
        leave(repo, own);
        if let Err(code) = ran {
            if let Some(run) = repo.passed(check, &tree, None).run {
                let before = compare_before(repo, check, index, (&tree, &tip, &run), &here, out)?;
                // the person approved this check on this content before, and it fails as it did before the change
                if repo.baseline_approved(check, &tip, &repo.passed(check, &tree, None)) {
                    out.say(format!("check {index}: recorded baseline exception"));
                    continue;
                }
                out.say(before.trim_start_matches('\n'));
            }
            return Err(Stop::Code(code));
        }
        kept?;
        let passed = repo.passed(check, &tree, None);
        if !passed.ok {
            return die(format!("check {index} has no matching evidence for integration: {}", passed.why));
        }
    }
    if let Some(extra) = extra {
        remove_checkout(repo, &extra)?;
    }
    show_red(repo, out)?;
    if crate::owner::unattended(&repo.state).is_none() && !examples::are_needed() && let Some(question) = repo.ask_fit() {
        out.say(question);
    }
    out.say(format!("Verification complete for {fid} at {tip}"));
    Ok(())
}

const EXAMPLES_USAGE: &str = "usage: lbo.sh examples ['{\"<number of an acceptance line>\": \"<command that runs only its test>\"}']";

/// Runs each acceptance example on the code from before the change. In an unattended loop lbo-loop does it, with its own records.
fn try_examples(repo: &Repo, named: &str, out: &mut Out) -> Result<(), Stop> {
    let fid = &repo.fid;
    let Some(item) = repo.full_item().filter(|_| !fid.is_empty()) else { return die("no active requirement") };
    if repo.kind() != Kind::Behavior {
        out.say(format!("{fid} changes no behavior, so it has no examples to try"));
        return Ok(());
    }
    let named: std::collections::BTreeMap<String, String> = if named.is_empty() { Default::default() } else { serde_json::from_str(named).or_else(|_| die(EXAMPLES_USAGE))? };
    let lines = examples::of_item(&item, &named);
    if let Some(unknown) = named.keys().find(|key| !lines.iter().any(|line| line.line.to_string() == **key)) {
        return die(format!("{fid} has no acceptance line {unknown} that a command can test (a line that only the person can judge is left out)"));
    }
    if lines.is_empty() {
        out.say(format!("{fid} has no acceptance line that a command can test, so there are no examples to try"));
        return Ok(());
    }
    let open: Vec<String> = lines.iter().filter(|line| line.command.is_none()).map(|line| format!("\n    {}. {}", line.line, line.text)).collect();
    if !open.is_empty() {
        return die(format!("these lines share their check with another line, so it can't tell which of them works already:{}\n  Name a command for each that runs only its test.\n  {EXAMPLES_USAGE}", open.concat()));
    }
    let Some((from, tip)) = repo.before_change() else { return die(format!("{fid} has no commit with its tests yet: lbo.sh wt _int, and one task that writes only the tests")) };
    let commands: Vec<String> = lines.iter().filter_map(|line| line.command.clone()).collect();
    let before = repo.examples_seen().unwrap_or_default();
    let mut seen = if desk::served().is_some() {
        let commands: serde_json::Map<String, Value> = lines.iter().map(|line| (line.line.to_string(), Value::from(line.command.clone()))).collect();
        let answer = desk::ask(&repo.state, "examples", &serde_json::json!({"id": fid, "tip": tip, "commands": commands}))?;
        out.say(&answer.said);
        if let Some(seen) = answer.more.get("seen").filter(|_| answer.code != 0) {
            repo.record_examples(seen)?;
        }
        super::ask::set_aside(repo.ctx, &answer, out)?;
        if answer.code != 0 {
            return Err(Stop::Code(ExitCode::from(answer.code)));
        }
        answer.more.get("seen").cloned().unwrap_or_default()
    } else {
        leftovers(repo, "examples", out);
        let tree = repo.old_with_tests(&from, &tip, &commands)?;
        let old = repo.commit_of_tree(&tree)?;
        let here = checkout(repo, "examples", &old)?;
        let mut ran = Vec::new();
        for line in lines {
            git::run(&here, &["clean", "-ffdxq"])?;
            shown_in(&here, &["-c", "core.hooksPath=/dev/null", "checkout", "-q", "--force", "--detach", &old])?;
            let name = format!("example-{}", line.line);
            let own = apart(repo, "examples", &old)?;
            let request = Request { folder: own.as_ref().unwrap_or(&here), times: 1, max: None, quiet: None, name: &name, command: line.command.as_deref().unwrap_or_default(), purpose: Some("red") };
            let code = exec::run(repo.ctx, &request, &mut Out::collect());
            leave(repo, own);
            let code = code?;
            let log = format!("{}/logs/{fid}-{name}.log", repo.state.display());
            if matches!(code, 124 | 126 | 127) {
                remove_checkout(repo, &here)?;
                return die(format!("example {} did not run to its end (exit {code}), so it shows nothing: {}\n  log: {log}", line.line, line.command.unwrap_or_default()));
            }
            ran.push((line, code, log));
        }
        remove_checkout(repo, &here)?;
        for (line, code, _) in &ran {
            out.say(format!("example {}: {} on the code from before: {}", line.line, if *code == 0 { "already works" } else { "fails" }, line.text));
        }
        examples::seen(repo, &tree, &ran)
    };
    // What failed has to pass on what lands. A command that an earlier try had added, and this one no longer names, was wrong.
    let failed: Vec<String> = array(&seen, "lines").iter().filter(|line| line.get("rc").and_then(Value::as_u64) != Some(0)).map(|line| field(line, "cmd").to_string()).collect();
    let gone: Vec<String> = crate::landing::strings(&before, "added").into_iter().filter(|check| !commands.contains(check)).collect();
    if !gone.is_empty() {
        examples::take_out(repo, &gone)?;
    }
    let listed = crate::landing::strings(repo.board().get("feature").unwrap_or(&Value::Null), "checks");
    let earlier = crate::landing::strings(&before, "added");
    let added: Vec<&String> = failed.iter().filter(|check| !listed.contains(check) || earlier.contains(check)).collect();
    if let Value::Object(seen) = &mut seen {
        seen.insert("added".to_string(), serde_json::json!(added));
    }
    repo.record_examples(&seen)?;
    let (works, all) = examples::already_work(&seen);
    if all {
        out.say(format!("{fid} already works: every example passes on the code from before. Build nothing, and do not widen the request. The person decides: lbo.sh park \"already works: <the examples>\""));
        return Ok(());
    }
    if !works.is_empty() {
        examples::keep_worked(repo, &works)?;
    }
    for check in failed.iter().filter(|check| !listed.contains(check)) {
        call(repo, "feature", &["check", check], out)?;
    }
    Ok(())
}

/// Looks for a listed check that fails on the old code with the new tests, and passes on the new code in the same folder:
/// without the second run, a check that lacks something in a fresh checkout would count as one that failed for the change.
fn show_red(repo: &Repo, out: &mut Out) -> Result<(), Stop> {
    let Some((tree, tip)) = repo.red_to_show()? else { return Ok(()) };
    leftovers(repo, "red", out);
    let tried = repo.reds(&tree);
    let checks: Vec<Check> = repo.needed_checks().into_iter().filter(|check| !check.deferred).collect();
    let old = repo.commit_of_tree(&tree)?;
    let mut folder: Option<PathBuf> = None;
    let mut shown = false;
    for (index, check) in checks.iter().enumerate().map(|(at, check)| (at + 1, check)) {
        let Some(command) = check.cmd.as_deref().filter(|command| !command.is_empty()) else { continue };
        if tried.iter().any(|red| field(red, "cmd") == command) {
            continue;
        }
        let here = match &folder {
            Some(here) => here.clone(),
            None => {
                out.say("Looking for a check that fails on the old code with the new tests");
                let made = checkout(repo, "red", &old)?;
                folder = Some(made.clone());
                made
            }
        };
        let run = |commit: &str, label: &str| -> Result<u8, Stop> {
            shown_in(&here, &["-c", "core.hooksPath=/dev/null", "checkout", "-q", "--force", "--detach", commit])?;
            // ignored files too: what one run leaves could make the next one pass
            git::run(&here, &["clean", "-ffdxq"])?;
            let own = apart(repo, "red", commit)?;
            let request = Request {
                folder: own.as_ref().unwrap_or(&here),
                times: 1,
                max: check.max.and_then(|max| i64::try_from(max).ok()),
                quiet: check.quiet.and_then(|quiet| i64::try_from(quiet).ok()),
                name: &format!("{label}-{index}"),
                command,
                purpose: Some("red"),
            };
            let code = exec::run(repo.ctx, &request, &mut Out::collect());
            leave(repo, own);
            Ok(code?)
        };
        let log = |label: &str| format!("{}/logs/{}-{label}-{index}.log", repo.state.display(), repo.fid);
        let (result, why) = match run(&old, "red")? {
            0 => ("green", "it passes on the old code with the new tests too".to_string()),
            code @ (124 | 126 | 127) => ("unclear", format!("it did not run to its end on the old code (exit {code}), log: {}", log("red"))),
            code => match run(&tip, "red-new")? {
                0 => ("red", format!("it failed on the old code (exit {code}), log: {}", log("red"))),
                new => ("unclear", format!("it fails in a fresh checkout of the new code as well (exit {new}), so its failure on the old code says nothing, log: {}", log("red-new"))),
            },
        };
        repo.record_red(&Red { req: &repo.fid, cmd: command, old: &tree, result, why: why.clone() })?;
        out.say(format!("check {index}: {why}"));
        if result == "red" {
            shown = true;
            break;
        }
    }
    if let Some(folder) = folder {
        remove_checkout(repo, &folder)?;
    }
    if shown {
        return Ok(());
    }
    match repo.red_missing()? {
        None => Ok(()),
        Some(missing) => die(format!("{} is not proven yet. Missing:\n{missing}", repo.fid)),
    }
}

/// A check that failed on the new content runs once on the code from before the change, in a folder of its own. Only
/// when it failed there in the same way may the person approve it; what lbo saw is kept in logs/before.jsonl.
fn compare_before(repo: &Repo, check: &Check, index: usize, (tree, tip, last): (&str, &str, &Run), folder: &Path, out: &mut Out) -> Result<String, Stop> {
    let Some(command) = check.cmd.as_deref().filter(|command| !command.is_empty()) else { return Ok(String::new()) };
    let Some((from, _)) = repo.before_change() else { return Ok(String::new()) };
    let rc_new = last.rc;
    let log_new = fs::read_to_string(&last.log).unwrap_or_default();
    out.say(format!("check {index} failed: running it on the code from before {}", repo.fid));
    leftovers(repo, "before", out);
    let here = checkout(repo, "before", &from)?;
    let request = Request {
        folder: &here,
        times: 1,
        max: check.max.and_then(|max| i64::try_from(max).ok()),
        quiet: check.quiet.and_then(|quiet| i64::try_from(quiet).ok()),
        name: &format!("before-{index}"),
        command,
        purpose: Some("before"),
    };
    let rc_old = i64::from(exec::run(repo.ctx, &request, &mut Out::collect())?);
    let log = format!("{}/logs/{}-before-{index}.log", repo.state.display(), repo.fid);
    let log_old = fs::read_to_string(&log).unwrap_or_default();
    let places = [here.display().to_string(), folder.display().to_string(), repo.root.display().to_string()];
    let places: Vec<&str> = places.iter().map(String::as_str).collect();
    remove_checkout(repo, &here)?;
    let old = repo.tree_of(&from);
    let (result, why) = match crate::before::same_way((rc_old, &log_old), (rc_new, &log_new), &places) {
        Ok(()) => ("same", format!("it failed in the same way before {} (exit {rc_old}), log: {log}", repo.fid)),
        Err(why) => (if why.contains("can't tell") { "unclear" } else { "different" }, why),
    };
    repo.record_before(&crate::before::Before { req: &repo.fid, check: &check.check, run: &last.id, new: tree, commit: tip, old: &old, rc_new, rc_old, result, why: why.clone() })?;
    Ok(if result == "same" {
        format!("\n  {why}. The person may approve it for this content: lbo.sh decide --by person --check \"{}\" {}-checks \"<question>\" \"APPROVE\" \"<why>\"\n  It then lands, but proves no acceptance line and no new behavior", check.check, repo.fid)
    } else {
        format!("\n  Not the same failure as before {}: {why}. Nobody can approve that: fix it (Diagnostician, then a fix task), or lbo.sh park \"<reason>\"", repo.fid)
    })
}

fn shown_in(folder: &Path, args: &[&str]) -> Result<(), Stop> {
    Ok(shown(&mut git::command(folder, args))?)
}

// ---- batch -------------------------------------------------------------------------------------

fn batch_ready(repo: &Repo, head: &str) -> Result<(), Stop> {
    let backlog = repo.backlog();
    if !backlog.as_ref().is_some_and(|backlog| array(backlog, "items").iter().all(|item| field(item, "status") != "ACTIVE")) {
        return die("close active work before batch verification");
    }
    if array(&repo.board(), "steps").iter().any(|step| field(step, "id") == "full") {
        return die("a full verifier is already running");
    }
    if git::run(&repo.root, &["rev-parse", "HEAD"])? != head {
        return die("HEAD changed during batch; retry on the current branch");
    }
    Ok(())
}

fn verify_batch(repo: &Repo, out: &mut Out) -> Result<(), Stop> {
    if !repo.state.join("backlog.json").is_file() {
        return die("no backlog");
    }
    let head = git::run(&repo.root, &["rev-parse", "HEAD"])?;
    batch_ready(repo, &head)?;
    leftovers(repo, "batch", out);
    let tree = repo.tree_of(&head);
    let wanted: Vec<String> = repo.waiting_checks().into_iter().map(|waiting| waiting.check.check).collect();
    let (mut plan, unlisted) = repo.batch_plan(&head, false, &wanted)?;
    // Reconcile new PARTIAL state even if a previous pass left the ledger satisfied but the controller was interrupted
    // before recording acceptance.
    let backlog = repo.backlog().unwrap_or(Value::Null);
    plan.retain(|row| {
        let pair = serde_json::json!({"check": row.get("check"), "landing": row.get("commit")});
        wanted.iter().any(|check| check == field(row, "check"))
            || array(&backlog, "items").iter().any(|item| {
                field(item, "id") == field(row, "req") && field(item, "status") == "PARTIAL"
                    && array(item, "missing").iter().any(|line| line.get("deferred") == Some(&pair))
            })
    });
    if plan.is_empty() {
        if unlisted {
            return Err(Stop::Failure(Failure::silent(1)));
        }
        out.say("No pending batch checks on this branch");
        return Ok(());
    }
    let checks: BTreeSet<&str> = plan.iter().map(|row| field(row, "check")).collect();
    let mut folder: Option<PathBuf> = None;
    for (index, listed) in checks.into_iter().enumerate().map(|(at, check)| (at + 1, check)) {
        let Some(check) = repo.check_line(&Value::from(listed)) else {
            return die(format!("batch refused: invalid listed check {}", Value::from(listed)));
        };
        let differs = plan.iter().filter(|row| field(row, "check") == check.check).any(|row| {
            let command = row.get("cmd").and_then(Value::as_str);
            let old_record = matches!(row.get("cmd"), None | Some(Value::Null)) && check.wrapped && matches!(row.get("repeat"), None | Some(Value::Null));
            command != check.cmd.as_deref() && !old_record
        });
        if differs {
            return die(format!("batch refused: recorded command differs from {}", Value::from(listed)));
        }
        let covered = repo.batch_covered(&check, &plan).to_string();
        batch_ready(repo, &head)?;
        if !repo.passed(&check, &tree, Some((&head, false))).ok {
            let here = match &folder {
                Some(here) => here.clone(),
                None => {
                    let made = checkout(repo, "batch", &head)?;
                    out.say(format!("Batch {head} in {}", made.display()));
                    folder = Some(made.clone());
                    made
                }
            };
            git::run(&here, &["clean", "-fdq"])?; // what the check before this one made
            check_checkout(repo, &here, &head, "")?;
            if let Err(code) = run_check(repo, &check, &here, &format!("batch-{index}"), out)? {
                eprintln!("Batch stopped. Retained checkout: {}", here.display());
                return Err(Stop::Code(code));
            }
            git::run(&here, &["clean", "-fdq"])?;
            check_checkout(repo, &here, &head, "")?;
        }
        let held = lock::count();
        let recorded = record_batch(repo, &check, &head, &tree, covered, out);
        lock::release_since(held);
        recorded?;
    }
    if let Some(folder) = folder {
        remove_checkout(repo, &folder)?;
    }
    if unlisted {
        eprintln!("Batch at {head}: every listed check passed; the others are named above");
        return Err(Stop::Failure(Failure::silent(1)));
    }
    out.say(format!("Batch verification complete at {head}"));
    Ok(())
}

/// Under the state lock: what the run of one check proved goes into the backlog.
fn record_batch(repo: &Repo, check: &Check, head: &str, tree: &str, covered: String, out: &mut Out) -> Result<(), Stop> {
    lock::state(&repo.ctx.home)?;
    batch_ready(repo, head)?;
    let passed = repo.passed(check, tree, Some((head, false)));
    if !passed.ok {
        return die(format!("the batch has no matching evidence: {}", passed.why));
    }
    let mut text = String::new();
    let code = front::internal(repo.ctx, &repo.project(), "backlog", &[], &["record-batch".to_string(), covered], &mut text);
    out.text(&text);
    succeeded(code?)
}

// ---- flow --------------------------------------------------------------------------------------

/// Nothing in the worktree still has to be committed. Build output outside the allowed paths does not count.
fn settled(repo: &Repo, folder: &Path) -> bool {
    let changed = git::command(folder, &["status", "--porcelain", "--untracked-files=no"]).stderr(std::process::Stdio::inherit()).output();
    changed.is_ok_and(|answer| answer.status.success() && answer.stdout.is_empty())
        && repo.loose(folder).iter().all(|file| file.is_empty() || repo.by_check(file))
}

/// The worktrees of the tasks on the board, without the integration one.
fn task_worktrees(board: &Value) -> BTreeSet<String> {
    let names = array(board, "tasks").iter().map(|task| task.get("wt").filter(|wt| !wt.is_null()).or_else(|| task.get("id")));
    names.map(|name| name.map_or_else(|| "null".to_string(), plain)).filter(|name| name != "_int").collect()
}

/// Is there finished work, such as a fix task's, that the integration branch does not have?
fn outside(repo: &Repo) -> bool {
    let integration = repo.integration();
    if repo.rev(&format!("refs/heads/{integration}^{{commit}}")).is_none() {
        return false;
    }
    task_worktrees(&repo.board()).iter().any(|worktree| {
        let branch = repo.branch_of(worktree);
        !worktree.is_empty()
            && repo.rev(&format!("refs/heads/{branch}^{{commit}}")).is_some()
            && !repo.brought_in(&branch, &integration)
            && !repo.brought_in(&branch, "HEAD")
    })
}

/// Merges only clean task branches into a clean, isolated integration checkout. Completed merges are kept on a retry. A
/// conflict requires a real resolution.
fn integrate_clean(repo: &Repo, out: &mut Out) -> Result<(), Stop> {
    repo.forget_made();
    let integration = said(repo, "wt", &["_int"])?;
    let into = repo.state.join("wt/_int");
    if integration != into.to_string_lossy() || branch_in(&into) != repo.branch_of("_int") || !settled(repo, &into) {
        return die("inspect integration before merging");
    }
    for worktree in task_worktrees(&repo.board()).iter().filter(|name| !name.is_empty()) {
        let branch = repo.branch_of(worktree);
        let folder = repo.state.join("wt").join(worktree);
        // After a Claude session, which has one worktree for all, a finished task of an earlier one has only its branch.
        let has_folder = folder.symlink_metadata().is_ok();
        if has_folder && (branch_in(&folder) != branch || !settled(repo, &folder)) {
            return die(format!("{worktree} needs a clean worktree on {branch}"));
        }
        let tip = git::run(&repo.root, &["rev-parse", "--verify", &format!("refs/heads/{branch}^{{commit}}")])?;
        if git::ok(&into, &["merge-base", "--is-ancestor", &tip, "HEAD"]) {
            continue;
        }
        call(repo, "diffcheck", &[worktree], out)?;
        if repo.rev(&format!("refs/heads/{branch}^{{commit}}")).as_deref() != Some(&tip) || (has_folder && git::run(&folder, &["rev-parse", "HEAD"])? != tip) {
            return die(format!("{branch} moved during the merge check"));
        }
        let mut trial = git::command(&into, &["merge-tree", "--write-tree", "HEAD", &tip]);
        if shown(trial.stdout(std::process::Stdio::null())).is_err() {
            return die(format!("merge {branch} into integration manually and resume flow (conflict or unsupported Git)"));
        }
        shown(&mut git::command(&into, &["merge", "--no-edit", &tip]))?;
    }
    Ok(())
}

/// The first task that can start now: READY or PAUSED, the one asked for if any, with all its dependencies DONE.
fn runnable(board: &Value, asked: &str) -> String {
    let tasks = array(board, "tasks");
    let done: Vec<&Value> = tasks.iter().filter(|task| field(task, "status") == "DONE").filter_map(|task| task.get("id")).collect();
    let next = tasks.iter().find(|task| {
        matches!(field(task, "status"), "READY" | "PAUSED")
            && (asked.is_empty() || field(task, "id") == asked)
            && array(task, "deps").iter().all(|dep| done.contains(&dep))
    });
    next.map_or_else(String::new, |task| field(task, "id").to_string())
}

fn loop_field<'a>(board: &'a Value, name: &str) -> &'a str {
    board.get("loop").map_or("", |state| field(state, name))
}

fn flow(repo: &Repo, asked: &str, out: &mut Out) -> Result<(), Stop> {
    call(repo, "recover", &[], out)?;
    let board = repo.board();
    let status = loop_field(&board, "status");
    if matches!(status, "WAIT" | "HALT") {
        out.say(format!("loop: {status}"));
        return Ok(());
    }
    let fid = &repo.fid;
    let tasks = array(&board, "tasks");
    if fid.is_empty() || (gate_of(&board) == "CLOSED" && tasks.is_empty()) {
        let backlog: Value = crate::model::read(&repo.ctx.backlog_file(&repo.state))?;
        let open = array(&backlog, "items").iter().any(|item| field(item, "id") == fid && field(item, "status") == "ACTIVE");
        return call(repo, if open { "close" } else { "next" }, &[], out);
    }
    if !array(&board, "steps").is_empty() || tasks.iter().any(|task| field(task, "status") == "IN_PROGRESS") {
        return call(repo, "status", &[], out);
    }
    if tasks.iter().any(|task| field(task, "status") != "DONE") {
        let task = runnable(&board, asked);
        if task.is_empty() {
            return die("no runnable task: inspect dependencies or blocked work with lbo status");
        }
        said(repo, "wt", &[&repo.wt_of(&task)])?;
        let note = said(repo, "brief", &[&task])?;
        call(repo, "start", &[&task], out)?;
        out.say(format!("Dispatch {task} using {note}"));
        return Ok(());
    }
    if tasks.is_empty() {
        out.say(format!("Plan {fid} with lbo.sh tasks"));
        return Ok(());
    }
    loop {
        // A check can take long. Somebody may have halted the loop meanwhile, or the session that asked for this has
        // ended.
        let board = repo.board();
        if loop_field(&board, "status") == "HALT" {
            out.say(format!("loop: HALT {}", loop_field(&board, "note")));
            return Ok(());
        }
        if owner::session_over() {
            return die("the session that started this has ended; nothing more is done for it");
        }
        let gate = match gate_of(&board) {
            "" => "WORK",
            gate => gate,
        };
        match gate {
            "WORK" | "OPEN" => {
                let merged = array(&board, "tasks").iter().any(|task| task.get("wt").filter(|wt| !wt.is_null()).or_else(|| task.get("id")).and_then(Value::as_str) != Some("_int"));
                if merged {
                    integrate_clean(repo, out)?;
                }
            }
            "VERIFY" => {
                if outside(repo) {
                    integrate_clean(repo, out)?;
                }
                verify_plan(repo, out)?;
            }
            "LAND" => {
                if outside(repo) {
                    // new content; and look again whether to go on
                    integrate_clean(repo, out)?;
                    verify_plan(repo, out)?;
                    continue;
                }
                let feature = board.get("feature").unwrap_or(&Value::Null);
                match field(feature, "land") {
                    "ff" => call(repo, "land", &["ff"], out)?,
                    "squash" => {
                        let goal = feature.get("goal").filter(|goal| !matches!(goal, Value::Null | Value::Bool(false)));
                        let message = format!("{fid}: {}", goal.map_or_else(|| "completed work".to_string(), plain));
                        call(repo, "land", &["squash", &message], out)?;
                    }
                    _ => {
                        if repo.landing_tip()? != git::run(&repo.root, &["rev-parse", "HEAD"])? {
                            return call(repo, "gate", &[], out);
                        }
                        if repo.tree_of(&repo.integration()) != repo.tree_of("HEAD") {
                            verify_plan(repo, out)?;
                        }
                    }
                }
            }
            "CLOSED" => return call(repo, "close", &[], out),
            _ => return call(repo, "gate", &[], out),
        }
        call(repo, "gate", &["next"], out)?;
    }
}
