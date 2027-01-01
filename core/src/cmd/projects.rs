//! `lbo projects`: every project that lbo has state for, in a few words each.

use std::fs;
use std::process::ExitCode;

use serde_json::Value;

use crate::context::Ctx;
use crate::landing::{array, field, plain};
use crate::out::Out;
use crate::{Failure, model};

/// A file of a project; null, with a message, when it cannot be read.
fn read(file: &std::path::Path) -> Option<Value> {
    model::read(file).map_err(|failure| eprintln!("{}", failure.message)).ok()
}

fn board_line(board: &Value) -> String {
    let at = |group: &str, name: &str| plain(board.get(group).and_then(|group| group.get(name)).unwrap_or(&Value::Null));
    let feature = at("feature", "id");
    let feature = if feature.is_empty() { "none".to_string() } else { feature };
    format!("loop={} feature={feature} gate={} active-tasks={}", at("loop", "status"), at("feature", "gate"), array(board, "tasks").len())
}

fn backlog_line(backlog: &Value) -> String {
    let count = |status: &str| array(backlog, "items").iter().filter(|item| field(item, "status") == status).count();
    let partial = count("PARTIAL");
    let partial = if partial > 0 { format!(", {partial} partial") } else { String::new() };
    format!("{} pending, {} done{partial}", count("PENDING"), count("DONE"))
}

pub fn run(ctx: &Ctx, _args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    ctx.ensure_home()?;
    let found = fs::read_dir(ctx.home.join("projects")).into_iter().flatten().flatten();
    let mut folders: Vec<_> = found.filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b".")).map(|entry| entry.path()).collect();
    folders.sort();
    for folder in folders.iter().filter(|folder| folder.join("board.json").is_file()) {
        let root = read(&folder.join("repo.json")).map(|repo| plain(repo.get("root").unwrap_or(&Value::Null))).unwrap_or_default();
        let board = read(&folder.join("board.json")).map(|board| board_line(&board)).unwrap_or_default();
        out.raw(format!("{root}\n  {board}"));
        let backlog = folder.join("backlog.json");
        if backlog.is_file() {
            out.raw(format!("  backlog: {}", read(&backlog).map(|backlog| backlog_line(&backlog)).unwrap_or_default()));
        }
        out.raw("\n");
    }
    Ok(ExitCode::SUCCESS)
}
