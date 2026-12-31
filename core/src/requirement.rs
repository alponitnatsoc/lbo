//! A requirement's way through the board: `next`, the closing steps, `close`, `park`, and what `land` and `rollback`
//! record. Several items may be ACTIVE at once; this file only looks at the one on its own board.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;

use serde_json::{Map, Value, json};

use crate::Failure;
use crate::args::{self, Args};
use crate::folders::{Folders, git};
use crate::model::{self, Backlog, Board, Feature, Gate, Item, ItemStatus, LoopStatus, Parked, name, number, shown};
use crate::status::waiting_requests;
use crate::store::{Change, Store};
use crate::time::Seconds;

fn refuse<T>(why: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::new(1, why.into()))
}

fn active(board: &Board) -> Result<String, Failure> {
    board.active().map(String::from).ok_or_else(|| Failure::new(1, "no active feature"))
}

pub fn next(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let wanted = match args.words.as_slice() {
        [] => None,
        [id] => Some(id.as_str()),
        _ => return refuse("usage: lbo.sh next [id]"),
    };
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let Some(mut backlog) = Backlog::read(folders)? else { return refuse("no backlog yet") };
    if let Some(on_board) = board.active() {
        let is_active = backlog.item(on_board).is_none_or(|item| item.status == Some(ItemStatus::Active));
        // After a requirement has closed, a running step belongs to the next one, such as its analyst.
        let is_open = is_active && (!board.steps.is_empty() || board.feature.gate != Some(Gate::Closed));
        if is_open || !board.tasks.is_empty() {
            return refuse(format!("{on_board} is still on the board; finish it (lbo.sh gate) or set it aside (lbo.sh park) first"));
        }
        if is_active && wanted.is_none() && backlog.item(on_board).is_some() {
            return refuse(format!("{on_board} is not closed yet: lbo.sh close"));
        }
    }
    let item = choose(&backlog, wanted)?.clone();
    if args.option("check").is_some() {
        let _ = writeln!(out, "{}", item.id); // lbo.sh does git work for this item before it is started
        return Ok(());
    }
    let Some(base) = git(&folders.root, &["rev-parse", "HEAD"]) else {
        return refuse("the repository has no commit yet; make one first, e.g. git commit --allow-empty -m init");
    };
    let mut checks = item.checks.clone();
    // What is not DONE is not in the base, so its checks could not pass here.
    for other in item.reverify.iter().filter_map(|id| backlog.item(id)).filter(|other| other.is_done()) {
        checks.extend(other.checks.iter().cloned());
    }
    let mut seen = Vec::new();
    checks.retain(|check| !seen.contains(check) && { seen.push(check.clone()); true });
    let land = backlog.land.clone().unwrap_or("manual".to_string());
    board.feature = Feature {
        id: Some(item.id.clone()),
        goal: item.plain.clone().or(item.title.clone()),
        base: Some(base.clone()),
        path: Some("serial".to_string()),
        writes: item.writes.clone(),
        checks,
        land: Some(land.clone()),
        gate: Some(Gate::Work),
        ..Feature::default()
    };
    board.run.status = Some(LoopStatus::Run);
    board.run.wait_until = None;
    board.run.note = Some(String::new());
    if let Some(item) = backlog.item_mut(&item.id) {
        item.status = Some(ItemStatus::Active);
    }
    let _ = writeln!(out, "ACTIVE {}: {}", item.id, shown(&item.title));
    let size = item.other.get("size").map_or("M".to_string(), model::text);
    let _ = writeln!(out, "  size {size}  land {land}  base {}  checks {}", base.get(..9).unwrap_or(&base), board.feature.checks.len());
    let _ = writeln!(out, "  now slice it and save the task rows: lbo.sh tasks <file>   (lbo.sh ref starting)");
    store.save(Change::default().json(folders.backlog(), &backlog)?.json(folders.board(), &board)?)
}

fn choose<'a>(backlog: &'a Backlog, wanted: Option<&str>) -> Result<&'a Item, Failure> {
    let Some(id) = wanted else {
        return backlog.items.iter().find(|item| backlog.can_start(item)).ok_or_else(|| {
            let waiting = backlog.items.iter().filter(|item| item.status == Some(ItemStatus::Pending));
            let why: Vec<String> = waiting.map(|item| format!("{} waits on {}", item.id, backlog.missing_deps(item).join(", "))).collect();
            let why = if why.is_empty() { "nothing is PENDING".to_string() } else { why.join("; ") };
            Failure::new(1, format!("no item can start: {why}"))
        });
    };
    let Some(item) = backlog.item(id) else { return refuse(format!("{id} is not in the backlog")) };
    match &item.status {
        Some(ItemStatus::Pending) => {}
        Some(ItemStatus::Active) => return refuse(format!("{id} is already ACTIVE; another session may be working on it")),
        Some(ItemStatus::NeedsUpdate) => return refuse(format!("{id} is NEEDS_UPDATE ({}); revise it first: add {id}", shown(&item.note))),
        Some(status @ (ItemStatus::Parked | ItemStatus::RolledBack)) => {
            return refuse(format!("{id} is {}; when the person wants it again: lbo.sh backlog requeue {id}", name(status)));
        }
        status => return refuse(format!("{id} is {} and cannot be started", shown(&status.as_ref().map(name)))),
    }
    let missing = backlog.missing_deps(item);
    if missing.is_empty() { Ok(item) } else { refuse(format!("{id} waits on {}", missing.join(", "))) }
}

/// The two facts about the active requirement that are found out while working on it.
pub fn feature(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let id = active(&board)?;
    match words.as_slice() {
        ["path", path @ ("serial" | "parallel")] => board.feature.path = Some(path.to_string()),
        ["baseline", failing @ ..] if !failing.is_empty() => {
            for test in failing {
                if !board.feature.baseline_fail.iter().any(|known| known == test) {
                    board.feature.baseline_fail.push(test.to_string());
                }
            }
        }
        _ => return refuse("usage: lbo.sh feature path <serial | parallel>  |  lbo.sh feature baseline \"<failing test>\" ..."),
    }
    store.save(Change::default().json(folders.board(), &board)?)?;
    let _ = writeln!(out, "{id}: path {}, {} tests known to fail before it", shown(&board.feature.path), board.feature.baseline_fail.len());
    Ok(())
}

/// Moves the gate. lbo.sh works out which step comes next, from the roles that are on.
pub fn gate(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let id = active(&board)?;
    match args.words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["to", step] => {
            let open = board.open_work();
            if !open.is_empty() {
                let current = shown(&board.feature.gate.as_ref().map(name));
                return refuse(format!("cannot leave {current}: unfinished tasks or running steps: {}", open.join(" ")));
            }
            let step: Gate = model::parse(json!(step).to_string().as_bytes(), "the closing step")?;
            let _ = writeln!(out, "gate: {}", name(&step));
            board.feature.gate = Some(step);
        }
        ["skip", step] => {
            if !board.feature.skipped.iter().any(|known| known == step) {
                board.feature.skipped.push(step.to_string());
                board.feature.skipped.sort();
            }
            let _ = writeln!(out, "skipped {step} for {id}");
        }
        _ => return refuse("usage: lbo.sh gate [next | skip <TESTS|REVIEW|DOCS>]"),
    }
    store.save(Change::default().json(folders.board(), &board)?)
}

pub fn close(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let given: Map<String, Value> = match args.words.as_slice() {
        [] => Map::new(),
        [given] => args::json_input(given)?,
        _ => return refuse("usage: lbo.sh close [result file | JSON | -]"),
    };
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let id = active(&board)?;
    let mut backlog = Backlog::read(folders)?.unwrap_or_default();
    let is_active = backlog.item(&id).is_some_and(|item| item.status == Some(ItemStatus::Active));
    if board.tasks.is_empty() && !is_active {
        let _ = writeln!(out, "{id} is already closed");
        return Ok(());
    }
    if board.feature.gate != Some(Gate::Closed) {
        return refuse(format!("{id} is at {}; go through the closing steps first: lbo.sh gate", shown(&board.feature.gate.as_ref().map(name))));
    }
    let open = board.open_work();
    if !open.is_empty() {
        return refuse(format!("cannot close {id}: unfinished tasks or running steps: {}", open.join(" ")));
    }
    let now = number(Seconds::now().0.floor());
    let mut archived = Vec::new();
    for task in &board.tasks {
        let mut line: BTreeMap<String, Value> = BTreeMap::new();
        if let Ok(Value::Object(row)) = serde_json::to_value(task) {
            line.extend(row);
        }
        line.insert("feature".to_string(), json!(id));
        line.insert("closed_at".to_string(), json!(now));
        archived.push(line);
    }
    // What the tasks show; the figures given (quota, stops, sessions) are added and win.
    let mut result = Map::new();
    result.insert("tasks".to_string(), json!(board.tasks.len()));
    result.insert("retries".to_string(), json!(board.tasks.iter().filter_map(|task| task.attempts).sum::<u64>()));
    result.insert("fix_rounds".to_string(), json!(board.tasks.iter().filter_map(|task| task.fix).max().unwrap_or(0)));
    result.extend(given);
    // One that was rolled back or replaced meanwhile keeps that status: closing it only frees the board.
    let mut outcome = "item DONE".to_string();
    match backlog.item_mut(&id) {
        Some(item) if is_active => {
            item.status = Some(ItemStatus::Done);
            item.result = Some(result);
        }
        Some(item) => outcome = format!("item stays {}", shown(&item.status.as_ref().map(name))),
        None => {}
    }
    let count = board.tasks.len();
    board.tasks.clear();
    let mut status = LoopStatus::Done;
    if board.run.autonomy.as_deref() == Some("decide") {
        let requests = waiting_requests(folders, &backlog);
        if backlog.items.iter().any(|item| backlog.can_start(item)) || !requests.is_empty() {
            status = LoopStatus::Run;
        }
        let parked = backlog.items.iter().filter(|item| item.status == Some(ItemStatus::Parked)).map(|item| item.id.as_str());
        let parked: Vec<&str> = parked.collect();
        board.run.note = Some(if parked.is_empty() { String::new() } else { format!("parked: {}", parked.join(" ")) });
    }
    let _ = writeln!(out, "closed {id}: {count} tasks archived, {outcome}, loop {}", name(&status));
    if is_active && board.feature.land.as_deref().unwrap_or("manual") == "manual" {
        let _ = writeln!(out, "  after the person has merged lbo/{id}/integration: lbo.sh clean");
    }
    board.run.status = Some(status);
    let mut change = Change::default().append(folders.archive(), &archived)?;
    if folders.backlog().is_file() {
        change = change.json(folders.backlog(), &backlog)?;
    }
    store.save(change.json(folders.board(), &board)?)
}

/// Whether an item becomes PARKED when it is set aside. One that was replaced, removed, rolled back or needs an update
/// keeps that status, and only the board is freed.
fn becomes_parked(item: &Item) -> Result<bool, Failure> {
    let id = &item.id;
    match item.status {
        Some(ItemStatus::Done) => refuse(format!("{id} is DONE, so there is nothing to park")),
        Some(ItemStatus::Active) if item.checkpoint.is_some() => {
            refuse(format!("{id} has landed: finish it (lbo.sh gate, then lbo.sh close) or undo it (lbo.sh rollback {id})"))
        }
        Some(ItemStatus::Replaced | ItemStatus::Removed | ItemStatus::RolledBack | ItemStatus::NeedsUpdate) => Ok(false),
        _ => Ok(true),
    }
}

/// Records that the active requirement was set aside. lbo.sh has saved its unfinished work on its branches; before it does
/// that, it asks with `--check yes` whether the requirement can be parked at all.
pub fn park(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let [reason] = args.words.as_slice() else { return refuse("usage: lbo.sh park \"<reason>\"") };
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let id = active(&board)?;
    let mut backlog = Backlog::read(folders)?;
    let item = backlog.as_mut().and_then(|backlog| backlog.item_mut(&id));
    let is_parked = item.as_deref().map_or(Ok(true), becomes_parked)?;
    if args.option("check").is_some() {
        return Ok(());
    }
    let mut outcome = String::new();
    if let Some(item) = item {
        if is_parked {
            let mut other = Map::new();
            other.insert("at".to_string(), json!(number(Seconds::now().0.floor())));
            other.insert("branch".to_string(), json!(format!("lbo/{id}/integration")));
            item.status = Some(ItemStatus::Parked);
            item.parked = Some(Parked { reason: Some(reason.clone()), other });
        } else {
            outcome = format!(" It stays {}.", shown(&item.status.as_ref().map(name)));
        }
    }
    let mut change = keep_parked_board(folders, &id)?.json(folders.parked(&format!("{id}.board")), &board)?;
    if let Some(backlog) = &backlog {
        change = change.json(folders.backlog(), backlog)?;
    }
    board.feature = Feature {
        id: Some(String::new()),
        goal: Some(String::new()),
        base: Some(String::new()),
        path: Some("serial".to_string()),
        land: Some("manual".to_string()),
        gate: Some(Gate::Other("OPEN".to_string())),
        ..Feature::default()
    };
    board.tasks.clear();
    board.steps.clear();
    board.run.status = Some(LoopStatus::Run);
    board.run.wait_until = None;
    board.run.note = Some(format!("parked {id}: {reason}"));
    store.save(change.json(folders.board(), &board)?)?;
    let _ = writeln!(out, "parked {id}: {reason}.{outcome} Branch lbo/{id}/integration and parked/{id}.board.json are kept; the next requirement can start");
    Ok(())
}

/// The board of an earlier park of this requirement moves to `<id>.board-<n>.json`; the newest has the plain name.
fn keep_parked_board(folders: &Folders, id: &str) -> Result<Change, Failure> {
    let newest = folders.parked(&format!("{id}.board"));
    let change = Change::default();
    if !newest.exists() {
        return Ok(change);
    }
    let earlier = fs::read_to_string(&newest).map_err(|e| Failure::new(5, format!("cannot read {}: {e}", newest.display())))?;
    let free = (1..).map(|n: u32| folders.parked(&format!("{id}.board-{n}"))).find(|path| !path.exists());
    Ok(free.into_iter().fold(change, |change, path| change.text(path, earlier.clone())))
}

/// Records where a requirement was merged, so `rollback` can undo it.
pub fn landed(folders: &Folders, args: &Args) -> Result<(), Failure> {
    let [id] = args.words.as_slice() else { return refuse("landed needs a requirement") };
    let store = Store::open(folders)?;
    let Some(mut backlog) = Backlog::read(folders)? else { return Ok(()) };
    let mut checkpoint = Map::new();
    for part in ["before", "after", "branch", "mode"] {
        checkpoint.insert(part.to_string(), json!(args.option(part)));
    }
    checkpoint.insert("at".to_string(), json!(number(Seconds::now().0.floor())));
    if let Some(item) = backlog.item_mut(id) {
        item.checkpoint = Some(checkpoint);
    }
    store.save(Change::default().json(folders.backlog(), &backlog)?)
}

pub fn rolled_back(folders: &Folders, args: &Args) -> Result<(), Failure> {
    let [id] = args.words.as_slice() else { return refuse("rolled-back needs a requirement") };
    let store = Store::open(folders)?;
    let mut backlog: Backlog = model::read(&folders.backlog())?;
    if let Some(item) = backlog.item_mut(id) {
        item.status = Some(ItemStatus::RolledBack);
        item.rolled_back_at = Some(number(Seconds::now().0.floor()));
    }
    store.save(Change::default().json(folders.backlog(), &backlog)?)
}
