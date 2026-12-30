//! `lbo.sh status`: the board, work whose session ended, the backlog, and requests waiting to be added.

use std::fmt::Write;
use std::fs;
use std::io::Read;
use std::process::ExitCode;

use crate::Failure;
use crate::folders::Folders;
use crate::model::{Backlog, Board, ItemStatus, name, shown};
use crate::time::{Minutes, Seconds};

pub fn run(folders: &Folders, out: &mut String) -> Result<ExitCode, Failure> {
    let board: Board = Board::read(folders)?;
    show_board(&board, Seconds::now(), out);
    // lbo.sh finds orphaned work (`recover --check`) and passes its lines on.
    std::io::stdin()
        .read_to_string(out)
        .map_err(|e| Failure::new(1, format!("cannot read the orphaned work: {e}")))?;
    if let Some(backlog) = Backlog::read(folders)? {
        show_backlog(&backlog, out);
        show_requests(&waiting_requests(folders, &backlog), out);
    }
    Ok(ExitCode::SUCCESS)
}

// Writing to a String cannot fail, so the results of writeln! are ignored here and in the other commands.
fn show_board(board: &Board, now: Seconds, out: &mut String) {
    let run = &board.run;
    let _ = writeln!(
        out,
        "loop: {} mode={} runtime={}  {}",
        shown(&run.status.as_ref().map(name)),
        shown(&run.mode),
        shown(&run.runtime),
        shown(&run.note),
    );
    let feature = &board.feature;
    let _ = writeln!(out, "feature: {} gate={}", shown(&feature.id), shown(&feature.gate.as_ref().map(name)));
    for task in &board.tasks {
        let running = match task.started() {
            Some(started) if task.is_running() => format!(" {}m", minutes(now, started)),
            _ => String::new(),
        };
        let _ = writeln!(
            out,
            "  {}  {}{running}  est {}%  {}",
            task.id,
            name(&task.status),
            shown(&task.est_pct),
            shown(&task.title),
        );
    }
    for step in &board.steps {
        let running = minutes(now, step.started().unwrap_or(now));
        let _ = writeln!(
            out,
            "  {}/{}  IN_PROGRESS {running}m  est {}%  (role step)",
            step.id,
            step.role,
            shown(&step.est_pct),
        );
    }
}

fn minutes(now: Seconds, started: Seconds) -> i64 {
    let Minutes(minutes) = now.since(started).whole_minutes();
    minutes
}

fn show_backlog(backlog: &Backlog, out: &mut String) {
    let count = |status: ItemStatus| backlog.items.iter().filter(|item| item.status.as_ref() == Some(&status)).count();
    let _ = writeln!(out, "backlog: {} pending, {} done", count(ItemStatus::Pending), count(ItemStatus::Done));
    for item in backlog.items.iter().filter(|item| !item.is_done()) {
        let _ = writeln!(out, "  {}  {}  {}", item.id, shown(&item.status.as_ref().map(name)), shown(&item.title));
    }
}

/// Saved requests (drafts/<id>.request.md) with no backlog item yet. "map" is a request about the project map.
pub fn waiting_requests(folders: &Folders, backlog: &Backlog) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folders.project.join("drafts")) else { return Vec::new() };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".request.md").map(String::from))
        .filter(|id| !id.is_empty() && !id.starts_with('.') && id != "map")
        .filter(|id| !backlog.items.iter().any(|item| item.id == *id))
        .collect();
    ids.sort();
    ids
}

fn show_requests(ids: &[String], out: &mut String) {
    if !ids.is_empty() {
        let _ = writeln!(out, "requests waiting for add (not in the backlog yet): {}", ids.join(" "));
    }
}
