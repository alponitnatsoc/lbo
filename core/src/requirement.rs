//! A requirement's way through the board: `next`, the closing steps, `close`, `park`, and what `land` and `rollback`
//! record. Several items may be ACTIVE at once; this file only looks at the one on its own board.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;

use serde_json::{Map, Value, json};

use crate::Failure;
use crate::args::{self, Args};
use crate::decisions;
use crate::folders::Folders;
use crate::git::read as git;
use crate::intake::{check_checks, is_diffcheck, same_suite};
use crate::model::{self, Backlog, Board, Decision, DeferredProof, Feature, Gate, Item, ItemStatus, LoopStatus, Missing, Parked, amount, name, number, shown};
use crate::status::requests_to_add;
use crate::store::{Change, Store};
use crate::time::Seconds;
use crate::trust::{kind_of, settle_kind, unsaid_kind};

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
    if args.option("session").is_some() && board.is_halted() {
        return refuse(format!("the loop is halted ({}), so a session of lbo-loop starts nothing. End this session", board.run.note.as_deref().unwrap_or_default()));
    }
    crate::onboarding::require_baseline(folders)?;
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
    let decisions = decisions::all(folders)?;
    let item = choose(&backlog, &decisions, wanted)?.clone();
    refuse_without_proof(&item)?;
    if args.option("check").is_some() {
        let _ = writeln!(out, "{}", item.id); // lbo.sh does git work for this item before it is started
        if wanted.is_none() {
            for pending in backlog.items.iter().take_while(|pending| pending.id != item.id).filter(|pending| pending.status == Some(ItemStatus::Pending)) {
                let open = decisions::open_questions(&decisions, &pending.id);
                if !open.is_empty() {
                    let _ = writeln!(out, "  skipped {}: awaiting {} (lbo.sh decisions open)", pending.id, open.join(", "));
                }
            }
        }
        return Ok(());
    }
    let Some(base) = git(&folders.root, &["rev-parse", "HEAD"]) else {
        return refuse("the repository has no commit yet; make one first, e.g. git commit --allow-empty -m init");
    };
    let mut checks = item.checks.clone();
    // What has not landed is not in the base, so its checks could not pass here.
    for other in item.reverify.iter().filter_map(|id| backlog.item(id)).filter(|other| other.has_landed()) {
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
        started_at: Some(number(Seconds::now().0.floor())),
        land: Some(land.clone()),
        gate: Some(Gate::Work),
        ..Feature::default()
    };
    board.run.status = Some(LoopStatus::Run);
    board.run.wait_until = None;
    board.run.note = Some(String::new());
    let mut kind = String::new();
    if let Some(item) = backlog.item_mut(&item.id) {
        item.status = Some(ItemStatus::Active);
        if args.option("unattended").is_some() {
            settle_kind(item);
        }
        if kind_of(item).is_empty() {
            kind = unsaid_kind(&[&item.id]);
        }
    }
    let _ = writeln!(out, "ACTIVE {}: {}", item.id, shown(&item.title));
    let size = item.other.get("size").map_or("M".to_string(), model::text);
    let _ = writeln!(out, "  size {size}  land {land}  base {}  checks {}", base.get(..9).unwrap_or(&base), board.feature.checks.len());
    if !kind.is_empty() {
        let _ = writeln!(out, "{kind}");
    }
    let unproven = item.accept_lines().iter().filter(|line| line.proof.is_none()).count();
    if unproven > 0 {
        let _ = writeln!(out, "  {unproven} acceptance lines name no proof, so it would close PARTIAL. Name one for each now, with its text unchanged: lbo.sh backlog set {} '{{\"accept\": [{ACCEPT_FORM}]}}'", item.id);
    }
    let _ = writeln!(out, "  now slice it and save the task rows: lbo.sh tasks <file>   (lbo.sh ref starting)");
    store.save(Change::default().json(folders.backlog(), &backlog)?.json(folders.board(), &board)?)
}

/// How a line of `accept` is written.
pub const ACCEPT_FORM: &str = r#"{"text": "what a person can see", "proof": "<one of its checks> | person", "control": "<where a user starts it> | none"}"#;

/// Without a check or an acceptance line nothing could ever show that it is finished.
fn refuse_without_proof(item: &Item) -> Result<(), Failure> {
    if item.has_proof() {
        return Ok(());
    }
    let id = &item.id;
    refuse(format!("{id} has no checks and no acceptance list, so nothing could show that it is finished. Add them first: lbo.sh backlog set {id} '{{\"checks\": [\"<command>\"], \"accept\": [{ACCEPT_FORM}]}}'"))
}

/// Whether `next` starts this item by itself: nothing holds it back, something can show that it is finished, and the person has
/// no open question about it. A run goes on while there is one.
pub fn is_startable(backlog: &Backlog, decisions: &[Decision], item: &Item) -> bool {
    backlog.can_start(item) && item.has_proof() && decisions::open_questions(decisions, &item.id).is_empty()
}

fn choose<'a>(backlog: &'a Backlog, decisions: &[Decision], wanted: Option<&str>) -> Result<&'a Item, Failure> {
    let Some(id) = wanted else {
        return backlog.items.iter().find(|item| is_startable(backlog, decisions, item)).ok_or_else(|| {
            let waiting = backlog.items.iter().filter(|item| item.status == Some(ItemStatus::Pending));
            let why = |item: &Item| {
                let (id, missing, open) = (&item.id, backlog.missing_deps(item), decisions::open_questions(decisions, &item.id));
                if !missing.is_empty() {
                    format!("{id} waits on {}", missing.join(", "))
                } else if !open.is_empty() {
                    format!("{id} waits for the person's answer to {} (lbo.sh decisions open)", open.join(", "))
                } else {
                    refuse_without_proof(item).err().map_or(String::new(), |refusal| refusal.message)
                }
            };
            let why: Vec<String> = waiting.map(why).collect();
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

/// Facts about the active requirement that are found out while working on it.
pub fn feature(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let id = active(&board)?;
    let mut change = Change::default();
    let mut said = String::new();
    match words.as_slice() {
        ["defer", "none"] => board.feature.deferred.clear(),
        ["defer", check, why] if !why.trim().is_empty() => {
            if args.option("unattended").is_some() && decisions::is_declined(&decisions::all(folders)?, &format!("{id}-defer")) {
                return refuse(format!("the person said no to {id}-defer (lbo.sh decisions {id}), so its checks run before landing{}", args.way_out()));
            }
            let check = defer(folders, args, &mut board, &id, check)?;
            let mut entry = decisions::entry(folders, &board, &format!("{id}-defer"), Seconds::now());
            entry.by = Some("orchestrator".to_string());
            entry.question = Some("Which checks may wait for the full run of the batch?".to_string());
            entry.decision = format!("DEFER: {check}");
            entry.why = Some(why.to_string());
            entry.limit = Some("none".to_string());
            change = change.append(folders.decisions(), &[entry])?;
            let users = match Backlog::read(folders)?.unwrap_or_default().other.get("has_users") {
                Some(Value::Bool(false)) => "the project has no users yet",
                Some(Value::Bool(true)) => "the project has users: a fault that lands reaches them",
                _ => "nobody said whether the project has users, so weigh it as if it had (lbo.sh backlog project '{\"has_users\": false}')",
            };
            let _ = writeln!(said, "  {users}");
            let _ = writeln!(said, "  waits for the full run: {check}\n  that is no pass: it stays listed (lbo.sh deferred) until it has run and passed with this in it");
        }
        ["check", check] if !check.trim().is_empty() => {
            check_checks(folders, &id, &[check.to_string()])?;
            if !board.feature.checks.iter().any(|known| known == check) {
                board.feature.checks.push(check.to_string());
            }
            // The item has it too, so that it can be named as the proof of an acceptance line.
            let mut backlog = Backlog::read(folders)?.unwrap_or_default();
            if let Some(item) = backlog.item_mut(&id).filter(|item| !item.checks.iter().any(|known| known == check)) {
                item.checks.push(check.to_string());
                change = change.json(folders.backlog(), &backlog)?;
            }
            let _ = writeln!(said, "  check {}: {check}", board.feature.checks.len());
            let twins: Vec<String> = board.feature.checks.iter().filter(|known| *known == check || same_suite(&[known.to_string(), check.to_string()]).is_some()).cloned().collect();
            if let Some(twice) = same_suite(&twins) {
                let _ = writeln!(said, "{}", twice.replace("<id>", &id));
            }
        }
        ["path", path @ ("serial" | "parallel")] => board.feature.path = Some(path.to_string()),
        ["baseline", failing @ ..] if !failing.is_empty() => {
            for test in failing {
                if !board.feature.baseline_fail.iter().any(|known| known == test) {
                    board.feature.baseline_fail.push(test.to_string());
                }
            }
        }
        _ => return refuse("usage: lbo.sh feature path <serial | parallel>  |  lbo.sh feature baseline \"<failing test>\" ...  |  lbo.sh feature check \"<command>\"  |  lbo.sh feature defer <number or text of a check> \"<why it may wait>\"  |  lbo.sh feature defer none"),
    }
    store.save(change.json(folders.board(), &board)?)?;
    let _ = writeln!(out, "{id}: path {}, {} tests known to fail before it", shown(&board.feature.path), board.feature.baseline_fail.len());
    out.push_str(&said);
    Ok(())
}

/// Marks a check of the active requirement as one that waits for the full run. The orchestrator weighs the risk; what is
/// refused here may never wait, whatever it thinks.
fn defer(folders: &Folders, args: &Args, board: &mut Board, id: &str, wanted: &str) -> Result<String, Failure> {
    let checks = &board.feature.checks;
    let by_number = wanted.parse::<usize>().ok().and_then(|n| checks.get(n.checked_sub(1)?));
    let Some(check) = by_number.or(checks.iter().find(|check| *check == wanted)).cloned() else {
        let list: Vec<String> = checks.iter().enumerate().map(|(at, check)| format!("\n  {} {check}", at + 1)).collect();
        return refuse(format!("{id} has no check {wanted}. Its checks:{}", list.concat()));
    };
    let failed: Vec<String> = args.option("failed").map_or(Ok(Vec::new()), |list| model::parse(list.as_bytes(), "--failed"))?;
    if failed.contains(&check) {
        return refuse(format!(
            "this check has FAILED on the content that is there now, so it cannot wait: Diagnostician, then a fix task (lbo.sh ref closing). When all that fails \
             in it failed before {id} too: ask the person, whose own yes is the only one that counts (unattended: lbo.sh park), then: lbo.sh decide --by person {id}-checks \"<question>\" \"APPROVE\" \"<the tests, and how you know>\""
        ));
    }
    if is_diffcheck(&check) {
        return refuse("diffcheck takes no time and always counts; it cannot wait");
    }
    let backlog = Backlog::read(folders)?.unwrap_or_default();
    if let Some(owner) = backlog.items.iter().find(|item| !matches!(item.status, Some(ItemStatus::Replaced | ItemStatus::Removed)) && item.data_checks().contains(&check)) {
        return refuse(format!("this check shows that {} loses no data. It runs before every landing and can never wait", owner.id));
    }
    let Some(item) = backlog.item(id) else { return refuse(format!("{id} is not in the backlog")) };
    match item.risk("data_risk") {
        None => return refuse(format!(
            "nobody has said yet whether {id} can lose data that cannot be recovered. Weigh it first: does it delete, overwrite or migrate anything? \
             lbo.sh backlog set {id} '{{\"data_risk\": \"none\"}}', or '{{\"data_risk\": \"<what could be lost>\", \"data_checks\": [\"<the check on fake data>\"]}}'. \
             Not sure: ask the person; unattended: let the check run"
        )),
        Some(risk) if !risk.is_empty() && item.data_checks().is_empty() => {
            return refuse(format!("{id} could lose data ({risk}) and names no data_checks, so no check of it may wait"));
        }
        Some(_) => {}
    }
    if item.accept_lines().iter().any(|line| line.proof.as_deref() == Some(check.as_str())) {
        return refuse(format!("this check is the proof of an acceptance line of {id}, so it runs before landing. When a faster one proves the same: \
                               lbo.sh feature check \"<command>\", and name it as the proof with lbo.sh backlog set {id}"));
    }
    if !board.feature.deferred.contains(&check) {
        board.feature.deferred.push(check.clone());
    }
    if !board.feature.checks.iter().any(|other| !is_diffcheck(other) && !board.feature.deferred.contains(other)) {
        return refuse(format!("then nothing would show that {id} works. Add the tests of this change first: lbo.sh feature check \"<command>\""));
    }
    Ok(check)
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
            if let Some(commit) = args.option("proved") {
                board.feature.other.insert("proved".to_string(), json!(commit));
            }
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
    let mut left = String::new();
    // The failed checks that landed with the person's yes: [[check, seen failing before]].
    let failing: Vec<(String, bool)> = args.option("already-failing").map_or(Ok(Vec::new()), |list| model::parse(list.as_bytes(), "--already-failing"))?;
    match backlog.item_mut(&id) {
        Some(item) if is_active => {
            let mut missing = missing_lines(folders, args, &board, item)?;
            let deferred: Vec<String> = args.option("deferred").map_or(Ok(Vec::new()), |checks| model::parse(checks.as_bytes(), "--deferred"))?;
            if let Some(landing) = args.option("landing") {
                missing.extend(deferred.into_iter().enumerate().map(|(at, check)| Missing {
                    id: format!("{id}-deferred-{}", at + 1),
                    text: check.clone(),
                    why: Some("deferred at landing; run lbo.sh batch".to_string()),
                    deferred: Some(DeferredProof { check, landing: landing.to_string() }),
                }));
            }
            item.status = Some(if missing.is_empty() { ItemStatus::Done } else { ItemStatus::Partial });
            if !missing.is_empty() {
                outcome = "item PARTIAL".to_string();
            }
            for line in &missing {
                let _ = writeln!(left, "  missing {}: {} ({})", line.id, line.text, shown(&line.why));
            }
            item.missing = missing;
            item.result = Some(result);
            if !failing.is_empty() {
                let seen_list: Vec<&String> = failing.iter().filter(|(_, seen)| *seen).map(|(check, _)| check).collect();
                let unseen_list: Vec<&String> = failing.iter().filter(|(_, seen)| !*seen).map(|(check, _)| check).collect();
                if !seen_list.is_empty() {
                    item.other.insert("already_failing".to_string(), json!(seen_list));
                }
                if !unseen_list.is_empty() {
                    item.other.insert("approved_failing".to_string(), json!(unseen_list));
                }
                let seen: Vec<&str> = failing.iter().filter(|(_, seen)| *seen).map(|(check, _)| check.as_str()).collect();
                let unseen: Vec<&str> = failing.iter().filter(|(_, seen)| !*seen).map(|(check, _)| check.as_str()).collect();
                if !seen.is_empty() {
                    outcome.push_str(&format!(", finished, with a test that was already failing: {}", seen.join("; ")));
                }
                if !unseen.is_empty() {
                    outcome.push_str(&format!(", finished, with a failed check that the person approved: {}", unseen.join("; ")));
                }
            }
        }
        Some(item) => outcome = format!("item stays {}", shown(&item.status.as_ref().map(name))),
        None => {}
    }
    let mut added = String::new();
    if is_active {
        add_fixes(&mut backlog, &id, &failing, &mut added);
    }
    if !left.is_empty() {
        let _ = writeln!(left, "  It has landed, but does not count as finished: what depends on {id} waits. When the person sees that a line holds: \
                                lbo.sh decide --by person <its id> \"<question>\" \"APPROVE\" \"<why>\". What has to be built: a new requirement with \"completes\": \"{id}\"");
    } else if is_active && let Some(other) = backlog.complete_predecessor(&id) {
        let _ = writeln!(left, "  {other} is DONE now: {id} completes it");
    }
    let count = board.tasks.len();
    board.tasks.clear();
    let mut status = LoopStatus::Done;
    if board.run.autonomy.as_deref() == Some("decide") {
        let requests = requests_to_add(folders, &backlog)?;
        let decisions = decisions::all(folders)?;
        if backlog.items.iter().any(|item| is_startable(&backlog, &decisions, item)) || !requests.is_empty() || args.option("not-run").is_some() {
            status = LoopStatus::Run;
        }
        let with = |status: ItemStatus| -> Vec<&str> { backlog.items.iter().filter(|item| item.status.as_ref() == Some(&status)).map(|item| item.id.as_str()).collect() };
        let unproven = backlog.items.iter().filter(|item| backlog.can_start(item) && !item.has_proof()).map(|item| item.id.as_str()).collect();
        let notes = [("parked", with(ItemStatus::Parked)), ("partial", with(ItemStatus::Partial)), ("cannot start, no checks and no acceptance list", unproven)];
        let mut notes: Vec<String> = notes.iter().filter(|(_, ids)| !ids.is_empty()).map(|(what, ids)| format!("{what}: {}", ids.join(" "))).collect();
        notes.extend(args.option("not-passed").map(|checks| format!("deferred, not passed: {checks}")));
        if !board.is_halted() {
            board.run.note = Some(notes.join("; "));
        }
    }
    if board.is_halted() {
        status = LoopStatus::Halt; // said while this was being finished: closing it does not start the next one
    }
    let _ = writeln!(out, "closed {id}: {count} tasks archived, {outcome}, loop {}", name(&status));
    out.push_str(&left);
    out.push_str(&added);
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

/// The acceptance lines that nothing proves. lbo.sh says in `--met` which ones have a check that passed on what landed
/// ("1 3"); the others need the person's own yes, given since this build began.
fn missing_lines(folders: &Folders, args: &Args, board: &Board, item: &Item) -> Result<Vec<Missing>, Failure> {
    let met: Vec<usize> = args.option("met").unwrap_or_default().split(' ').filter_map(|n| n.parse().ok()).collect();
    let decisions = decisions::all(folders)?;
    let began = amount(&board.feature.started_at).unwrap_or(0.0);
    // A yes belongs to the text the person said it to. The number of a line changes when the list does.
    let of_lines = format!("{}-line-", item.id);
    let is_confirmed = |line: &model::AcceptLine| {
        let criterion = json!(line);
        let about = |said: &&Decision| said.id.as_deref().is_some_and(|id| id.starts_with(&of_lines)) && said.other.get("line").and_then(Value::as_str) == Some(line.text.as_str())
            && said.other.get("criterion").is_none_or(|known| known == &criterion);
        decisions.iter().rev().find(about).is_some_and(|yes| yes.is_by_person() && yes.is_yes() && amount(&yes.at).unwrap_or(0.0) >= began)
    };
    let mut missing = Vec::new();
    for (at, line) in item.accept_lines().into_iter().enumerate() {
        let id = format!("{}-line-{}", item.id, at + 1);
        if met.contains(&(at + 1)) || (matches!(line.proof.as_deref(), None | Some("person")) && is_confirmed(&line)) {
            continue;
        }
        let why = match line.proof.as_deref() {
            None => "it names no proof".to_string(),
            Some("person") => "the person has not confirmed it".to_string(),
            Some(check) => format!("not passed on what landed: {check}"),
        };
        missing.push(Missing { id, text: line.text, why: Some(why), deferred: None });
    }
    Ok(missing)
}

/// One backlog item to fix each failed check that landed, unless one that is not finished is there already.
fn add_fixes(backlog: &mut Backlog, id: &str, failing: &[(String, bool)], out: &mut String) {
    for (check, seen) in failing {
        let known = backlog.items.iter().any(|item| !item.is_done() && item.other.get("fixes_check").and_then(Value::as_str) == Some(check.as_str()));
        if known {
            continue;
        }
        let number = (1..).find(|n| backlog.item(&format!("{id}-fix{n}")).is_none()).unwrap_or(1);
        let new = json!({"id": format!("{id}-fix{number}"), "title": if *seen { format!("Fix the check that was already failing: {check}") } else { format!("Fix the failed check that landed with the person's yes: {check}") }, "status": "PENDING",
            "kind": "behavior", "checks": [check], "fixes_check": check, "found_in": id});
        if let Ok(item) = serde_json::from_value::<Item>(new) {
            let _ = writeln!(out, "  added {}: {}", item.id, shown(&item.title));
            backlog.items.push(item);
        }
    }
}

/// Whether an item becomes PARKED when it is set aside. One that was replaced, removed, rolled back or needs an update
/// keeps that status, and only the board is freed.
fn becomes_parked(item: &Item) -> Result<bool, Failure> {
    let id = &item.id;
    match item.status {
        Some(ItemStatus::Done | ItemStatus::Partial) => refuse(format!("{id} is {}, so there is nothing to park", shown(&item.status.as_ref().map(name)))),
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
    if !board.is_halted() {
        board.run.status = Some(LoopStatus::Run);
        board.run.wait_until = None;
        board.run.note = Some(format!("parked {id}: {reason}"));
    }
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

pub fn rolled_back(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let [id] = args.words.as_slice() else { return refuse("rolled-back needs a requirement") };
    let store = Store::open(folders)?;
    let mut backlog: Backlog = model::read(&folders.backlog())?;
    if let Some(item) = backlog.item_mut(id) {
        item.status = Some(ItemStatus::RolledBack);
        item.rolled_back_at = Some(number(Seconds::now().0.floor()));
        item.missing.clear();
        item.completed_by = None;
    }
    // What it had completed lacks the same things again.
    for item in backlog.items.iter_mut().filter(|item| item.completed_by.as_ref() == Some(id)) {
        item.completed_by = None;
        if item.is_done() && !item.missing.is_empty() {
            item.status = Some(ItemStatus::Partial);
            let _ = writeln!(out, "{} is PARTIAL again: {id} had completed it", item.id);
        }
    }
    store.save(Change::default().json(folders.backlog(), &backlog)?)
}
