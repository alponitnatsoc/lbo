//! Random sequences of `usage`, `start`, `finish`, real limits and passing time, in three projects on two runtimes, run
//! with the real program and compared with a plain model of what the accounts really used. Two things must hold:
//! - lbo never counts less than was used, so it does not run past the limit;
//! - it counts at most the estimates (or costs) of work since the last figure too much, and waits for the real reset when
//!   it was told one, so it does not idle.
//!
//! lbo cannot know of a reset that nobody told it about. The model tracks that in `State::sure`, and then checks nothing
//! until the next figure with a reset.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{Value, json};

const WINDOW: i64 = 18000;
const START: i64 = 1_800_000_000;
const PROJECTS: [(&str, usize); 3] = [("one", 0), ("two", 0), ("three", 1)];
const RUNTIMES: [&str; 2] = ["claude", "codex"];
const ROUNDING: f64 = 0.06;

struct Random(u64);

impl Random {
    fn below(&mut self, limit: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as i64 % limit
    }
    fn tenths(&mut self, limit: i64) -> f64 {
        self.below(limit) as f64 / 10.0
    }
}

/// A piece of work that counts since the last figure or reset, with what lbo should count for it.
struct Work {
    project: usize,
    id: String,
    counts: f64,
    used: f64,
    runs: bool,
    started: i64,
}

impl Work {
    /// An agent works for a window at most. After that lbo takes its row for one that was left behind.
    fn is_live(&self, now: i64) -> bool {
        self.runs && now - self.started < WINDOW
    }
}

/// How sure lbo can be of the window that is really open.
#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// It was told the reset.
    Told,
    /// The window follows one of which it was told the reset, so it saw this one begin.
    Sure,
    Lost,
}

/// What one account really used.
struct Account {
    end: i64,
    used: f64,
    state: State,
    work: Vec<Work>,
}

impl Account {
    /// The window ends at its time; the next one opens at the first use after it.
    fn pass(&mut self, now: i64) {
        if self.end != 0 && self.end <= now {
            (self.end, self.used) = (0, 0.0);
            self.state = if self.state == State::Told { State::Sure } else { State::Lost };
            self.work.retain(|work| work.runs);
        }
    }
    fn consume(&mut self, percent: f64, now: i64) {
        self.pass(now);
        if self.end == 0 {
            self.end = now + WINDOW;
        }
        self.used += percent;
    }
}

struct Lbo {
    home: PathBuf,
    now: i64,
    log: Vec<String>,
}

impl Lbo {
    fn run(&mut self, project: usize, command: &str, options: &[&str], words: &[&str]) -> Output {
        let folder = self.home.join("projects").join(PROJECTS[project].0);
        let mut call = Command::new(env!("CARGO_BIN_EXE_lbo-core"));
        call.arg(command).arg("--home").arg(&self.home).arg("--project").arg(&folder).arg("--lane").arg(&folder).arg("--root").arg(&folder);
        call.args(["--tiers", "worker=t2"]).args(options).arg("--").args(words).env("LBO_NOW", self.now.to_string()).env_remove("LBO_LOCK");
        let output = call.output().unwrap();
        if command != "used" {
            self.log.push(format!("{:>6} {} {command} {options:?} {words:?} -> {:?}", self.now - START, PROJECTS[project].0, output.status.code()));
        }
        output
    }
    fn must(&mut self, project: usize, command: &str, options: &[&str], words: &[&str]) -> String {
        let output = self.run(project, command, options, words);
        assert!(output.status.success(), "{}\n{}", self.log.join("\n"), String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    }
    fn used(&mut self, runtime: usize) -> f64 {
        self.must(0, "used", &["--runtime", RUNTIMES[runtime]], &[]).lines().next().unwrap().parse().unwrap()
    }
    fn wait_until(&self, project: usize) -> Option<i64> {
        let board = fs::read(self.home.join("projects").join(PROJECTS[project].0).join("board.json")).unwrap();
        serde_json::from_slice::<Value>(&board).unwrap()["loop"]["wait_until"].as_f64().map(|moment| moment as i64)
    }
}

fn sequence(seed: u64) {
    let mut random = Random(seed * 0x9E37_79B9 + 1);
    let mut lbo = Lbo { home: std::env::temp_dir().join(format!("lbo-quota-{}-{seed}", std::process::id())), now: START, log: vec![format!("seed {seed}")] };
    fs::create_dir_all(lbo.home.join("accounts")).unwrap();
    fs::write(lbo.home.join("config.json"), json!({"runtimes": {"claude": {}, "codex": {}}, "reserve_pct": 10}).to_string()).unwrap();
    let estimates: Vec<f64> = (0..40).map(|_| 1.0 + random.tenths(140)).collect();
    for (name, runtime) in PROJECTS {
        let row = |(n, est): (usize, &f64)| json!({"id": format!("T{n}"), "status": "READY", "role": "worker", "writes": [format!("f{n:02}")], "est_pct": est});
        let tasks: Vec<Value> = estimates.iter().enumerate().map(row).collect();
        let board = json!({"loop": {"status": "RUN", "runtime": RUNTIMES[runtime]}, "feature": {"id": "R01", "gate": "WORK"}, "tasks": tasks, "steps": []});
        fs::create_dir_all(lbo.home.join("projects").join(name)).unwrap();
        fs::write(lbo.home.join("projects").join(name).join("board.json"), board.to_string()).unwrap();
    }
    let mut accounts = [0, 1].map(|_| Account { end: 0, used: 0.0, state: State::Sure, work: Vec::new() });
    let mut next_task = [0; 3];
    for _ in 0..50 {
        // Time passes, and running work uses a part of what it was expected to use.
        let then = lbo.now;
        lbo.now += match random.below(12) {
            0 => random.below(20000),
            1..7 => random.below(400),
            _ => random.below(3000),
        };
        for account in &mut accounts {
            let mut uses: Vec<(i64, usize, f64)> = Vec::new();
            for (n, work) in account.work.iter().enumerate().filter(|(_, work)| work.is_live(then)) {
                let last = lbo.now.min(work.started + WINDOW - 1);
                uses.push((then + random.below(last - then + 1), n, (work.counts - work.used) * random.tenths(10)));
            }
            uses.sort_by_key(|(moment, ..)| *moment);
            for (n, percent) in uses.iter().map(|(_, n, percent)| (*n, *percent)) {
                account.work[n].used += percent;
            }
            // `consume` forgets ended work when the window ends, which moves the others: so the sum comes second.
            for (moment, _, percent) in uses {
                account.consume(percent, moment);
            }
            account.pass(lbo.now);
        }
        let project = random.below(3) as usize;
        let runtime = PROJECTS[project].1;
        let (now, name) = (lbo.now, RUNTIMES[runtime]);
        let account = &mut accounts[runtime];
        match random.below(10) {
            0..4 => {
                let (n, id) = (next_task[project], format!("T{}", next_task[project]));
                let (est, counted) = (estimates[n % estimates.len()], lbo.used(runtime));
                if n >= estimates.len() {
                    continue;
                }
                let started = lbo.run(project, "start", &[], &[&id]);
                if started.status.success() {
                    assert!(counted + est <= 90.0 + ROUNDING, "{}\nstarted with {counted}% used", lbo.log.join("\n"));
                    next_task[project] += 1;
                    account.consume(0.0, now);
                    account.work.push(Work { project, id, counts: est, used: 0.0, runs: true, started: now });
                } else {
                    let why = String::from_utf8_lossy(&started.stderr);
                    let is_right = started.status.code() == Some(75) && counted + est > 90.0 - ROUNDING;
                    assert!(is_right, "{}\nrefused with {counted}% used: {why}", lbo.log.join("\n"));
                    lbo.must(project, "loop", &[], &["wait"]);
                    let waits = lbo.wait_until(project).unwrap_or(i64::MAX);
                    let is_right = match account.state {
                        _ if account.end == 0 => true, // only running work fills the window, which nothing has opened yet
                        State::Told => waits == account.end,
                        State::Sure => waits >= account.end,
                        State::Lost => true,
                    };
                    assert!(is_right, "{}\nwaits until {}, the reset is at {}", lbo.log.join("\n"), waits - START, account.end - START);
                    lbo.must(project, "loop", &[], &["run"]);
                }
            }
            4..7 => {
                if !account.work.iter().any(|work| work.runs && work.project == project) {
                    continue;
                }
                // An agent that reports back has used the account since the last reset, unless it ended long ago.
                if account.work.iter().find(|work| work.runs && work.project == project).is_some_and(|work| work.is_live(now)) {
                    account.consume(0.0, now);
                }
                let Some(work) = account.work.iter_mut().find(|work| work.runs && work.project == project) else { continue };
                let was_live = work.is_live(now);
                // Nobody told lbo whether an agent that ended long ago opened the window or the last one was still open.
                if !was_live && account.state == State::Sure {
                    account.state = State::Lost;
                }
                work.runs = false;
                let (id, cost) = (work.id.clone(), format!("{:.3}", work.used));
                match random.below(3) {
                    0 => lbo.must(project, "finish", &[], &[&id, "DONE"]), // counts as estimated
                    _ => {
                        // of a row that was left behind lbo does not know whether its estimate is in the ledger still
                        work.counts = if was_live { work.used } else { work.counts + work.used };
                        lbo.must(project, "finish", &[], &[&id, "DONE", &cost])
                    }
                };
            }
            7..9 => {
                // The person used the account too, and reads the figure.
                account.consume(random.tenths(150), now);
                let (used, reset) = (account.used.to_string(), account.end.to_string());
                let mut options = vec!["--runtime", name, "--used", &used];
                match random.below(3) {
                    0 => options.extend(["--source", "user"]),
                    1 => options.extend(["--source", "user", "--resets", &reset]),
                    _ => options.extend(["--keep", "yes", "--resets", &reset]),
                }
                lbo.must(project, "reading", &options, &[]);
                account.work.retain(|work| work.runs);
                if options.contains(&"--resets") {
                    account.state = State::Told;
                }
            }
            _ => {
                // A real limit, sometimes with the time of its reset.
                account.consume(0.0, now);
                account.used = account.used.max(100.0);
                let reset = account.end.to_string();
                if random.below(2) == 0 {
                    lbo.must(project, "loop", &[], &["wait", &reset, "--rate-limit"]);
                    account.state = State::Told;
                } else {
                    lbo.must(project, "loop", &[], &["wait", "--rate-limit"]);
                }
                account.used = 100.0;
                account.work.retain(|work| work.runs);
                lbo.must(project, "loop", &[], &["run"]);
            }
        }
        if account.state != State::Lost {
            let (counted, used) = (lbo.used(runtime), account.used);
            let most = used + account.work.iter().map(|work| work.counts).sum::<f64>();
            assert!(
                counted >= used - ROUNDING && counted <= most + ROUNDING,
                "{}\n{}: lbo counts {counted}%, really used {used:.2}%, at most {most:.2}% ({:?})",
                lbo.log.join("\n"),
                name,
                account.state
            );
        }
    }
    fs::remove_dir_all(&lbo.home).unwrap();
}

#[test]
fn counts_what_was_used() {
    let seeds: u64 = std::env::var("SEEDS").ok().and_then(|text| text.parse().ok()).unwrap_or(16);
    std::thread::scope(|scope| {
        for lane in 0..8 {
            scope.spawn(move || (0..seeds).filter(|seed| seed % 8 == lane).for_each(sequence));
        }
    });
}
