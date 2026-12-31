//! The quota of one runtime, shared by every project on this machine: the ledger of estimates and the last reading.
//! A runtime is a name from `runtimes` in config.json. How each one is started or measured is not known here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

use crate::Failure;
use crate::folders::{Folders, is_plain_name};
use crate::model::{self, Board, amount, number, or_default};
use crate::time::Seconds;

const WINDOW: f64 = 18000.0; // 5 hours

#[derive(Deserialize)]
pub struct Config {
    #[serde(default, deserialize_with = "or_default")]
    runtimes: BTreeMap<String, Option<Plan>>,
    pub task_cap_pct: Option<f64>,
}

#[derive(Deserialize, Default, Clone)]
pub struct Plan {
    pub plan_scale: Option<f64>,
    pub t3_calls_per_window: Option<u64>,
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

#[derive(Serialize, Deserialize, Default)]
pub struct Ledger {
    window_start: Option<Number>,
    ledger_pct: Option<Number>,
    #[serde(default, deserialize_with = "or_default")]
    pub t3_calls: u64,
    resume_at: Option<Number>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl Ledger {
    pub fn read(folders: &Folders, runtime: &Runtime) -> Result<Ledger, Failure> {
        Ok(model::read_if_there(&folders.ledger(runtime))?.unwrap_or_default())
    }

    pub fn used(&self) -> f64 {
        amount(&self.ledger_pct).unwrap_or(0.0)
    }

    pub fn resume_at(&self) -> Option<Seconds> {
        amount(&self.resume_at).map(Seconds)
    }

    pub fn wait_for(&mut self, moment: Seconds) {
        self.resume_at = Some(number(moment.0.floor()));
    }

    /// When the window that is recorded here ends.
    pub fn window_end(&self) -> Option<Seconds> {
        amount(&self.window_start).map(|start| Seconds(start + WINDOW))
    }

    pub fn set_used(&mut self, percent: f64) {
        self.ledger_pct = Some(number(percent));
    }

    pub fn clear(&mut self) {
        self.window_start = None;
        self.ledger_pct = Some(number(0.0));
        self.t3_calls = 0;
        self.resume_at = None;
    }

    /// Starts again from zero when the window has passed: 5 hours after it began, or at the recorded reset. What was
    /// recorded after that reset belongs to the new window and stays.
    fn start_window(&mut self, now: Seconds) {
        let start = amount(&self.window_start);
        let reset = self.resume_at().filter(|moment| *moment <= now);
        let began_before_reset = reset.is_some_and(|reset| start.is_none_or(|start| start < reset.0));
        if self.window_end().is_none_or(|end| end <= now) || began_before_reset {
            let waiting = self.resume_at.take();
            self.clear();
            self.window_start = Some(number(now.0.floor()));
            self.resume_at = waiting;
        }
        if reset.is_some() {
            self.resume_at = None;
        }
    }

    pub fn add(&mut self, percent: f64, t3_calls: u64, now: Seconds) {
        self.start_window(now);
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
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Reading {
    pub fn read(folders: &Folders, runtime: &Runtime) -> Result<Option<Reading>, Failure> {
        model::read_if_there(&folders.reading(runtime))
    }
}
