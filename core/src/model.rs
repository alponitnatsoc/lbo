//! One type per state file. A field lbo knows must have the right type, or the file is refused by name; a field it does
//! not know is kept in `other` and written back. A missing field and `null` mean the same.

use std::fmt::Display;
use std::fs;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Number, Value};

use crate::Failure;
use crate::calibration::{Calibration, Telemetry};
use crate::folders::Folders;
use crate::locate;
use crate::time::Seconds;

type Other = Map<String, Value>;

// ---- board.json ----------------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
pub struct Board {
    #[serde(rename = "loop", default, deserialize_with = "or_default")]
    pub run: Loop,
    #[serde(default, deserialize_with = "or_default")]
    pub feature: Feature,
    pub tasks: Vec<Task>,
    #[serde(default, deserialize_with = "or_default")]
    pub steps: Vec<Step>,
    #[serde(default, deserialize_with = "or_default")]
    pub calib: Calibration,
    #[serde(default, deserialize_with = "or_default")]
    pub telemetry: Telemetry,
    #[serde(flatten)]
    pub other: Other,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LoopStatus {
    Run,
    Wait,
    Halt,
    Done,
    #[serde(untagged)]
    Other(String),
}

#[derive(Serialize, Deserialize, Default)]
pub struct Loop {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<LoopStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    /// "decide" in an unattended run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The reset of the usage window this board waits for (seconds since 1970).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_until: Option<Number>,
    #[serde(flatten)]
    pub other: Other,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Gate {
    Work,
    Tests,
    Verify,
    Review,
    Docs,
    Land,
    Closed,
    #[serde(untagged)]
    Other(String),
}

/// The active requirement. An empty id means there is none.
#[derive(Serialize, Deserialize, Default)]
pub struct Feature {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub writes: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub checks: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub baseline_fail: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub land: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate: Option<Gate>,
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    #[serde(flatten)]
    pub other: Other,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TaskStatus {
    #[default]
    Ready,
    InProgress,
    Paused,
    Blocked,
    Failed,
    Done,
    #[serde(untagged)]
    Other(String),
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Task {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub status: TaskStatus,
    #[serde(default, deserialize_with = "or_default")]
    pub deps: Vec<String>,
    /// The worktree it uses when that is not its own: "_int" is the one the whole requirement shares.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wt: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub writes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_when: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub est_pct: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempts: Option<u64>,
    /// The round of a task made from a failing check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arch_review: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Number>,
    /// "pid|start time" of the session that started it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(flatten)]
    pub other: Other,
}

/// A role step (a verifier, an analyst ...) that is running now.
#[derive(Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub est_pct: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(flatten)]
    pub other: Other,
}

impl Board {
    pub fn read(folders: &Folders) -> Result<Board, Failure> {
        read(&folders.board())
    }

    /// The id of the active requirement.
    pub fn active(&self) -> Option<&str> {
        self.feature.id.as_deref().filter(|id| !id.is_empty())
    }

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|task| task.id == id)
    }

    pub fn task_mut(&mut self, id: &str) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|task| task.id == id)
    }

    /// Tasks that are not DONE, and running steps.
    pub fn open_work(&self) -> Vec<String> {
        let tasks = self.tasks.iter().filter(|task| task.status != TaskStatus::Done).map(|task| task.id.clone());
        tasks.chain(self.steps.iter().map(|step| format!("{}/{}", step.id, step.role))).collect()
    }
}

impl Task {
    pub fn is_running(&self) -> bool {
        self.status == TaskStatus::InProgress
    }

    pub fn started(&self) -> Option<Seconds> {
        amount(&self.started_at).map(Seconds)
    }

    pub fn worktree(&self) -> &str {
        self.wt.as_deref().unwrap_or(&self.id)
    }

    pub fn role(&self) -> &str {
        self.role.as_deref().unwrap_or("worker")
    }
}

impl Step {
    pub fn started(&self) -> Option<Seconds> {
        amount(&self.started_at).map(Seconds)
    }
}

// ---- backlog.json --------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default)]
pub struct Backlog {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub land: Option<String>,
    pub items: Vec<Item>,
    #[serde(flatten)]
    pub other: Other,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ItemStatus {
    Pending,
    NeedsUpdate,
    Active,
    Done,
    Parked,
    RolledBack,
    Replaced,
    Removed,
    #[serde(untagged)]
    Other(String),
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Item {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<ItemStatus>,
    #[serde(default, deserialize_with = "or_default")]
    pub deps: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub writes: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub checks: Vec<String>,
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub reverify: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Only in a draft: the pending item this one goes in front of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Why it needs an update, or what replaced or removed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parked: Option<Parked>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rolled_back_at: Option<Number>,
    #[serde(flatten)]
    pub other: Other,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Parked {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(flatten)]
    pub other: Other,
}

impl Backlog {
    /// The backlog, or None when the project has none yet.
    pub fn read(folders: &Folders) -> Result<Option<Backlog>, Failure> {
        read_if_there(&folders.backlog())
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn item_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    /// The deps of an item that are not DONE, each with its status.
    pub fn missing_deps(&self, item: &Item) -> Vec<String> {
        let status = |id: &String| self.item(id).map_or("not in the backlog".to_string(), |dep| shown(&dep.status.as_ref().map(name)));
        item.deps.iter().filter(|id| !self.item(id).is_some_and(Item::is_done)).map(|id| format!("{id} ({})", status(id))).collect()
    }

    /// Whether `next` could start this item.
    pub fn can_start(&self, item: &Item) -> bool {
        item.status == Some(ItemStatus::Pending) && self.missing_deps(item).is_empty()
    }
}

impl Item {
    pub fn is_done(&self) -> bool {
        self.status == Some(ItemStatus::Done)
    }
}

// ---- map.json ------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default)]
pub struct ProjectMap {
    #[serde(default, deserialize_with = "or_default")]
    pub goal: String,
    #[serde(default, deserialize_with = "or_default")]
    pub objectives: Vec<Value>,
    #[serde(default, deserialize_with = "or_default")]
    pub flows: Vec<Value>,
    #[serde(default, deserialize_with = "or_default")]
    pub features: Vec<MapFeature>,
    #[serde(default, deserialize_with = "or_default")]
    pub nfr: Vec<Rule>,
    #[serde(default, deserialize_with = "or_default")]
    pub links: Vec<Value>,
    #[serde(flatten)]
    pub other: Other,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct MapFeature {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub reqs: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub modules: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub objectives: Vec<String>,
    #[serde(flatten)]
    pub other: Other,
}

/// A rule every requirement must respect.
#[derive(Serialize, Deserialize, Clone)]
pub struct Rule {
    pub id: String,
    #[serde(flatten)]
    pub other: Other,
}

// ---- decisions.jsonl -----------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default)]
pub struct Decision {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The requirement it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub req: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    pub decision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The commit the requirement was at, so later changes are told apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tip: Option<String>,
    #[serde(flatten)]
    pub other: Other,
}

impl Decision {
    pub fn waits_for_person(&self) -> bool {
        self.decision.starts_with("ASK") || self.decision.starts_with("PARK")
    }
}

// ---- reading and showing -------------------------------------------------------------------------

/// `null` in a field that has a default.
pub fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(field: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(field)?.unwrap_or_default())
}

/// A field as jq prints it inside text: "null" when it is missing.
pub fn shown(field: &Option<impl Display>) -> String {
    field.as_ref().map_or("null".to_string(), ToString::to_string)
}

/// The name of a status or gate, as it is in the file.
pub fn name(value: &impl Serialize) -> String {
    serde_json::to_value(value).map_or(String::new(), |value| text(&value))
}

/// A value as jq prints it inside text: a string without quotes.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub fn amount(field: &Option<Number>) -> Option<f64> {
    field.as_ref().and_then(Number::as_f64)
}

/// A whole number is written without ".0".
pub fn number(value: f64) -> Number {
    if value.fract() == 0.0 && value.abs() < 9e15 {
        Number::from(value as i64)
    } else {
        Number::from_f64(value).unwrap_or_else(|| Number::from(0))
    }
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Result<T, Failure> {
    let content = fs::read(path).map_err(|e| Failure::new(5, format!("cannot read {}: {e}", path.display())))?;
    parse(&content, &path.display().to_string())
}

pub fn read_if_there<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, Failure> {
    if path.is_file() { read(path).map(Some) } else { Ok(None) }
}

/// `source` is what the message calls it: a file, or what the caller passed.
pub fn parse<T: DeserializeOwned>(content: &[u8], source: &str) -> Result<T, Failure> {
    serde_json::from_slice(content).map_err(|e| damaged(content, source, &e))
}

/// Every record of a file that holds one JSON value after another.
pub fn read_lines<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, Failure> {
    let content = fs::read(path).map_err(|e| Failure::new(5, format!("cannot read {}: {e}", path.display())))?;
    let records: Result<Vec<T>, _> = serde_json::Deserializer::from_slice(&content).into_iter().collect();
    records.map_err(|e| damaged(&content, &path.display().to_string(), &e))
}

fn damaged(content: &[u8], source: &str, error: &serde_json::Error) -> Failure {
    let field = locate::field_at(content, error.line(), error.column());
    let field = if field.is_empty() { String::new() } else { format!("at {field}: ") };
    Failure::new(5, format!("{source} is damaged or not in the expected form: {field}{error}"))
}
