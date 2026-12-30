//! `lbo.sh report`: finished requirements side by side, and what an unattended run leaves for the person.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use serde_json::Value;

use crate::Failure;
use crate::model::{self, Backlog, Decision, Item, text};

pub fn run(state: &Path, home: &Path, out: &mut String) -> Result<ExitCode, Failure> {
    let path = state.join("backlog.json");
    if !path.is_file() {
        return Err(Failure::new(1, "no backlog yet"));
    }
    show_row(&["id", "method", "quota%", "tasks", "retries", "blocked", "fix-rounds", "stops", "sessions"], out);
    let backlog: Backlog = model::read(&path)?;
    show_items(&backlog, out);

    let decisions = state.join("decisions.jsonl");
    if decisions.is_file() {
        show_decisions(&model::read_lines(&decisions)?, out);
    }

    let proposals = home.join("skill-proposals.md");
    let Ok(content) = fs::read(&proposals) else {
        // The shell version ends with exit code 1 when there are no proposals; kept so both behave the same.
        return Ok(ExitCode::from(1));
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
    let with_status = |status: &'static str| backlog.items.iter().filter(move |item| item.status == status);
    for item in with_status("DONE") {
        show_finished(item, out);
    }
    for item in with_status("PARKED") {
        let reason = item.parked.get("reason").map_or("null".to_string(), text);
        let _ = writeln!(out, "parked   {}: {reason}", text(&item.id));
    }
    for item in with_status("ROLLED_BACK") {
        let _ = writeln!(out, "rolled back  {}", text(&item.id));
    }
    let checkpoints: Vec<String> =
        with_status("DONE").filter(|item| !item.checkpoint.is_null()).map(|item| text(&item.id)).collect();
    if !checkpoints.is_empty() {
        let _ = writeln!(out, "checkpoints (lbo.sh rollback <id>): {}", checkpoints.join(" "));
    }
}

fn show_finished(item: &Item, out: &mut String) {
    let method = if item.method.is_null() { "skill".to_string() } else { text(&item.method) };
    let result = |name: &str| match item.result.get(name) {
        None | Some(Value::Null) => "-".to_string(),
        Some(value) => text(value),
    };
    show_row(
        &[
            &text(&item.id),
            &method,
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
    let taken = decisions.iter().filter(|decision| decision.by != "person").count();
    let limited = decisions.iter().filter(|decision| decision.limit != "none").count();
    // A question waits until a later record with the same id answers it, so only the last record of each id counts.
    let latest: BTreeMap<String, &Decision> =
        decisions.iter().map(|decision| (decision.id.to_string(), decision)).collect();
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
