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
use crate::{Failure, owner, process, sys};

pub const TURN: &str = "__turn";
pub const SESSION: &str = "__session";
/// In the environment of a session and of all it starts, other in each session.
const MARK: &str = "LBO_SESSION_MARK";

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
    if let Some(folder) = std::env::var_os("LBO_SESSION_DIR").filter(|folder| !folder.is_empty()) {
        command.env("PWD", &folder).current_dir(folder).env_remove("LBO_SESSION_DIR");
    }
    // The driver's rules for its own git are not the session's.
    command.env_remove(crate::git::DRIVER);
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
    seen: Seen,
}

/// The file with the "pid|start time" of the session that runs, for a driver that starts after this turn was killed.
pub fn session_file(state: &Path) -> PathBuf {
    state.join("logs/loop-session")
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
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let mark = format!("{}.{clock}", std::process::id());
    command.args(argv).stdin(Stdio::null()).env(MARK, &mark);
    let session = command.spawn().map_err(|e| Failure::new(127, format!("cannot start a session: {e}")))?;
    let (limit, poll) = (limit.parse().unwrap_or(i64::MAX), poll.parse().unwrap_or(60));
    let seen = Seen { mark, known: HashMap::new(), groups: HashSet::new() };
    let mut turn = Turn { ctx, state: PathBuf::from(state), here: PathBuf::from(here), session, ended: None, seen };
    turn.look();
    let pid = turn.session.id();
    let note = session_file(&turn.state);
    let _ = fs::write(&note, format!("{pid}|{}\n", owner::started(&pid.to_string())));
    turn.watch(limit, poll, out);
    // One signal is enough: a second one changes nothing here.
    let is_told = sys::caught().is_some();
    if is_told {
        turn.stop();
    }
    let code = turn.wait();
    let _ = fs::remove_file(&note);
    Ok(ExitCode::from(if is_told { 143 } else { u8::try_from(code).unwrap_or(1) }))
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
        let mut looked = Instant::now();
        while !self.told() {
            let next = Instant::now() + Duration::from_secs(poll);
            while Instant::now() < next {
                if self.told() {
                    return;
                }
                if looked.elapsed() >= Duration::from_secs(1) {
                    self.look();
                    looked = Instant::now();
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

    fn look(&mut self) {
        let session = if self.has_ended() { None } else { i32::try_from(self.session.id()).ok() };
        self.seen.look(session);
    }

    /// With all it started: a tool's shell and its `lbo flow` would go on, and land work after the driver has gone.
    fn stop(&mut self) {
        self.look();
        self.seen.look_for_mark();
        self.seen.signal(sys::SIGTERM);
        // Look again for what they started meanwhile.
        for _ in 0..6 {
            self.look(); // the session is reaped, or it would still count as there
            if self.seen.known.is_empty() {
                return;
            }
            thread::sleep(Duration::from_millis(500));
        }
        for _ in 0..3 {
            self.look();
            self.seen.look_for_mark();
            if self.seen.known.is_empty() {
                return;
            }
            self.seen.signal(sys::SIGKILL);
            thread::sleep(Duration::from_millis(100));
        }
    }
}

struct Process {
    parent: i32,
    group: i32,
    started: String,
}

fn processes() -> HashMap<i32, Process> {
    let listed = process::read(process::command("ps").args(["-A", "-o", "pid=", "-o", "ppid=", "-o", "pgid=", "-o", "lstart="])).unwrap_or_default();
    let line = |line: &str| {
        let mut words = line.split_whitespace();
        let mut number = || words.next()?.parse::<i32>().ok();
        let (pid, parent, group) = (number()?, number()?, number()?);
        Some((pid, Process { parent, group, started: words.collect::<Vec<_>>().join(" ") }))
    };
    listed.lines().filter_map(line).collect()
}

/// The processes of a session. One that leaves its parent is no child of the session any more, so they are remembered while
/// it runs, each with its start time: a number alone may belong to another program later.
struct Seen {
    mark: String,
    known: HashMap<i32, String>,
    groups: HashSet<i32>,
}

impl Seen {
    fn look(&mut self, session: Option<i32>) {
        self.update(&processes(), session, i32::try_from(std::process::id()).unwrap_or(0));
    }

    /// Forgets what has ended, and adds what the known ones started and what is in their process groups.
    fn update(&mut self, all: &HashMap<i32, Process>, session: Option<i32>, me: i32) {
        // Until the session has its own process group it is in the group of this turn and of the driver.
        let mine = all.get(&me).map_or(0, |process| process.group);
        self.known.retain(|pid, started| all.get(pid).is_some_and(|process| process.started == *started));
        // The number of a group that has ended may be given again.
        self.groups.retain(|group| self.known.keys().any(|pid| all.get(pid).is_some_and(|process| process.group == *group)));
        if let Some((pid, process)) = session.and_then(|pid| Some((pid, all.get(&pid)?))) {
            self.known.insert(pid, process.started.clone());
        }
        loop {
            self.groups.extend(self.known.keys().filter_map(|pid| all.get(pid)).map(|process| process.group).filter(|group| *group > 1 && *group != mine));
            let is_new = |pid: &i32, process: &Process| {
                *pid > 1 && *pid != me && !self.known.contains_key(pid) && (self.known.contains_key(&process.parent) || self.groups.contains(&process.group))
            };
            let new: Vec<(i32, String)> = all.iter().filter(|(pid, process)| is_new(pid, process)).map(|(pid, process)| (*pid, process.started.clone())).collect();
            if new.is_empty() {
                break;
            }
            self.known.extend(new);
        }
    }

    /// One that left between two looks still has the session's mark in its environment. macOS does not show that of its own
    /// programs, such as /bin/sleep.
    fn look_for_mark(&mut self) {
        let mark = format!("{MARK}={}", self.mark);
        let marked: Vec<i32> = if cfg!(target_os = "macos") {
            let listed = process::command("ps").args(["-A", "-E", "-ww", "-o", "pid=", "-o", "command="]).stderr(Stdio::null()).output();
            let listed = listed.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned()).unwrap_or_default();
            listed.lines().filter(|line| line.split_whitespace().any(|word| word == mark)).filter_map(|line| line.split_whitespace().next()?.parse().ok()).collect()
        } else {
            let found = fs::read_dir("/proc").into_iter().flatten().flatten();
            let has_mark = |folder: &Path| fs::read(folder.join("environ")).is_ok_and(|all| all.split(|byte| *byte == 0).any(|word| word == mark.as_bytes()));
            found.filter(|entry| has_mark(&entry.path())).filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect()
        };
        let all = processes();
        let me = i32::try_from(std::process::id()).unwrap_or(0);
        for (pid, process) in marked.into_iter().filter(|pid| *pid > 1 && *pid != me).filter_map(|pid| Some((pid, all.get(&pid)?))) {
            self.known.insert(pid, process.started.clone());
        }
        self.update(&all, None, me);
    }

    fn signal(&self, signal: i32) {
        for pid in self.known.keys().filter(|pid| **pid > 1) {
            let _ = sys::kill(*pid, signal);
        }
    }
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

#[cfg(test)]
mod tests {
    use super::{Process, Seen};
    use std::collections::{HashMap, HashSet};

    fn table(rows: &[(i32, i32, i32, &str)]) -> HashMap<i32, Process> {
        rows.iter().map(|(pid, parent, group, started)| (*pid, Process { parent: *parent, group: *group, started: (*started).to_string() })).collect()
    }

    fn known(seen: &Seen) -> Vec<i32> {
        let mut all: Vec<i32> = seen.known.keys().copied().collect();
        all.sort_unstable();
        all
    }

    #[test]
    fn only_the_processes_of_the_session_are_known() {
        let mut seen = Seen { mark: String::new(), known: HashMap::new(), groups: HashSet::new() };
        // 10 is the driver, 11 this turn, 12 the session before it has a group of its own, 13 another program of the driver
        seen.update(&table(&[(10, 1, 10, "a"), (11, 10, 10, "a"), (12, 11, 10, "b"), (13, 10, 10, "b")]), Some(12), 11);
        assert_eq!(known(&seen), [12]);
        // 20 is a tool's shell in its own group, which started 21
        let all = [(10, 1, 10, "a"), (11, 10, 10, "a"), (12, 11, 12, "b"), (13, 10, 10, "b"), (20, 12, 20, "c"), (21, 20, 20, "c"), (30, 1, 30, "a")];
        seen.update(&table(&all), Some(12), 11);
        assert_eq!(known(&seen), [12, 20, 21]);
        // 20 has ended; 21 has no parent any more and has started 22, and 23 is new in its group
        seen.update(&table(&[(11, 10, 10, "a"), (12, 11, 12, "b"), (21, 1, 20, "c"), (22, 21, 22, "d"), (23, 1, 20, "d"), (30, 1, 30, "a")]), Some(12), 11);
        assert_eq!(known(&seen), [12, 21, 22, 23]);
        // all have ended, and another program has the number of one of them
        seen.update(&table(&[(11, 10, 10, "a"), (21, 1, 20, "e"), (24, 21, 20, "e")]), None, 11);
        assert_eq!(known(&seen), [0; 0]);
        seen.update(&table(&[(11, 10, 10, "a"), (21, 1, 20, "e"), (24, 21, 20, "e")]), None, 11);
        assert_eq!(known(&seen), [0; 0]);
    }
}
