//! `lbo.sh report`: finished requirements side by side, and what an unattended run leaves for the person.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::process::ExitCode;

use serde_json::Value;

use crate::{Failure, looks};
use crate::cmd::review;
use crate::folders::Folders;
use crate::landing::{field, strings};
use crate::status::{in_your_name, show_missing};
use crate::model::{self, Backlog, Decision, Item, ItemStatus, shown, text};

pub fn run(folders: &Folders, out: &mut String) -> Result<ExitCode, Failure> {
    let path = folders.backlog();
    if !path.is_file() {
        return Err(Failure::new(1, "no backlog yet"));
    }
    show_row(&["id", "method", "quota%", "tasks", "retries", "blocked", "fix-rounds", "stops", "sessions"], out);
    let backlog: Backlog = model::read(&path)?;
    show_items(&backlog, out);
    show_outside(&backlog, folders, out);

    let decisions = folders.decisions();
    if decisions.is_file() {
        show_decisions(&model::read_lines(&decisions)?, out);
        let critical = review::critical(&folders.project, &folders.root)?;
        if !critical.is_empty() {
            let _ = writeln!(out, "approved for you, please confirm: {}   (lbo.sh review)", critical.join(" "));
        }
        let all: Vec<Decision> = model::read_lines(&decisions)?;
        let same = all.iter().filter(|one| looks::is_by_judge(one) && one.other.get("same_provider") == Some(&Value::Bool(true))).count();
        if same > 0 {
            let _ = writeln!(out, "  {same} second look(s) came from the same provider as the work, as no other could work then");
        }
    }

    let proposals = folders.home.join("skill-proposals.md");
    let Ok(content) = fs::read(&proposals) else {
        return Ok(ExitCode::SUCCESS);
    };
    let count = content.split(|byte| *byte == b'\n').filter(|line| line.starts_with(b"## ")).count();
    let _ = writeln!(out, "skill proposals waiting for review: {count}  ({})", proposals.display());
    Ok(ExitCode::SUCCESS)
}

fn show_row(cells: &[&str; 9], out: &mut String) {
    let [id, method, quota, tasks, retries, blocked, fix_rounds, stops, sessions] = cells;
    let _ = writeln!(
        out,
        "{id:<8} {method:<7} {quota:>7} {tasks:>6} {retries:>8} {blocked:>8} {fix_rounds:>10} {stops:>6} {sessions:>9}"
    );
}

fn show_items(backlog: &Backlog, out: &mut String) {
    let with_status = |status: ItemStatus| backlog.items.iter().filter(move |item| item.status.as_ref() == Some(&status));
    for item in with_status(ItemStatus::Done).chain(with_status(ItemStatus::Partial)) {
        show_finished(item, out);
    }
    for item in with_status(ItemStatus::Done).chain(with_status(ItemStatus::Partial)) {
        let checks: Vec<&str> = item.other.get("already_failing").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let how = if item.status == Some(ItemStatus::Done) { "finished" } else { "landed" };
        if !checks.is_empty() {
            let _ = writeln!(out, "failing  {}: {how}, with a test that was already failing: {}", item.id, checks.join("; "));
        }
    }
    for item in with_status(ItemStatus::Done).chain(with_status(ItemStatus::Partial)) {
        let works: Vec<&str> = item.other.get("already_worked").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        if !works.is_empty() {
            let _ = writeln!(out, "worked already  {}: before it was built, this was so: {}", item.id, works.join("; "));
        }
    }
    for item in with_status(ItemStatus::Partial) {
        let _ = writeln!(out, "partial  {}: landed, not finished", item.id);
        show_missing(item, out);
    }
    for item in backlog.items.iter().filter(|item| item.delegated.is_some()) {
        let _ = writeln!(out, "delegated  {}{}", item.id, in_your_name(item));
    }
    for item in with_status(ItemStatus::Parked) {
        let reason = shown(&item.parked.as_ref().and_then(|parked| parked.reason.as_ref()));
        let _ = writeln!(out, "parked   {}: {reason}", item.id);
    }
    for item in with_status(ItemStatus::RolledBack) {
        let _ = writeln!(out, "rolled back  {}", item.id);
    }
    let checkpoints: Vec<String> =
        backlog.items.iter().filter(|item| item.has_landed()).filter(|item| item.checkpoint.is_some()).map(|item| item.id.clone()).collect();
    if !checkpoints.is_empty() {
        let _ = writeln!(out, "checkpoints (lbo.sh rollback <id>): {}", checkpoints.join(" "));
    }
}

/// Landings of lbo-loop that relied on a check outside the sandbox, from its own records.
fn show_outside(backlog: &Backlog, folders: &Folders, out: &mut String) {
    let landings = crate::proof::records_in(&crate::desk::folder_of(&folders.home, &folders.project).join("landings.jsonl"));
    for item in backlog.items.iter().filter(|item| item.has_landed()) {
        let last = landings.iter().rfind(|line| field(line, "req") == item.id).filter(|line| field(line, "state") == "landed");
        let checks = last.map(|line| strings(line, "outside")).unwrap_or_default();
        if !checks.is_empty() {
            let _ = writeln!(out, "outside the sandbox  {}: it landed on a check that you approved for that: {}", item.id, checks.join("; "));
        }
    }
}

fn show_finished(item: &Item, out: &mut String) {
    let method = item.method.as_deref().unwrap_or("skill");
    let result = |name: &str| match item.result.as_ref().and_then(|result| result.get(name)) {
        None | Some(Value::Null) => "-".to_string(),
        Some(value) => text(value),
    };
    show_row(
        &[
            &item.id,
            method,
            &result("quota_pct"),
            &result("tasks"),
            &result("retries"),
            &result("blocked"),
            &result("fix_rounds"),
            &result("human_stops"),
            &result("sessions"),
        ],
        out,
    );
}

fn show_decisions(decisions: &[Decision], out: &mut String) {
    // A question is not decided yet, and a second look only agrees or not with what the Decider decided.
    let taken = decisions.iter().filter(|decision| !decision.is_by_person() && !decision.waits_for_person() && !looks::is_by_judge(decision)).count();
    let limited = decisions.iter().filter(|decision| decision.limit.as_deref() != Some("none")).count();
    // A question waits until a later record with the same id answers it, so only the last record of each id counts.
    let latest: BTreeMap<&Option<String>, &Decision> =
        decisions.iter().map(|decision| (&decision.id, decision)).collect();
    let waiting = latest.values().filter(|decision| decision.waits_for_person()).count();
    let _ = writeln!(
        out,
        "decisions: {taken} taken for you, {limited} stopped at a hard limit, {waiting} waiting for you"
    );
    let _ = writeln!(
        out,
        "  read them: lbo.sh decisions   (open ones only: lbo.sh decisions open; one requirement: lbo.sh decisions <id>)"
    );
}
