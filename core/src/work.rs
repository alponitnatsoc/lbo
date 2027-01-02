//! Tasks and role steps: writing the task rows, `start`, `finish` and the handoff of unfinished work.

use std::fmt::Write;

use serde_json::{Map, Value};

use crate::Failure;
use crate::args::{self, Args};
use crate::calibration;
use crate::checks::{self, Watchdog};
use crate::decisions;
use crate::folders::{FULL_RUN, Folders, is_plain_name};
use crate::ledger::{Config, Ledger, Runtime};
use crate::model::{self, Board, Gate, Step, Task, TaskStatus, amount, name, number};
use crate::paths;
use crate::quota::{self, Quota};
use crate::store::{Change, Store};
use crate::time::{Minutes, Seconds};
use crate::trust::{keep_review, review_of, verdict};

/// The board and the ledger of its runtime, which change together.
struct Books {
    board: Board,
    config: Config,
    runtime: Runtime,
    ledger: Ledger,
}

impl Books {
    fn read(folders: &Folders, now: Seconds) -> Result<Books, Failure> {
        let board = Board::read(folders)?;
        let config: Config = model::read_config(folders)?;
        let runtime = Runtime::find(folders, &config, None, &board)?;
        let ledger = Ledger::read(folders, &runtime, now)?;
        Ok(Books { board, config, runtime, ledger })
    }

    fn plan_scale(&self) -> f64 {
        self.runtime.plan.plan_scale.unwrap_or(1.0)
    }

    /// Refuses work that would pass the runtime's limits. It decides on what is running, so call it before the work is added.
    fn refuse_without_room(&self, folders: &Folders, label: &str, est: f64, is_closing: bool, now: Seconds) -> Result<(), Failure> {
        quota::refuse_past_max_parallel(&self.board, &self.runtime, label)?;
        Quota::read(folders, &self.board, &self.config, &self.runtime, &self.ledger, now)?.refuse_past_limit(label, est, is_closing)
    }

    fn change(&self, folders: &Folders) -> Result<Change, Failure> {
        Change::default().json(folders.board(), &self.board)?.json(folders.ledger(&self.runtime), &self.ledger)
    }
}

pub fn start(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let (id, role) = match args.words.as_slice() {
        [id] => (id, None),
        [id, role] if role.is_empty() => (id, None),
        [id, role] => (id, Some(role.as_str())),
        _ => return Err(Failure::new(1, "usage: lbo.sh start <task>  |  lbo.sh start <id> <role>")),
    };
    let owner = args.option("owner").map(String::from);
    let store = Store::open(folders)?;
    let now = Seconds::now();
    let mut books = Books::read(folders, now)?;
    match role {
        // Naming the role a task row has anyway means the task.
        Some(role) if books.board.task(id).is_none_or(|task| task.role() != role) => {
            start_step(folders, &mut books, id, role, args.tier(role)?, owner, now)?;
            put_answer_away(folders, &books.board, id, role)?;
            let _ = writeln!(out, "{id}/{role} IN_PROGRESS");
        }
        _ => {
            start_task(folders, &mut books, id, owner, now)?;
            let _ = writeln!(out, "{id} IN_PROGRESS");
        }
    }
    store.save(books.change(folders)?)
}

/// The answer of an earlier step is none of this one. It is kept next to it, for who wants to read it.
fn put_answer_away(folders: &Folders, board: &Board, id: &str, role: &str) -> Result<(), Failure> {
    let name = match review_of(role, id, board.active().unwrap_or_default()) {
        Some(review) => format!("{review}-{id}.md"),
        None if role == "decider" => format!("decision-{id}.md"),
        None => return Ok(()),
    };
    let (file, old) = (folders.finding(&name), folders.finding(&format!("{name}.old")));
    match std::fs::rename(&file, old) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Failure::new(1, format!("cannot put the earlier answer {} away: {e}", file.display()))),
        _ => Ok(()),
    }
}

/// A role step (gate verifier, validator, reviewer, analyst, architect, merger, docs) is not a task row. It is kept in
/// board.steps while it runs, so status, stale and the ledger see it.
fn start_step(folders: &Folders, books: &mut Books, id: &str, role: &str, tier: &str, owner: Option<String>, now: Seconds) -> Result<(), Failure> {
    if books.board.steps.iter().any(|step| step.id == id && step.role == role) {
        return Err(Failure::new(1, format!("{id}/{role} is already IN_PROGRESS; do not dispatch it again. If its agent is gone: lbo.sh finish {id} {role} READY")));
    }
    let top_tier = u64::from(tier == "t3");
    let cap = books.runtime.plan.t3_calls_per_window.unwrap_or(2);
    let used = books.ledger.t3_calls();
    if top_tier > 0 && used >= cap {
        return Err(Failure::new(1, format!("top-tier call limit for this window reached ({used} of {cap}); wait for the reset or ask the person")));
    }
    if role == "merger" {
        refuse_while_judged(&books.board, &format!("{id}/{role}"))?;
    }
    let est = calibration::estimate(&books.board, tier, 1, books.plan_scale());
    let is_closing = quota::is_closing_step(folders, &books.board, id, role)?;
    books.refuse_without_room(folders, &format!("{id}/{role}"), est, is_closing, now)?;
    let mut other = Map::new();
    other.insert("status".to_string(), Value::from("IN_PROGRESS"));
    // What a review looks at: a commit made while it runs is not reviewed.
    if review_of(role, id, books.board.active().unwrap_or_default()).is_some()
        && let Some(tip) = decisions::entry(folders, &books.board, id, now).tip.filter(|tip| !tip.is_empty()) {
        other.insert("tip".to_string(), Value::from(tip));
    }
    books.board.steps.push(Step {
        id: id.to_string(),
        role: role.to_string(),
        est_pct: Some(number(est)),
        started_at: Some(number(now.0.floor())),
        owner,
        other,
    });
    books.ledger.add(est, top_tier, now);
    Ok(())
}

/// While the Decider reads changed tests, nothing else may commit to the integration branch: its yes covers the branch as
/// it is when the step is finished.
fn refuse_while_judged(board: &Board, label: &str) -> Result<(), Failure> {
    let judged = format!("{}-testdiff", board.active().unwrap_or_default());
    if board.steps.iter().any(|step| step.role == "decider" && step.id == judged) {
        return Err(Failure::new(1, format!("{label} was not started: the Decider reads the changed tests on the integration branch, and its yes would cover this work too. Start it after lbo.sh finish {judged} decider <status>")));
    }
    Ok(())
}

fn start_task(folders: &Folders, books: &mut Books, id: &str, owner: Option<String>, now: Seconds) -> Result<(), Failure> {
    let board = &books.board;
    let task = board.task(id).ok_or_else(|| {
        Failure::new(1, format!("no task {id} on the board (for a role step: lbo.sh start {id} <role>)"))
    })?;
    match &task.status {
        TaskStatus::Ready | TaskStatus::Paused | TaskStatus::Blocked => {}
        TaskStatus::InProgress => {
            let Minutes(running) = now.since(task.started().unwrap_or(now)).whole_minutes();
            return Err(Failure::new(1, format!("{id} is already IN_PROGRESS ({running}m); do not dispatch it again. If its agent is gone: lbo.sh finish {id} PAUSED (it left a handoff) or READY")));
        }
        other => return Err(Failure::new(1, format!("{id} is {} and cannot be started", name(other)))),
    }
    let is_open = |dep: &&String| board.task(dep).is_some_and(|task| task.status != TaskStatus::Done);
    let open: Vec<&str> = task.deps.iter().filter(is_open).map(String::as_str).collect();
    if !open.is_empty() {
        return Err(Failure::new(1, format!("{id} waits on unfinished tasks: {}", open.join(" "))));
    }
    let same_worktree = |other: &Task| other.worktree() == task.worktree();
    let clash: Vec<&str> = board
        .tasks
        .iter()
        .filter(|other| other.id != id && other.is_running())
        .filter(|other| same_worktree(other) || !paths::shared(&task.writes, &other.writes).is_empty())
        .map(|other| other.id.as_str())
        .collect();
    if !clash.is_empty() {
        return Err(Failure::new(1, format!("{id} shares a worktree or write path with running tasks: {}", clash.join(" "))));
    }
    if task.worktree() == "_int" {
        refuse_while_judged(board, id)?;
    }
    if task.fix.unwrap_or(0) >= 4 && task.arch_review != Some(true) {
        return Err(Failure::new(1, format!("{id} is fix round 4, the last one. It needs one bounded Architect review of the finding and the fix plan first: lbo.sh brief {id} architect, lbo.sh start {id} architect, dispatch, lbo.sh finish {id} architect DONE")));
    }
    let est = amount(&task.est_pct).unwrap_or(0.0);
    books.refuse_without_room(folders, id, est, quota::is_closing(&books.board), now)?;
    if let Some(task) = books.board.task_mut(id) {
        task.status = TaskStatus::InProgress;
        task.started_at = Some(number(now.0.floor()));
        task.owner = owner;
    }
    books.ledger.add(est, 0, now);
    Ok(())
}

const FINISH_USAGE: &str = "usage: lbo.sh finish <task> <DONE|PAUSED|BLOCKED|FAILED|READY> [actual_pct]  |  lbo.sh finish <id> <role> <status> [actual_pct]";

/// The outcomes an agent's work can have.
fn outcome(word: &str) -> Option<TaskStatus> {
    match word {
        "DONE" => Some(TaskStatus::Done),
        "PAUSED" => Some(TaskStatus::Paused),
        "BLOCKED" => Some(TaskStatus::Blocked),
        "FAILED" => Some(TaskStatus::Failed),
        "READY" => Some(TaskStatus::Ready),
        _ => None,
    }
}

pub fn finish(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let usage = || Failure::new(1, FINISH_USAGE);
    let words: Vec<&str> = args.words.iter().map(String::as_str).filter(|word| !word.is_empty()).collect();
    let (id, role, rest) = match words.as_slice() {
        [id, status, rest @ ..] if outcome(status).is_some() => (*id, None, (*status, rest)),
        [id, role, status, rest @ ..] => (*id, Some(*role), (*status, rest)),
        _ => return Err(usage()),
    };
    let status = outcome(rest.0).ok_or_else(usage)?;
    let actual: Option<f64> = match rest.1 {
        [] => None,
        [actual] => Some(actual.parse().ok().filter(|value: &f64| value.is_finite() && *value >= 0.0).ok_or_else(usage)?),
        _ => return Err(usage()),
    };
    let store = Store::open(folders)?;
    let now = Seconds::now();
    let mut books = Books::read(folders, now)?;
    refuse_running_checks(folders, &books.board, id, role, &status, now)?;
    let label = role.map_or(id.to_string(), |role| format!("{id}/{role}"));
    // the ledger has the estimate; replace it with the measured figure when there is one. Work that ran across a reset
    // opens the next window, also without a figure
    let correction = quota::correction(&books.board, &label, &books.ledger, actual, now);
    let mut decision = None;
    match role {
        Some(role) => {
            let board = &mut books.board;
            let place = board.steps.iter().position(|step| step.id == id && step.role == role).ok_or_else(|| {
                Failure::new(1, format!("{id}/{role} is not running; a role step must be started (lbo.sh start {id} {role}) before it is dispatched"))
            })?;
            if role == "decider" && status == TaskStatus::Done {
                decision = Some(decisions::from_decider(folders, args, board, id, now, out)?);
            }
            let step = board.steps.remove(place);
            if let Some(review) = review_of(role, id, board.active().unwrap_or_default()).filter(|_| status == TaskStatus::Done) {
                finish_review(folders, board, review, &step, out);
            }
            if role == "architect" && status == TaskStatus::Done && let Some(task) = board.task_mut(id) {
                task.arch_review = Some(true);
            }
        }
        None => finish_task(&mut books.board, id, &status, actual, args)?,
    }
    let mut change = if let Some(percent) = correction {
        books.ledger.add(percent, 0, now);
        books.change(folders)?
    } else {
        Change::default().json(folders.board(), &books.board)?
    };
    if let Some(decision) = decision {
        change = change.append(folders.decisions(), &[decision])?;
    }
    store.save(change)?;
    let _ = writeln!(out, "{label} {}", name(&status));
    Ok(())
}

/// The verdict of a review comes from the file it wrote, never from the one who finishes the step.
fn finish_review(folders: &Folders, board: &mut Board, review: &str, step: &Step, out: &mut String) {
    let path = folders.finding(&format!("{review}-{}.md", step.id));
    let Some(passed) = verdict(&args::file_text(&path)) else {
        let _ = writeln!(out, "no verdict recorded: {} has no line \"Verdict: CLEAR\" or \"Verdict: FINDINGS\", so this review does not count as passed", path.display());
        return;
    };
    let tip = step.other.get("tip").and_then(Value::as_str).unwrap_or_default();
    let mut reviews = board.feature.other.get("reviews").and_then(Value::as_object).cloned().unwrap_or_default();
    let counts = keep_review(&mut reviews, review, tip, passed, &path.display().to_string());
    board.feature.other.insert("reviews".to_string(), Value::Object(reviews));
    let _ = writeln!(out, "review {review}: {}", match (counts, passed) {
        (true, _) => "passed",
        (false, true) => "earlier findings on the same content stand: fix them, or ask for a yes",
        (false, false) => "findings",
    });
}

fn finish_task(board: &mut Board, id: &str, status: &TaskStatus, actual: Option<f64>, args: &Args) -> Result<(), Failure> {
    let task = board.task_mut(id).ok_or_else(|| Failure::new(1, format!("no task {id} on the board")))?;
    if !task.is_running() {
        return Err(Failure::new(1, format!("{id} is {}, not IN_PROGRESS; a task must be started (lbo.sh start {id}) before it is dispatched", name(&task.status))));
    }
    let tier = args.tier(task.role())?;
    task.status = status.clone();
    task.started_at = None;
    task.owner = None;
    if !matches!(status, TaskStatus::Done | TaskStatus::Paused) {
        task.attempts = Some(task.attempts.unwrap_or(0) + 1);
    }
    let (est, files) = (amount(&task.est_pct).unwrap_or(0.0), task.writes.len());
    // Work that went back unmeasured (its session ended, or it never ran) says nothing about the estimates.
    if actual.is_some() || *status != TaskStatus::Ready {
        calibration::record(board, id, tier, files, est, actual);
    }
    Ok(())
}

/// A check still running where this work happens means its agent has not really finished: refuse DONE, warn otherwise.
fn refuse_running_checks(folders: &Folders, board: &Board, id: &str, role: Option<&str>, status: &TaskStatus, now: Seconds) -> Result<(), Failure> {
    let place = match role {
        Some(_) if id == FULL_RUN => FULL_RUN,
        Some(_) => "_int",
        None => board.task(id).map_or("_int", Task::worktree),
    };
    let folder = role.map_or_else(|| folders.worktree(place), |_| folders.worktree_of_step(id));
    let Ok(worktree) = folder.canonicalize() else { return Ok(()) };
    for check in checks::running(folders, now).iter().filter(|check| check.folder.starts_with(&worktree)) {
        let (check_name, group) = (&check.name, check.process_group);
        if *status == TaskStatus::Done {
            return Err(Failure::new(1, format!("check {check_name} is still running in {place} (process group {group}); an agent is not finished while its command runs. Wait for it, or stop it (kill -- -{group}), then finish")));
        }
        let gone = if matches!(check.watchdog, Watchdog::Gone) { " (its watchdog is gone)" } else { "" };
        eprintln!("warning: check {check_name} is still running in {place}{gone}; stop it before another agent works there: kill -- -{group}");
    }
    Ok(())
}

pub fn handoff(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let [id, given] = args.words.as_slice() else {
        return Err(Failure::new(1, "usage: lbo.sh handoff <task> <file | JSON | ->   It keeps what a stopped agent left for the one that goes on: the task's id, and a file with its handoff. Without a stopped task there is nothing to hand off; lbo.sh status shows where things stand"));
    };
    let handoff: Map<String, Value> = args::json_input(given)?;
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let task = board.task_mut(id).ok_or_else(|| Failure::new(1, format!("no task {id} on the board")))?;
    task.handoff = Some(Value::Object(handoff));
    store.save(Change::default().json(folders.board(), &board)?)?;
    let _ = writeln!(out, "{id}: handoff stored");
    Ok(())
}

/// Puts task rows on the board, or replaces rows whose work has not started or stopped unfinished.
pub fn tasks(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let given: Vec<Task> = match args.words.as_slice() {
        [word, id] if word == "drop" => return drop_task(folders, id, out),
        [given] => match args::json_input::<Value>(given)? {
            rows @ Value::Array(_) => model::parse(rows.to_string().as_bytes(), "the task rows")?,
            row => vec![model::parse(row.to_string().as_bytes(), "the task row")?],
        },
        _ => return Err(Failure::new(1, "usage: lbo.sh tasks <file | JSON | ->  |  lbo.sh tasks drop <id>")),
    };
    let store = Store::open(folders)?;
    let mut books = Books::read(folders, Seconds::now())?;
    if books.board.active().is_none() {
        return Err(Failure::new(1, "no active requirement; start one first: lbo.sh next"));
    }
    if books.board.feature.gate == Some(Gate::Closed) {
        return Err(Failure::new(1, "the requirement is closed; close it (lbo.sh close), then lbo.sh next"));
    }
    let cap = books.config.task_cap_pct.unwrap_or(15.0);
    let ids: Vec<String> = given.iter().map(|task| task.id.clone()).collect();
    for mut task in given {
        check_row(&task, &books.board, &ids)?;
        if crate::one_worktree::is_on() && task.worktree() != "_int" {
            task.wt = Some("_int".to_string());
            let _ = writeln!(out, "{}: in _int, the one worktree of this session, so after the others", task.id);
        }
        if task.est_pct.is_none() {
            let est = calibration::estimate(&books.board, args.tier(task.role())?, task.writes.len(), books.plan_scale());
            task.est_pct = Some(number(est));
        }
        let est = amount(&task.est_pct).unwrap_or(0.0);
        let _ = writeln!(out, "{} READY  est {est}%", task.id);
        if est > cap {
            let _ = writeln!(out, "  over task_cap_pct ({cap}%): split it before it starts");
        }
        match books.board.task_mut(&task.id) {
            Some(old) => {
                task.attempts = task.attempts.max(old.attempts);
                task.arch_review = task.arch_review.or(old.arch_review);
                task.handoff = task.handoff.or(old.handoff.take());
                *old = task;
            }
            None => books.board.tasks.push(task),
        }
    }
    model::check_dependencies(books.board.tasks.iter().filter(|task| task.status != TaskStatus::Done)
        .map(|task| (task.id.as_str(), task.deps.as_slice())))?;
    store.save(Change::default().json(folders.board(), &books.board)?)
}

fn check_row(task: &Task, board: &Board, given: &[String]) -> Result<(), Failure> {
    let id = &task.id;
    let refuse = |why: String| Err(Failure::new(1, format!("task {id}: {why}; nothing was saved")));
    if !is_plain_name(id) || id.eq_ignore_ascii_case("_int") {
        return refuse("an id is letters, digits, '.', '_' and '-', because it names a branch and a folder".to_string());
    }
    if id.eq_ignore_ascii_case("integration") || id.contains("..") || id.ends_with(['.']) || id.ends_with(".lock") {
        return refuse("git cannot use it for a branch: not 'integration', no '..', no end of '.' or '.lock'".to_string());
    }
    if given.iter().chain(board.tasks.iter().map(|old| &old.id)).any(|other| other != id && other.eq_ignore_ascii_case(id)) {
        return refuse("it differs only in capitals from another id, and a Mac gives both one folder".to_string());
    }
    if let Some(path) = task.writes.iter().find(|path| paths::expands(path)) {
        return refuse(format!("{path} has a brace list that a shell expands: write one path per entry, or use * and ?"));
    }
    if given.iter().filter(|other| *other == id).count() > 1 {
        return refuse("it is there twice".to_string());
    }
    if task.title.as_deref().unwrap_or_default().is_empty() || task.writes.is_empty() {
        return refuse("a row needs a title and the files it writes".to_string());
    }
    if task.status != TaskStatus::Ready {
        return refuse("a new row is READY; start and finish change its status".to_string());
    }
    if let Some(dep) = task.deps.iter().find(|dep| *dep == id || (board.task(dep).is_none() && !given.contains(dep))) {
        return refuse(format!("it cannot wait on {dep}, which is not another task"));
    }
    match board.task(id).map(|old| &old.status) {
        Some(old @ (TaskStatus::InProgress | TaskStatus::Done)) => refuse(format!("it is already on the board and {}", name(old))),
        _ => Ok(()),
    }
}

fn drop_task(folders: &Folders, id: &str, out: &mut String) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let task = board.task(id).ok_or_else(|| Failure::new(1, format!("no task {id} on the board")))?;
    if matches!(task.status, TaskStatus::InProgress | TaskStatus::Done) {
        return Err(Failure::new(1, format!("{id} is {} and stays on the board", name(&task.status))));
    }
    if let Some(waiting) = board.tasks.iter().find(|other| other.deps.iter().any(|dep| dep == id)) {
        return Err(Failure::new(1, format!("{} waits on {id}; change that task first", waiting.id)));
    }
    board.tasks.retain(|task| task.id != id);
    store.save(Change::default().json(folders.board(), &board)?)?;
    let _ = writeln!(out, "dropped {id}");
    Ok(())
}
