//! The state files as they are read. Agents edit them by hand and older versions wrote other fields, so unknown
//! fields are ignored, and a field that is only shown is kept as whatever JSON it holds.

use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::Failure;
use crate::time::Seconds;

#[derive(Deserialize)]
pub struct Board {
    #[serde(rename = "loop")]
    pub run: Option<Loop>,
    pub feature: Option<Feature>,
    pub tasks: Vec<Task>,
    pub steps: Option<Vec<Step>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Loop {
    pub status: Value,
    pub mode: Value,
    pub runtime: Value,
    pub account: Value,
    pub note: Value,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Feature {
    pub id: Value,
    pub gate: Value,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Task {
    pub id: Value,
    pub title: Value,
    pub status: Value,
    pub est_pct: Value,
    pub started_at: Option<f64>,
    /// The worktree it uses when that is not its own: "_int" is the one the whole requirement shares.
    pub wt: Option<String>,
}

/// A role step (a verifier, an analyst ...) that is running now.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Step {
    pub id: Value,
    pub role: Value,
    pub est_pct: Value,
    pub started_at: Option<f64>,
}

#[derive(Deserialize)]
pub struct Backlog {
    pub items: Vec<Item>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Item {
    pub id: Value,
    pub title: Value,
    pub status: Value,
    pub method: Value,
    pub result: Value,
    pub parked: Value,
    pub checkpoint: Value,
}

/// One line of decisions.jsonl.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Decision {
    pub id: Value,
    pub by: Value,
    pub decision: String,
    pub limit: Value,
}

impl Decision {
    pub fn waits_for_person(&self) -> bool {
        self.decision.starts_with("ASK") || self.decision.starts_with("PARK")
    }
}

impl Task {
    pub fn is_running(&self) -> bool {
        self.status == "IN_PROGRESS"
    }

    pub fn started(&self) -> Option<Seconds> {
        self.started_at.map(Seconds)
    }

    pub fn worktree(&self) -> String {
        self.wt.clone().unwrap_or_else(|| text(&self.id))
    }
}

impl Step {
    pub fn started(&self) -> Option<Seconds> {
        self.started_at.map(Seconds)
    }
}

/// A value as jq prints it inside text: a string without quotes, a missing value as "null".
pub fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Result<T, Failure> {
    let content = fs::read(path).map_err(|e| Failure::new(5, format!("cannot read {}: {e}", path.display())))?;
    serde_json::from_slice(&content).map_err(|e| damaged(path, &e))
}

/// Every record of a file that holds one JSON value after another.
pub fn read_lines<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, Failure> {
    let content = fs::read(path).map_err(|e| Failure::new(5, format!("cannot read {}: {e}", path.display())))?;
    let records: Result<Vec<T>, _> = serde_json::Deserializer::from_slice(&content).into_iter().collect();
    records.map_err(|e| damaged(path, &e))
}

/// The backlog, or None when the project has none yet.
pub fn read_backlog(state: &Path) -> Result<Option<Backlog>, Failure> {
    let path = state.join("backlog.json");
    if path.is_file() { read(&path).map(Some) } else { Ok(None) }
}

pub fn damaged(path: &Path, error: &serde_json::Error) -> Failure {
    Failure::new(5, format!("{} is damaged or not in the expected form: {error}", path.display()))
}
