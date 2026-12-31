//! The quota of one runtime, shared by every project on this machine: the ledger of estimates and the last reading.
//! A runtime is a name from `runtimes` in config.json. How each one is started or measured is not known here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

use crate::Failure;
use crate::folders::{Folders, is_plain_name};
use crate::model::{self, Board, amount, number, or_default};
use crate::quota;
use crate::time::Seconds;

pub const WINDOW: f64 = 18000.0; // 5 hours
/// A reset time that was read or typed can be off by this much.
const ROUNDED: f64 = 300.0;
/// When nobody knows the reset, a waiting loop looks again after this time.
pub const RETRY: f64 = 900.0;
/// The source of a reading that `loop wait --rate-limit` saved.
pub const RATE_LIMIT: &str = "rate-limit";

#[derive(Deserialize)]
pub struct Config {
    #[serde(default, deserialize_with = "or_default")]
    runtimes: BTreeMap<String, Option<Plan>>,
    pub task_cap_pct: Option<f64>,
    pub reserve_pct: Option<f64>,
}

#[derive(Deserialize, Default, Clone)]
pub struct Plan {
    pub plan_scale: Option<f64>,
    pub t3_calls_per_window: Option<u64>,
    /// How many agents may run at once; not given means no limit.
    pub max_parallel: Option<u64>,
    /// Share of the window that is left for the person, on top of the common reserve; not given means none.
    pub keep_pct: Option<f64>,
}

/// A runtime that config.json knows.
pub struct Runtime {
    name: String,
    pub plan: Plan,
}

impl Runtime {
    /// The runtime with this name, or the one the board uses. Boards made before there was a choice name none.
    pub fn find(folders: &Folders, config: &Config, wanted: Option<&str>, board: &Board) -> Result<Runtime, Failure> {
        Runtime::named(folders, config, wanted.or(board.run.runtime.as_deref()).unwrap_or("claude"))
    }

    pub fn named(folders: &Folders, config: &Config, name: &str) -> Result<Runtime, Failure> {
        match config.runtimes.get(name) {
            Some(plan) if is_plain_name(name) => {
                Ok(Runtime { name: name.to_string(), plan: plan.clone().unwrap_or_default() })
            }
            _ => {
                let known: Vec<&str> = config.runtimes.keys().map(String::as_str).collect();
                let file = folders.config();
                Err(Failure::new(1, format!("unknown runtime '{name}': {} has {}", file.display(), known.join(", "))))
            }
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Whether a reset can be that of the window that is open at this moment.
pub fn is_within_window(reset: Seconds, now: Seconds) -> bool {
    reset > now && reset.0 <= now.0 + WINDOW + ROUNDED
}

/// One usage window, and what lbo expects to have used of it. The model, for this file and quota.rs:
/// - The window ends at the reset that was measured or given; if none is known, 5 hours after the first figure or `start`
///   in it. So it never ends before the real one, unless a reset went by unnoticed.
/// - `ledger_pct` holds the estimate of all work that runs, on every board of the runtime, and what ended work cost. Work
///   that still runs when a window ends counts in full in the next one.
/// - A measured figure counts from its moment to the end of its window. Used = figure + what the ledger gained since + the
///   estimates that ran at that moment. These can be partly in the figure: too high rather than too low.
#[derive(Serialize, Deserialize, Default)]
pub struct Ledger {
    window_start: Option<Number>,
    ledger_pct: Option<Number>,
    #[serde(default, deserialize_with = "or_default")]
    t3_calls: u64,
    /// The moment loops wait for: the end of this window, or of a longer limit.
    resume_at: Option<Number>,
    /// The last reset that is known to have passed. A figure from before it says nothing about the window now.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_reset: Option<Number>,
    #[serde(flatten)]
    other: Map<String, Value>,
    /// Whether the window ended since the ledger was last saved.
    #[serde(skip)]
    pub has_just_ended: bool,
}

impl Ledger {
    /// The ledger as it counts now: a window that is over is closed.
    pub fn read(folders: &Folders, runtime: &Runtime, now: Seconds) -> Result<Ledger, Failure> {
        let mut ledger: Ledger = model::read_if_there(&folders.ledger(runtime))?.unwrap_or_default();
        let running = |reset: Seconds| quota::carried_pct(folders, runtime, reset, now);
        ledger.close_if_over(&running, now);
        // A reading of 0.9.0 is not in the ledger yet. `usage` replaces a damaged one, so it must not stop here; `start`
        // reports it.
        if let Ok(Some(reading)) = Reading::read(folders, runtime) && reading.ledger_pct.is_none() {
            ledger.learn(&reading, &running, now);
        }
        Ok(ledger)
    }

    /// Takes from a figure what it says about the window: that there is one, and when it resets.
    pub fn learn(&mut self, reading: &Reading, running: &dyn Fn(Seconds) -> f64, now: Seconds) {
        let Some(at) = reading.measured_at().filter(|at| *at <= now && !self.was_reset_since(*at)) else { return };
        let start = amount(&self.window_start);
        match reading.reset() {
            Some(reset) => {
                let is_from_earlier = start.is_some_and(|start| reset.0 <= start);
                let is_longer_waited_for = !self.waits_for_window(now) && self.resume_at().is_some_and(|moment| moment > now);
                if reading.is_longer_limit() || is_from_earlier || (reset <= now && is_longer_waited_for) {
                    return;
                }
                let real_start = reset.0 - WINDOW;
                if start.is_some_and(|start| start + ROUNDED < real_start) {
                    self.close(Seconds(real_start), running, now); // a reset went by unnoticed
                }
                self.ends_at(reset, now);
            }
            None if start.is_none() => self.ends_at(Seconds(at.0 + WINDOW), now),
            None => {}
        }
        self.close_if_over(running, now);
    }

    pub fn used(&self) -> f64 {
        amount(&self.ledger_pct).unwrap_or(0.0)
    }

    pub fn t3_calls(&self) -> u64 {
        self.t3_calls
    }

    pub fn resume_at(&self) -> Option<Seconds> {
        amount(&self.resume_at).map(Seconds)
    }

    pub fn window_end(&self) -> Option<Seconds> {
        amount(&self.window_start).map(|start| Seconds(start + WINDOW))
    }

    /// A real limit was hit, so this window is full. Without a known window nothing would empty it again; then only the
    /// saved reading of 100% counts.
    pub fn fill(&mut self) {
        if self.window_start.is_some() {
            self.ledger_pct = Some(number(self.used().max(100.0)));
        }
    }

    /// Whether it holds only work that went on after a reset: nothing has opened the new window yet.
    pub fn is_carried_over(&self) -> bool {
        self.window_start.is_none() && self.used() > 0.0
    }

    pub fn last_reset(&self) -> Option<Seconds> {
        amount(&self.last_reset).map(Seconds)
    }

    /// Whether a reset known here has passed since this moment.
    pub fn was_reset_since(&self, moment: Seconds) -> bool {
        amount(&self.last_reset).is_some_and(|reset| moment.0 < reset)
    }

    /// Loops wait until this moment. Within 5 hours it is the reset of this window, else that of a longer limit.
    pub fn wait_for(&mut self, moment: Seconds, now: Seconds) {
        if is_within_window(moment, now) {
            self.ends_at(moment, now);
        }
        self.resume_at = Some(number(moment.0.floor()));
    }

    /// Looks again later, without a known reset.
    pub fn retry_at(&mut self, moment: Seconds) {
        self.resume_at = Some(number(moment.0));
    }

    /// Sets when this window ends. Loops that wait for its end wait for the new time; a longer limit stays.
    fn ends_at(&mut self, reset: Seconds, now: Seconds) {
        if self.waits_for_window(now) {
            self.resume_at = Some(number(reset.0.floor()));
        }
        self.window_start = Some(number(reset.0 - WINDOW));
    }

    /// Whether `resume_at` is the end of this window, or only the next try.
    fn waits_for_window(&self, now: Seconds) -> bool {
        self.resume_at().is_some_and(|moment| match self.window_end() {
            Some(end) => moment.whole() == end.whole(),
            None => moment.0 <= now.0 + RETRY,
        })
    }

    /// Closes the window 5 hours after it began, or at the recorded reset. What was recorded after that reset stays.
    fn close_if_over(&mut self, running: &dyn Fn(Seconds) -> f64, now: Seconds) {
        let start = amount(&self.window_start);
        let passed = self.resume_at().filter(|moment| *moment <= now);
        let ended = passed.filter(|reset| start.is_none_or(|start| start < reset.0)).or(self.window_end().filter(|end| *end <= now));
        if let Some(end) = ended {
            self.close(end, running, now);
        }
        if let Some(reset) = passed {
            self.note_reset(reset);
            self.resume_at = None;
        }
    }

    fn close(&mut self, reset: Seconds, running: &dyn Fn(Seconds) -> f64, now: Seconds) {
        if self.waits_for_window(now) {
            self.resume_at = None;
        }
        self.note_reset(reset);
        self.window_start = None;
        self.ledger_pct = Some(number(running(reset)));
        self.t3_calls = 0;
        self.has_just_ended = true;
    }

    fn note_reset(&mut self, reset: Seconds) {
        if !amount(&self.last_reset).is_some_and(|known| known >= reset.0) {
            self.last_reset = Some(number(reset.0));
        }
    }

    pub fn add(&mut self, percent: f64, t3_calls: u64, now: Seconds) {
        if self.window_start.is_none() {
            self.window_start = Some(number(now.0.floor()));
        }
        self.ledger_pct = Some(number((self.used() + percent).max(0.0)));
        self.t3_calls += t3_calls;
    }
}

/// The last measured usage. A provider may not report a figure; missing means unknown, never 0.
#[derive(Serialize, Deserialize, Default)]
pub struct Reading {
    pub used_pct: Option<Number>,
    pub resets_at: Option<Number>,
    pub ctx_pct: Option<Number>,
    pub at: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// What the ledger showed at that moment, and how much of it was the estimates of running work, in all projects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ledger_pct: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_pct: Option<Number>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Reading {
    pub fn read(folders: &Folders, runtime: &Runtime) -> Result<Option<Reading>, Failure> {
        model::read_if_there(&folders.reading(runtime))
    }

    /// When its figure was measured; None without a figure.
    pub fn measured_at(&self) -> Option<Seconds> {
        amount(&self.used_pct).and(amount(&self.at)).map(Seconds)
    }

    pub fn reset(&self) -> Option<Seconds> {
        amount(&self.resets_at).map(Seconds)
    }

    /// Whether its reset is further away than a window lasts: that of a week, for example.
    pub fn is_longer_limit(&self) -> bool {
        self.reset().zip(self.measured_at()).is_some_and(|(reset, at)| !is_within_window(reset, at))
    }

    /// Whether it is a real limit whose reset nobody knew: lbo tries again after a while, and a limit met then, within the
    /// 5 hours a window lasts, can be the same one.
    pub fn is_limit_tried_again(&self, now: Seconds) -> bool {
        self.source.as_deref() == Some(RATE_LIMIT) && self.resets_at.is_none() && self.measured_at().is_some_and(|at| now.since(at) < Seconds(WINDOW))
    }
}
