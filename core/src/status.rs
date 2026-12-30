//! `lbo.sh status`: the board, work whose session ended, the backlog, and requests waiting to be added.

use std::fmt::Write;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use crate::Failure;
use crate::model::{self, Backlog, Board, text};
use crate::time::{Minutes, Seconds};

pub fn run(state: &Path, out: &mut String) -> Result<ExitCode, Failure> {
    let board: Board = model::read(&state.join("board.json"))?;
    show_board(&board, Seconds::now(), out);
    // lbo.sh finds orphaned work (`recover --check`) and passes its lines on.
    std::io::stdin()
        .read_to_string(out)
        .map_err(|e| Failure::new(1, format!("cannot read the orphaned work: {e}")))?;
    if let Some(backlog) = model::read_backlog(state)? {
        show_backlog(&backlog, out);
        show_requests(&waiting_requests(state, &backlog), out);
    }
    Ok(ExitCode::SUCCESS)
}

// Writing to a String cannot fail, so the results of writeln! are ignored here and in the other commands.
fn show_board(board: &Board, now: Seconds, out: &mut String) {
    let run = board.run.as_ref();
    let field = |value: Option<&serde_json::Value>| value.map_or("null".to_string(), text);
    let _ = writeln!(
        out,
        "loop: {} mode={} runtime={} account={}  {}",
        field(run.map(|r| &r.status)),
        field(run.map(|r| &r.mode)),
        field(run.map(|r| &r.runtime)),
        field(run.map(|r| &r.account)),
        field(run.map(|r| &r.note)),
    );
    let feature = board.feature.as_ref();
    let _ = writeln!(out, "feature: {} gate={}", field(feature.map(|f| &f.id)), field(feature.map(|f| &f.gate)));
    for task in &board.tasks {
        let running = match task.started() {
            Some(started) if task.is_running() => format!(" {}m", minutes(now, started)),
            _ => String::new(),
        };
        let _ = writeln!(
            out,
            "  {}  {}{running}  est {}%  {}",
            text(&task.id),
            text(&task.status),
            text(&task.est_pct),
            text(&task.title),
        );
    }
    for step in board.steps.iter().flatten() {
        let running = minutes(now, step.started().unwrap_or(now));
        let _ = writeln!(
            out,
            "  {}/{}  IN_PROGRESS {running}m  est {}%  (role step)",
            text(&step.id),
            text(&step.role),
            text(&step.est_pct),
        );
    }
}

fn minutes(now: Seconds, started: Seconds) -> i64 {
    let Minutes(minutes) = now.since(started).whole_minutes();
    minutes
}

fn show_backlog(backlog: &Backlog, out: &mut String) {
    let count = |status: &str| backlog.items.iter().filter(|item| item.status == status).count();
    let _ = writeln!(out, "backlog: {} pending, {} done", count("PENDING"), count("DONE"));
    for item in backlog.items.iter().filter(|item| item.status != "DONE") {
        let _ = writeln!(out, "  {}  {}  {}", text(&item.id), text(&item.status), text(&item.title));
    }
}

/// Saved requests (drafts/<id>.request.md) with no backlog item yet. "map" is a request about the project map.
fn waiting_requests(state: &Path, backlog: &Backlog) -> Vec<String> {
    let Ok(entries) = fs::read_dir(state.join("drafts")) else { return Vec::new() };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".request.md").map(String::from))
        .filter(|id| !id.is_empty() && !id.starts_with('.') && id != "map")
        .filter(|id| !backlog.items.iter().any(|item| item.id == id.as_str()))
        .collect();
    ids.sort();
    ids
}

fn show_requests(ids: &[String], out: &mut String) {
    if !ids.is_empty() {
        let _ = writeln!(out, "requests waiting for add (not in the backlog yet): {}", ids.join(" "));
    }
}
