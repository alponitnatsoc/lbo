//! `lbo exec`: runs one check, saves its full output and gives its own exit code. A watchdog stops the command's whole
//! process group when it prints nothing for the quiet time or runs past the limit (124). While it runs,
//! logs/<name>.log.run says so, for `watch` and `stale`; each run is a line of logs/runs.jsonl, the proof for `land`.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::check_lines::is_only_described;
use crate::cmd::worktrees::{KINDS, note_left};
use crate::context::{Ctx, Project, cksum, make_folder, plain_name};
use crate::landing::Repo;
use crate::model::{self, text};
use crate::out::Out;
use crate::rules::in_session;
use crate::secrets::{has_one, hide_in};
use crate::time::Seconds;
use crate::{Failure, check_sandbox, content, git, outside, process, sys, unset};

pub struct Request<'a> {
    /// Where the caller stands. The check runs here, or in the worktree that has the requirement's change.
    pub folder: &'a Path,
    /// `-n`: every run must pass.
    pub times: u32,
    /// `--max` and `--quiet`, in minutes; without them the history and the settings decide.
    pub max: Option<i64>,
    pub quiet: Option<i64>,
    pub name: &'a str,
    pub command: &'a str,
    /// Why it runs, when not to prove the content: such a run is no evidence for landing.
    pub purpose: Option<&'a str>,
}

/// logs/<name>.log.run
#[derive(Serialize)]
struct Running<'a> {
    pid: u32,
    pg: i32,
    name: String,
    cmd: &'a str,
    cwd: &'a str,
    log: &'a str,
    start: i64,
    max: i64,
    quiet: i64,
    usual: &'a Option<Value>,
}

/// A line of logs/runs.jsonl
#[derive(Serialize)]
struct Run<'a> {
    cwd: &'a str,
    prefix: &'a str,
    name: &'a str,
    invocation: &'a str,
    repeat: u32,
    i: u32,
    start: i64,
    secs: i64,
    rc: i32,
    req: &'a str,
    cmd: &'a str,
    commit: &'a str,
    tree: &'a str,
    unsaved: Vec<&'a str>,
    log: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    made: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    purpose: Option<&'a str>,
    /// It ran outside the sandbox for checks, as the person approved.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    outside: bool,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn real(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok().filter(|real| real.is_dir())
}

fn array<'a>(value: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    value.get(name).and_then(Value::as_array).into_iter().flatten()
}

fn string<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// jq's `.[name] // empty`.
fn given<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get(name).filter(|v| !matches!(v, Value::Null | Value::Bool(false)))
}

fn whole(value: Option<&Value>, otherwise: i64) -> i64 {
    value.and_then(Value::as_f64).map_or(otherwise, |n| n as i64)
}

/// Where `exec` must run instead of `from`; None when `from` will do (`exec_folder`).
pub fn folder_for(ctx: &Ctx, project: &Project, requirement: &str, from: &Path) -> Result<Option<PathBuf>, Failure> {
    let state = &project.state;
    let board: Value = model::read(&project.board())?;
    let here = real(from).unwrap_or_else(|| from.to_path_buf());
    let full = state.join("full");
    if full.join(".git").exists()
        && array(&board, "steps").any(|step| string(step, "id") == "full")
        && !real(state).is_some_and(|state| here.starts_with(state))
    {
        let busy = array(&board, "tasks").any(|task| string(task, "status") == "IN_PROGRESS")
            || array(&board, "steps").any(|step| string(step, "id") != "full");
        if busy {
            return Err(Failure::new(1, format!(
                "no check was run: the full run and other work are running, and {} is the folder of neither. Call exec from inside {state}/full or {state}/wt/<worktree>",
                here.display(), state = state.display()
            )));
        }
        return Ok(Some(full));
    }
    if requirement.is_empty() {
        return Ok(None);
    }
    let Some(worktrees) = real(&state.join("wt")) else { return Err(Failure::silent(1)) };
    let parent = worktrees.parent().unwrap_or(state);
    let inside = format!("{}/", here.display());
    if here.starts_with(&worktrees)
        || here.starts_with(parent.join("full"))
        || KINDS.iter().any(|kind| inside.starts_with(&format!("{}/build-{kind}.", parent.display())))
    {
        return Ok(None); // full: what has landed, for the full run of a batch
    }
    let closed = board.pointer("/feature/gate").and_then(Value::as_str) == Some("CLOSED") && array(&board, "tasks").next().is_none();
    if closed {
        return Ok(None); // the board still names it until the next one starts
    }
    // A running task works in its worktree; a running step in _int, as its brief says, unless its role has no worktree.
    let tasks = array(&board, "tasks").filter(|task| string(task, "status") == "IN_PROGRESS");
    let mut used: Vec<String> = tasks.map(|task| text(given(task, "wt").or_else(|| task.get("id")).unwrap_or(&Value::Null))).collect();
    let steps = array(&board, "steps").filter(|step| !["architect", "analyst", "decider"].contains(&string(step, "role")));
    used.extend(steps.map(|_| "_int".to_string()));
    used.sort();
    used.dedup();
    if used.is_empty() {
        used.push("_int".to_string());
    }
    let [used] = used.as_slice() else {
        let list: String = used.iter().map(|name| format!("\n  {}/{name}", worktrees.display())).collect();
        return Err(Failure::new(1, format!(
            "no check was run: work is running in several worktrees, and {} is not one of them. Call exec from inside the right one:{list}",
            here.display()
        )));
    };
    let worktree = worktrees.join(used);
    if !worktree.join(".git").exists() {
        // `land` removes the worktrees, and then the checkout has the change
        let backlog: Value = model::read(&ctx.backlog_file(state))?;
        if array(&backlog, "items").any(|item| string(item, "id") == requirement && item.get("checkpoint").is_some_and(|c| !c.is_null())) {
            return Ok(None);
        }
        return Err(Failure::new(1, format!(
            "no check was run: {requirement} has no worktree {used} yet, and {} does not have its change. Create it first: lbo.sh wt {used}",
            here.display()
        )));
    }
    let below = git::read(from, &["rev-parse", "--show-prefix"]).unwrap_or_default();
    let below = below.strip_suffix('/').unwrap_or(&below);
    let same = worktree.join(below);
    Ok(Some(if !below.is_empty() && same.is_dir() { same } else { worktree }))
}

/// A command as the caller's shell would start it: lbo.sh does not export its own LBO_CONFIG_DEFAULTS.
fn bash() -> std::process::Command {
    let mut command = process::command("bash");
    if std::env::var_os("LBO_CONFIG_DEFAULTS").is_none() {
        command.env_remove("LBO_CONFIG_DEFAULTS");
    }
    command
}

/// The names the command expands that nothing sets (`unset_in`).
fn unset_names(command: &str, folder: &Path) -> Vec<String> {
    let mut names = unset::expanded(command);
    let shell = || {
        let mut shell = bash();
        if let Some(desk) = check_sandbox::on() {
            check_sandbox::environment(&mut shell, &desk);
        }
        shell
    };
    names.retain(|name| {
        !unset::set_by_the_shell(name)
            && !shell().args(["-c", "[ -n \"${!1+x}\" ]", "_", name]).current_dir(folder).status().is_ok_and(|s| s.success())
    });
    names
}

/// The records in runs.jsonl of runs in `folder` that started since the task did; only the first of an `-n` run.
fn runs_since(file: &Path, folder: &str, since: f64) -> Result<usize, Failure> {
    let Ok(bytes) = fs::read(file) else { return Ok(0) };
    let mut count = 0;
    for record in serde_json::Deserializer::from_slice(&bytes).into_iter::<Value>() {
        let record = record.map_err(|e| Failure::new(5, format!("cannot read {}: {e}", file.display())))?;
        let started = record.get("start").and_then(Value::as_f64);
        if string(&record, "cwd") == folder && started.is_some_and(|start| start >= since) && record.get("i").and_then(Value::as_i64) == Some(1) {
            count += 1;
        }
    }
    Ok(count)
}

/// TERM to the whole group, and KILL three seconds later.
fn stop_group(group: i32) {
    let _ = sys::kill_group(group, sys::SIGTERM);
    thread::sleep(Duration::from_secs(3));
    let _ = sys::kill_group(group, sys::SIGKILL);
}

enum End {
    Exited(i32),
    TimedOut(String),
    /// lbo itself was told to stop; the command's group is gone.
    Interrupted,
}

struct Limits {
    max: i64,
    quiet: i64,
    /// Seconds per "minute" (tests shorten it).
    minute: i64,
}

fn watch(child: &mut Child, group: i32, log: &Path, start: i64, limits: &Limits) -> End {
    let mut naps = 0;
    let stopped = loop {
        if sys::caught().is_some() {
            stop_group(group);
            let _ = child.wait();
            return End::Interrupted;
        }
        match child.try_wait() {
            Ok(Some(status)) => return End::Exited(process::exit_code(status)),
            Ok(None) => {}
            Err(_) => return End::Exited(127),
        }
        // A check that takes no time costs no second.
        thread::sleep(Duration::from_millis(if naps < 100 { 10 } else { 100 }));
        naps += 1;
        let now = now();
        let written = Seconds::modified(log).map_or(now, |moment| moment.0.floor() as i64);
        if now - start >= limits.max.saturating_mul(limits.minute) {
            break format!("ran past the {}m limit", limits.max);
        }
        if now - written >= limits.quiet.saturating_mul(limits.minute) {
            break format!("no output for {}m", limits.quiet);
        }
    };
    stop_group(group);
    let _ = child.wait();
    if sys::caught().is_some() {
        return End::Interrupted;
    }
    End::TimedOut(stopped)
}

/// The last lines of a file, as `tail` shows them.
fn tail(file: &Path, lines: usize) -> Vec<u8> {
    let bytes = fs::read(file).unwrap_or_default();
    let all: Vec<&[u8]> = bytes.split_inclusive(|&b| b == b'\n').collect();
    all.get(all.len().saturating_sub(lines)..).unwrap_or_default().concat()
}

fn write_failure(file: &Path, error: &std::io::Error) -> Failure {
    Failure::new(1, format!("cannot write {}: {error}", file.display()))
}

fn append(file: &Path, bytes: &[u8]) -> Result<(), Failure> {
    let opened = OpenOptions::new().append(true).create(true).open(file);
    opened.and_then(|mut f| f.write_all(bytes)).map_err(|e| write_failure(file, &e))
}

/// Runs the check `request.times` times and returns the exit code of the last run: 0 when all passed, 124 past a limit,
/// 143 when lbo was told to stop. What `lbo exec` prints goes to `out`. Refusals come back as a `Failure`.
pub fn run(ctx: &Ctx, request: &Request, out: &mut Out) -> Result<u8, Failure> {
    if has_one(request.command) {
        return Err(Failure::new(1, "no check was run: the command has something like a key, a token or a password in it, and lbo saves every command. Put it into the environment, and name only the variable in the command ($NAME)".to_string()));
    }
    if is_only_described(request.command) {
        return Err(Failure::new(1, format!(
            "no check was run: this describes a diffcheck, and a shell would act on characters in it: {}. Landing compares the changed files itself, so such a line is \
             not needed. Describe it as \"diffcheck <id>: <text>\", or list the command: lbo.sh backlog set <id> '{{\"checks\": [...]}}'",
            request.command
        )));
    }
    let config = ctx.config()?;
    let project = ctx.project()?;
    let state = &project.state;
    let board: Value = model::read(&project.board())?;
    let requirement = board.pointer("/feature/id").and_then(Value::as_str).unwrap_or_default();
    if let Some(refused) = Repo::new(ctx, &project)?.refused_release(request.command) {
        return Err(Failure::new(1, refused));
    }
    // A person who types it in a terminal has decided it.
    if (in_session() || !std::io::stdout().is_terminal()) && let Some(refused) = Repo::new(ctx, &project)?.refused_command(request.command, in_session()) {
        return Err(Failure::new(1, refused));
    }
    let mut name = plain_name(request.name.as_bytes());
    if !requirement.is_empty()
        && let Some(short) = name.strip_prefix(&format!("{requirement}-"))
    {
        name = short.to_string();
    }
    // The change is in a worktree: a check called from another folder, such as the main checkout, would test other code.
    let redirect = folder_for(ctx, &project, requirement, request.folder)?;
    if let Some(folder) = &redirect {
        let from = real(request.folder).unwrap_or_else(|| request.folder.to_path_buf());
        out.say(format!("exec: running in {}, not in {}", folder.display(), from.display()));
    }
    let folder = redirect.unwrap_or_else(|| request.folder.to_path_buf());
    let here_path = fs::canonicalize(&folder).map_err(|e| Failure::new(1, format!("cannot enter {}: {e}", folder.display())))?;
    let here = here_path.to_string_lossy().into_owned();
    // The shell had `cd`d there, so PWD names it; for the current folder the inherited one stays.
    let moved = std::env::current_dir().ok().is_none_or(|current| real(&folder) != real(&current));
    let prefix = git::read(&folder, &["rev-parse", "--show-prefix"]).unwrap_or_default();
    let minute = match std::env::var("LBO_MIN_S") {
        Ok(text) if !text.is_empty() => text.parse().unwrap_or(0),
        _ => 60,
    };
    let command = request.command;
    let key = cksum(command.as_bytes()).to_string();
    let logs = state.join("logs");
    make_folder(&logs)?;
    let history = logs.join("durations.json");
    let runs = logs.join("runs.jsonl");
    if !history.is_file() {
        fs::write(&history, "{}\n").map_err(|e| write_failure(&history, &e))?;
    }
    let usual: Option<Value> = given(&model::read::<Value>(&history)?, &key).cloned();
    let quiet = request.quiet.unwrap_or_else(|| whole(given(&config, "check_quiet_min"), 5));
    // Twice the last passing run of this command, at least 5 minutes; with no history, the config value.
    let max = request.max.unwrap_or_else(|| match &usual {
        Some(usual) => ((whole(Some(usual), 0) * 2 + 59) / 60).max(5),
        None => whole(given(&config, "check_max_min"), 30),
    });
    let limits = Limits { max, quiet, minute };

    // A running task gets at most check_runs_max check runs (an -n run counts once); past that its agent hands off.
    let mut task = None;
    for running in array(&board, "tasks").filter(|task| string(task, "status") == "IN_PROGRESS") {
        let worktree = given(running, "wt").or_else(|| running.get("id")).map(text).unwrap_or_default();
        if real(&state.join("wt").join(worktree)).is_some_and(|path| here_path.starts_with(path)) {
            task = Some(running);
        }
    }
    if let Some(task) = task {
        let id = task.get("id").map(text).unwrap_or_default();
        if request.times > 1 && given(task, "fix").map_or_else(|| "0".to_string(), text) == "0" {
            return Err(Failure::new(1, format!(
                "{id} is not a fix task: run its check once. Repeated runs (-n) are for a fix task made from an intermittent failure, or for VERIFY"
            )));
        }
        let limit = given(&config, "check_runs_max").map_or_else(|| "6".to_string(), text);
        let used = runs_since(&runs, &here, whole(given(task, "started_at"), 0) as f64)?;
        if limit.parse().map_or(true, |limit: usize| used >= limit) {
            return Err(Failure::new(1, format!(
                "check run limit reached for {id} ({used} of {limit} since it started). Do not run more checks: hand off with what you have, the last EXIT lines and their log paths."
            )));
        }
    }
    let missing = unset_names(command, &folder);
    if !missing.is_empty() {
        return Err(Failure::new(1, format!(
            "no check was run: nothing sets {}, so the command would run with a part missing. Report the name; do not fill it in. Where empty is meant, the check itself has to say so: ${{NAME:-}}",
            missing.join(" ")
        )));
    }
    if command.contains("$(mktemp") || command.contains("`mktemp") {
        out.say("note: this command makes a new temporary folder on every run; if it is a build folder (-derivedDataPath, a target dir), every run is a full build. Reuse one folder per worktree.");
    }
    if outside::left_to_driver(state, command) {
        out.say("note: the person approved this check to run outside the sandbox, so lbo-loop runs it itself at the landing. Here your own sandbox can stop it: a failure for that reason says nothing about the change");
    }
    let random = |n: u32| RandomState::new().hash_one(n) % 32768;
    let invocation = format!("{}-{}-{}", std::process::id(), random(1), random(2));

    let _catch = sys::catch(&[sys::SIGTERM, sys::SIGINT, sys::SIGHUP]);
    let interrupted = || if sys::caught().is_some() { Err(Failure::silent(143)) } else { Ok(()) };
    let dashed = if requirement.is_empty() { String::new() } else { format!("{requirement}-") };
    let mut rc = 0;
    let mut why = None;
    let mut log = PathBuf::new();
    for i in 1..=request.times {
        interrupted()?;
        let number = if request.times > 1 { format!("-{i}") } else { String::new() };
        let log_text = format!("{}/logs/{dashed}{name}{number}.log", state.display());
        log = PathBuf::from(&log_text);
        let record = PathBuf::from(format!("{log_text}.run"));
        let start = now();
        File::create(&log).map_err(|e| write_failure(&log, &e))?;
        // What it tests, for `land`: the files as they are now, before the check itself writes any.
        let at = git::read(&folder, &["rev-parse", "-q", "--verify", "HEAD"]).unwrap_or_default();
        let tree = content::content(&project, &folder);
        let was: Vec<OsString> = content::loose(&project, &folder);
        let unsaved = git::read(&folder, &["-c", "core.quotePath=false", "--no-optional-locks", "status", "--porcelain"]).unwrap_or_default();
        interrupted()?;

        let opened = File::create(&log).and_then(|out| Ok((out.try_clone()?, out)));
        let (errors, output) = opened.map_err(|e| write_failure(&log, &e))?;
        let boxed = match check_sandbox::on() {
            Some(desk) => Some((check_sandbox::Temp::new(&desk)?, desk)),
            None => None,
        };
        let is_outside = boxed.as_ref().is_some_and(|(_, desk)| outside::has(desk, command));
        let watched = match &boxed {
            Some((_, desk)) if is_outside => Some(outside::Watched::begin(ctx, desk, &folder, &[&log, &record])?),
            _ => None,
        };
        let mut shell = match &boxed {
            Some((temp, desk)) => check_sandbox::bash(desk, &folder, &temp.0, is_outside)?,
            None => bash(),
        };
        shell.args(["-e", "-o", "pipefail", "-c", command]).current_dir(&folder);
        shell.stdin(Stdio::null()).stdout(output).stderr(errors).process_group(0);
        if moved {
            shell.env("PWD", &folder);
        }
        let spawned = shell.spawn();
        drop(shell);
        let end = match spawned {
            Ok(mut child) => {
                let group = i32::try_from(child.id()).unwrap_or(0);
                let mut text = serde_json::to_string_pretty(&Running {
                    pid: std::process::id(),
                    pg: group,
                    name: format!("{dashed}{name}{number}"),
                    cmd: command,
                    cwd: &here,
                    log: &log_text,
                    start,
                    max: limits.max,
                    quiet: limits.quiet,
                    usual: &usual,
                })
                .unwrap_or_default();
                text.push('\n');
                if let Err(e) = fs::write(&record, text) {
                    stop_group(group);
                    let _ = child.wait();
                    return Err(write_failure(&record, &e));
                }
                let end = watch(&mut child, group, &log, start, &limits);
                if boxed.is_some() {
                    let _ = sys::kill_group(group, sys::SIGKILL); // what it left running has no say in what comes next
                }
                end
            }
            Err(e) => {
                append(&log, format!("bash: {e}\n").as_bytes())?;
                End::Exited(126)
            }
        };
        let changed = watched.as_ref().and_then(outside::Watched::changed);
        drop(watched);
        let secs = now() - start;
        if let Some((temp, _)) = &boxed {
            // its name is another one in each run, and what two runs say is compared
            let text = String::from_utf8_lossy(&fs::read(&log).unwrap_or_default()).replace(&*temp.0.to_string_lossy(), "$TMPDIR");
            fs::write(&log, text).map_err(|e| write_failure(&log, &e))?;
        }
        drop(boxed);
        hide_in(&log);
        if let Some(changed) = changed {
            let _ = fs::remove_file(&record);
            return Err(Failure::new(outside::CHANGED, format!("{}{changed}\n  the check: {command}", outside::SAID)));
        }
        note_left(state, &here_path);
        why = None;
        rc = match end {
            End::Exited(code) => code,
            End::TimedOut(reason) => {
                let line = format!("lbo exec: TIMEOUT, stopped after {}: {reason}\n", Seconds(secs as f64).as_clock());
                append(&log, line.as_bytes())?;
                why = Some(reason);
                124
            }
            End::Interrupted => {
                let _ = fs::remove_file(&record);
                return Err(Failure::silent(143));
            }
        };
        let _ = fs::remove_file(&record);
        let made = content::loose(&project, &folder).into_iter().filter(|file| !was.contains(file));
        let mut line = serde_json::to_string(&Run {
            cwd: &here,
            prefix: &prefix,
            name: &name,
            invocation: &invocation,
            repeat: request.times,
            i,
            start,
            secs,
            rc,
            req: requirement,
            cmd: command,
            commit: &at,
            tree: &tree,
            unsaved: unsaved.lines().take(20).collect(),
            log: &log_text,
            made: made.map(|file| file.to_string_lossy().into_owned()).collect(),
            purpose: request.purpose,
            outside: is_outside,
        })
        .unwrap_or_default();
        line.push('\n');
        append(&runs, line.as_bytes())?;
        if rc == 0 && request.purpose.is_none() {
            remember(&history, &key, secs)?;
        }
        out.say(format!("RUN {i}/{} EXIT {rc}  {}  log: {log_text}", request.times, Seconds(secs as f64).as_clock()));
        if rc != 0 || out.broken() {
            break;
        }
    }
    if rc == 0 {
        out.say("PASS");
    } else {
        match &why {
            Some(why) => out.say(format!("TIMEOUT (exit 124): {why}. A hang, not a slow pass; last lines:")),
            None => out.say(format!("FAIL (exit {rc}); last lines:")),
        }
        out.bytes(&tail(&log, 15));
    }
    if out.broken() {
        return Ok(141); // the reader left, as SIGPIPE ended the shell
    }
    // The check's own code must not say what only lbo says.
    Ok(u8::try_from(rc).ok().filter(|rc| *rc != outside::CHANGED || check_sandbox::on().is_none()).unwrap_or(1))
}

/// Keeps how long the last passing run of this command took.
fn remember(history: &Path, key: &str, secs: i64) -> Result<(), Failure> {
    let mut known: Map<String, Value> = model::read(history)?;
    known.insert(key.to_string(), Value::from(secs));
    let mut text = serde_json::to_string_pretty(&known).unwrap_or_default();
    text.push('\n');
    let new = PathBuf::from(format!("{}.tmp.{}", history.display(), std::process::id()));
    fs::write(&new, text).and_then(|()| fs::rename(&new, history)).map_err(|e| write_failure(history, &e))
}
