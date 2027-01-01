//! One turn of the loop, in processes of their own (`run_turn`, `run_once`, `watch`, `stop_session`, `ask`).
//!
//! The driver starts `drive <loop.sh> __turn ...`, which keeps the driver's locks while the session runs, even when the
//! driver is killed, stops the session past its limit, and shows its questions. That starts
//! `drive <loop.sh> __session <command...>`, which becomes the session: a process group of its own, its own pid as the
//! owner of its work.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::context::Ctx;
use crate::out::Out;
use crate::{Failure, process, sys};

pub const TURN: &str = "__turn";
pub const SESSION: &str = "__session";

const AS_NEW: &[i32] = &[sys::SIGINT, sys::SIGQUIT, sys::SIGHUP, sys::SIGTERM, sys::SIGPIPE];

/// `drive <loop.sh>` once more, as `ps` must show a loop driver.
pub fn this_program(ctx: &Ctx, part: &str) -> Command {
    let program = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("lbo-core"));
    let mut command = process::command(program);
    command.arg("drive").arg(&ctx.script).arg(part);
    // The shell did not pass this one on unless the person had set it.
    if std::env::var_os("LBO_CONFIG_DEFAULTS").is_none() {
        command.env_remove("LBO_CONFIG_DEFAULTS");
    }
    command
}

/// A command line of the environment, such as LBO_CLOCK_CMD, split as the shell split it.
pub fn words_of(name: &str) -> Option<Vec<String>> {
    let text = std::env::var(name).ok().filter(|text| !text.is_empty())?;
    Some(text.split_ascii_whitespace().map(str::to_string).collect())
}

/// What `$(${LBO_CLOCK_CMD:-date +%s})` printed.
pub fn clock_says(words: &[String], given: impl FnOnce(&mut Command)) -> String {
    let Some((program, args)) = words.split_first() else { return String::new() };
    let mut command = process::command(program);
    given(&mut command);
    let answer = command.args(args).stderr(Stdio::inherit()).output();
    let text = answer.map(|a| String::from_utf8_lossy(&a.stdout).into_owned()).unwrap_or_default();
    text.trim_end_matches('\n').to_string()
}

/// `run_once`: this process becomes the session.
pub fn session(argv: &[String]) -> Result<ExitCode, Failure> {
    let Some((program, args)) = argv.split_first() else { return Ok(ExitCode::from(127)) };
    let mut command = Command::new(program);
    command.args(args).process_group(0);
    sys::default_signals(&mut command, AS_NEW);
    command.env("LBO_OWNER_PID", std::process::id().to_string());
    // A sandbox may not let the session's commands find it.
    let namespace = fs::read_link("/proc/self/ns/pid").map(|link| link.into_os_string()).unwrap_or_default();
    command.env("LBO_OWNER_NS", namespace).env("LBO_LOOP_SESSION", "1");
    if let Some(clock) = words_of("LBO_CLOCK_CMD") {
        command.env("LBO_NOW", clock_says(&clock, |_| {}));
    }
    let error = command.exec();
    let _ = writeln!(std::io::stderr(), "loop: cannot start {program}: {error}");
    Ok(ExitCode::from(127))
}

struct Turn<'a> {
    ctx: &'a Ctx,
    state: PathBuf,
    here: PathBuf,
    session: Child,
    ended: Option<i32>,
}

/// `__turn <descriptor> <descriptor> <state> <scripts> <time limit> <poll> <command...>`
pub fn turn(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let [agents, driver, state, here, limit, poll, argv @ ..] = args else { return Err(Failure::new(2, "lbo-loop: a turn is started by the driver")) };
    // Neither the CLI nor any daemon it starts may retain the driver locks.
    for descriptor in [agents, driver] {
        if let Ok(descriptor) = descriptor.parse() {
            let _ = sys::close_on_exec(descriptor);
        }
    }
    // As a background job of the shell: Ctrl-C is the driver's, and what is printed may have no reader.
    sys::ignore(sys::SIGINT);
    sys::ignore(sys::SIGQUIT);
    let _catch = sys::catch(&[sys::SIGTERM, sys::SIGHUP]);
    let mut command = this_program(ctx, SESSION);
    command.args(argv).stdin(Stdio::null());
    let session = command.spawn().map_err(|e| Failure::new(127, format!("cannot start a session: {e}")))?;
    let (limit, poll) = (limit.parse().unwrap_or(i64::MAX), poll.parse().unwrap_or(60));
    let mut turn = Turn { ctx, state: PathBuf::from(state), here: PathBuf::from(here), session, ended: None };
    turn.watch(limit, poll, out);
    // One signal is enough: a second one changes nothing here.
    if sys::caught().is_some() {
        turn.stop();
        turn.wait();
        return Ok(ExitCode::from(143));
    }
    Ok(ExitCode::from(u8::try_from(turn.wait()).unwrap_or(1)))
}

impl Turn<'_> {
    fn has_ended(&mut self) -> bool {
        if self.ended.is_none() {
            self.ended = self.session.try_wait().ok().flatten().map(process::exit_code);
        }
        self.ended.is_some()
    }

    fn wait(&mut self) -> i32 {
        match self.ended {
            Some(code) => code,
            None => self.session.wait().map_or(127, process::exit_code),
        }
    }

    fn told(&mut self) -> bool {
        sys::caught().is_some() || self.has_ended()
    }

    /// Stops the session past the time limit, or when its task shows no activity. Returns when the session has ended,
    /// has been stopped, or this process is told to stop.
    fn watch(&mut self, limit: i64, poll: u64, out: &mut Out) {
        let mut passed: i64 = 0;
        while !self.told() {
            let next = Instant::now() + Duration::from_secs(poll);
            while Instant::now() < next {
                if self.told() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            passed = passed.saturating_add(i64::try_from(poll).unwrap_or(60));
            ask(&self.state, &self.here, out);
            let why = if passed >= limit { Some(format!("time limit of {limit}s reached")) } else { self.stale() };
            let Some(why) = why else { continue };
            if self.told() {
                return;
            }
            let _ = writeln!(std::io::stderr(), "loop: stopping the session ({why})");
            self.stop();
            return;
        }
    }

    /// The first STALE line. A signal that arrives meanwhile does not wait for it.
    fn stale(&mut self) -> Option<String> {
        let mut command = process::command(self.here.join("lbo.sh"));
        command.env("LBO_HOME", &self.ctx.home).arg("stale").stderr(Stdio::null());
        let asked = thread::spawn(move || command.output());
        while !asked.is_finished() {
            if sys::caught().is_some() {
                self.stop();
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let answer = asked.join().ok()?.ok()?;
        String::from_utf8_lossy(&answer.stdout).lines().find(|line| line.starts_with("STALE")).map(str::to_string)
    }

    /// With all it started: a tool's shell and its `lbo flow` would go on, and land work after the driver has gone.
    fn stop(&mut self) {
        if self.has_ended() {
            return;
        }
        let Ok(session) = i32::try_from(self.session.id()) else { return };
        let mut left = descendants(&[session]);
        signal_all(&left, sys::SIGTERM);
        // Their parents may be gone by now, so go by the list; look again for what they started meanwhile.
        for _ in 0..6 {
            self.has_ended(); // reaped, or it would still count as there
            left.retain(|pid| sys::kill(*pid, 0).is_ok());
            if left.is_empty() {
                return;
            }
            thread::sleep(Duration::from_millis(500));
            left = descendants(&left);
        }
        signal_all(&left, sys::SIGKILL);
    }
}

fn signal_all(processes: &[i32], signal: i32) {
    for pid in processes.iter().filter(|pid| **pid > 1) {
        let _ = sys::kill(*pid, signal);
    }
}

/// These processes and everything they started.
fn descendants(roots: &[i32]) -> Vec<i32> {
    let listed = process::read(process::command("ps").args(["-A", "-o", "pid=", "-o", "ppid="])).unwrap_or_default();
    let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
    for line in listed.lines() {
        let mut words = line.split_whitespace().filter_map(|word| word.parse().ok());
        if let (Some(pid), Some(parent)) = (words.next(), words.next()) {
            children.entry(parent).or_default().push(pid);
        }
    }
    let mut all = roots.to_vec();
    let mut seen = HashSet::new();
    let mut next = 0;
    let mut found = Vec::new();
    while let Some(&pid) = all.get(next) {
        next += 1;
        if seen.insert(pid) {
            found.push(pid);
            all.extend(children.get(&pid).into_iter().flatten());
        }
    }
    found
}

/// The values of a file of JSON values, one after another; None when it is not that (`jq -n '[inputs]'`).
fn inputs(file: &Path) -> Option<Vec<Value>> {
    let content = fs::read(file).ok()?;
    serde_json::Deserializer::from_slice(&content).into_iter().collect::<Result<_, _>>().ok()
}

/// Saves how many lines of the decision log have been looked at; empty when it cannot be counted.
pub fn looked_at(state: &Path) {
    let count = inputs(&state.join("decisions.jsonl")).map_or(String::new(), |all| format!("{}\n", all.len()));
    let _ = fs::write(state.join("logs/questions-shown"), count);
}

fn raw(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
        None => "null".to_string(),
    }
}

/// Prints the questions that a session has asked since the last look.
pub fn ask(state: &Path, here: &Path, out: &mut Out) {
    let log = state.join("decisions.jsonl");
    if fs::metadata(&log).map_or(0, |about| about.len()) == 0 {
        return;
    }
    let was = fs::read_to_string(state.join("logs/questions-shown")).unwrap_or_default();
    let was = was.trim();
    if let (Some(all), Ok(was)) = (inputs(&log), if was.is_empty() { Ok(0) } else { was.parse::<usize>() }) {
        let new: Vec<&Value> = all.iter().skip(was).collect();
        // The last entry of each id, by id (`group_by(.id)[] | last`).
        let mut last = std::collections::BTreeMap::new();
        for entry in new {
            let id = entry.get("id");
            last.insert((id.and_then(Value::as_str).map(str::to_string), raw(id)), entry);
        }
        let script = here.join("lbo.sh");
        let script = script.display();
        for entry in last.values() {
            let decision = entry.get("decision").and_then(Value::as_str).unwrap_or_default();
            if !(decision.starts_with("ASK") || decision.starts_with("PARK")) {
                continue;
            }
            let (id, question, why) = (raw(entry.get("id")), raw(entry.get("question")), raw(entry.get("why")));
            out.raw(format!(
                "loop: A QUESTION FOR YOU, {id}: {question}\n  -> {decision}\n  why: {why}\n  The run goes on with other work. Your answer, now or later, from another terminal in this repository; a yes begins with APPROVE:\n  {script} decide --by person {id} \"<question>\" \"<answer>\" \"<why>\"\n"
            ));
        }
    }
    looked_at(state);
}
