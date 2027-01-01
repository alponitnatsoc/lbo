//! One type per state file. A field lbo knows must have the right type, or the file is refused by name; a field it does
//! not know is kept in `other` and written back. A missing field and `null` mean the same.

use std::collections::{BTreeMap, BTreeSet};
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
    /// Checks that wait for the full run of a batch: they stop no landing, and are no pass either.
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub deferred: Vec<String>,
    /// When `next` started it: a person's yes from an earlier build of the same requirement does not count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Number>,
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
    /// Somebody stopped the loop. Work that goes on may finish, but only `loop run` or a person's `next` ends this.
    pub fn is_halted(&self) -> bool {
        self.run.status == Some(LoopStatus::Halt)
    }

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
    /// It has landed, but not every acceptance line is proven. Only DONE lets other items start.
    Partial,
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
    /// What a PARTIAL item still lacks. It stays when another item completes it, for a rollback of that one.
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<Missing>,
    /// The PARTIAL item that this one makes DONE when it closes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_by: Option<String>,
    /// Set when an agent confirmed the requirement in the person's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delegated: Option<Delegated>,
    #[serde(flatten)]
    pub other: Other,
}

/// An acceptance line without proof. `id` is what `decide --by person <id>` confirms it with.
#[derive(Serialize, Deserialize, Clone)]
pub struct Missing {
    pub id: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deferred: Option<DeferredProof>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct DeferredProof {
    pub check: String,
    pub landing: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Delegated {
    pub by: String,
    pub why: String,
    #[serde(flatten)]
    pub other: Other,
}

/// One line of an item's `accept` list. Up to 0.9.0 it was only a text, and named no proof.
#[derive(Serialize)]
pub struct AcceptLine {
    pub text: String,
    /// One of the item's checks, or "person".
    pub proof: Option<String>,
    /// Where a user starts it, or "none".
    pub control: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Parked {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(flatten)]
    pub other: Other,
}

/// An iterative search accepts unresolved names but refuses a dependency loop.
pub fn check_dependencies<'a>(rows: impl IntoIterator<Item = (&'a str, &'a [String])>) -> Result<(), Failure> {
    let graph: BTreeMap<_, _> = rows.into_iter().collect();
    let mut finished = BTreeSet::new();
    let mut active = BTreeSet::new();
    let mut stack = Vec::new();
    for &id in graph.keys() {
        stack.push((id, false));
        while let Some((id, returning)) = stack.pop() {
            if returning {
                active.remove(id);
                finished.insert(id);
                continue;
            }
            if finished.contains(id) { continue; }
            let Some(deps) = graph.get(id) else { continue };
            if !active.insert(id) {
                return Err(Failure::new(1, format!("dependency cycle through {id}; nothing was saved")));
            }
            stack.push((id, true));
            stack.extend(deps.iter().map(|dep| (dep.as_str(), false)));
        }
    }
    Ok(())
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

    /// Retain the predecessor's gaps for rollback. Its own deferred proof still has to pass.
    pub fn complete_predecessor(&mut self, id: &str) -> Option<String> {
        let target = self.item(id)?.completes.clone()?;
        let target = self.item_mut(&target)?;
        if target.status != Some(ItemStatus::Partial) || target.missing.iter().any(|line| line.deferred.is_some()) {
            return None;
        }
        target.status = Some(ItemStatus::Done);
        target.completed_by = Some(id.to_string());
        Some(target.id.clone())
    }

    /// The deps of an item that are not DONE, each with its status.
    pub fn missing_deps(&self, item: &Item) -> Vec<String> {
        let status = |id: &String| self.item(id).map_or("not in the backlog".to_string(), |dep| shown(&dep.status.as_ref().map(name)));
        item.deps.iter().filter(|id| !self.item(id).is_some_and(Item::is_done)).map(|id| format!("{id} ({})", status(id))).collect()
    }

    /// Whether nothing in the backlog holds this item back.
    pub fn can_start(&self, item: &Item) -> bool {
        item.status == Some(ItemStatus::Pending) && self.missing_deps(item).is_empty()
    }
}

impl Item {
    pub fn is_done(&self) -> bool {
        self.status == Some(ItemStatus::Done)
    }

    /// DONE or PARTIAL: its work is in the project.
    pub fn has_landed(&self) -> bool {
        matches!(self.status, Some(ItemStatus::Done | ItemStatus::Partial))
    }

    /// Whether anything could show that it is finished: a check or an acceptance line.
    pub fn has_proof(&self) -> bool {
        !self.checks.is_empty() || !self.accept_lines().is_empty()
    }

    pub fn accept_lines(&self) -> Vec<AcceptLine> {
        let line = |value: &Value| {
            let field = |name: &str| value.get(name).filter(|field| !field.is_null()).map(text).filter(|text| !text.trim().is_empty());
            let is_object = value.is_object();
            AcceptLine { text: if is_object { field("text").unwrap_or_default() } else { text(value) }, proof: field("proof"), control: field("control") }
        };
        match self.other.get("accept") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(lines)) => lines.iter().map(line).collect(),
            Some(one) => vec![line(one)],
        }
    }

    /// A field that says what could be damaged: None when nobody has said it yet, "" for "none".
    pub fn risk(&self, field: &str) -> Option<String> {
        let said = self.other.get(field).filter(|value| !value.is_null()).map(text)?;
        let said = said.trim();
        if said.is_empty() { None } else { Some(if said.eq_ignore_ascii_case("none") { String::new() } else { said.to_string() }) }
    }

    /// The checks that show, on fake data, that nothing is lost.
    pub fn data_checks(&self) -> Vec<String> {
        self.other.get("data_checks").and_then(Value::as_array).map_or(Vec::new(), |checks| checks.iter().map(text).collect())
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

    pub fn is_by_person(&self) -> bool {
        self.by.as_deref() == Some("person")
    }

    /// It begins with APPROVE or APPROVED, also as "a. APPROVE", and crossed no limit: the rule that `approved` in lbo.sh has.
    pub fn is_yes(&self) -> bool {
        let text = self.decision.to_ascii_lowercase();
        let mut letters = text.chars();
        let is_option = letters.next().is_some_and(|c| c.is_ascii_lowercase()) && letters.next().is_some_and(|c| ".):".contains(c));
        let text = if is_option { text.get(2..).unwrap_or_default().trim_start_matches(' ') } else { &text };
        let rest = text.strip_prefix("approve").map(|rest| rest.strip_prefix('d').unwrap_or(rest));
        rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_')) && self.limit.as_deref() == Some("none")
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

/// The installed defaults the front end found in its skill folder; without it, LBO_CONFIG_DEFAULTS or the built-in ones.
static CONFIG_DEFAULTS: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

pub fn set_config_defaults(path: std::path::PathBuf) {
    let _ = CONFIG_DEFAULTS.set(path);
}

pub fn config_defaults() -> Option<&'static Path> {
    CONFIG_DEFAULTS.get().map(std::path::PathBuf::as_path)
}

/// Merge the user's config over the installed defaults, matching jq's object merge in config.sh.
pub fn read_config<T: DeserializeOwned>(folders: &Folders) -> Result<T, Failure> {
    let path = folders.config();
    let source = path.display().to_string();
    let given = CONFIG_DEFAULTS.get().map(|path| path.clone().into_os_string()).or_else(|| std::env::var_os("LBO_CONFIG_DEFAULTS"));
    let mut config: Value = match given {
        Some(defaults) => read(Path::new(&defaults))?,
        None => parse(include_bytes!("../../templates/config.json"), "installed config defaults")?,
    };
    if !config.is_object() {
        return Err(Failure::new(5, "installed config defaults must contain a JSON object"));
    }
    match fs::read(&path) {
        Ok(content) => {
            let mut overrides: Value = parse(&content, &source)?;
            if !overrides.is_object() {
                return Err(Failure::new(5, format!("{source} must contain a JSON object")));
            }
            if !folders.home.join(".config-overrides").is_file()
                && let Some(runtimes) = overrides.get_mut("runtimes").and_then(Value::as_object_mut) {
                for plan in runtimes.values_mut().filter_map(Value::as_object_mut) {
                    plan.entry("max_parallel").or_insert(Value::Null);
                }
            }
            merge_config(&mut config, overrides);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => (),
        Err(error) => return Err(Failure::new(5, format!("cannot read {source}: {error}"))),
    }
    parse(config.to_string().as_bytes(), &source)
}

fn merge_config(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(base), Value::Object(overlay)) => {
            for (key, value) in overlay { merge_config(base.entry(key).or_insert(Value::Null), value); }
        }
        (base, overlay) => *base = overlay,
    }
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
