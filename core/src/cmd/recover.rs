//! `lbo recover [--check]`: running work whose session has ended, or that shows no activity past
//! iteration_timeout_min, goes back on the board. What left commits, changed files or a handoff becomes PAUSED.

use std::process::ExitCode;

use serde_json::{Value, json};

use crate::context::{Ctx, Project};
use crate::folders::Folders;
use crate::model::{self, text};
use crate::out::Out;
use crate::{Failure, front, git, owner, stale};

struct Work {
    step: bool,
    id: String,
    role: String,
    worktree: String,
    started: String,
    owner: String,
}

/// jq's `//`.
fn given(value: Option<&Value>) -> Option<&Value> {
    value.filter(|value| !matches!(value, Value::Null | Value::Bool(false)))
}

fn field(row: &Value, name: &str) -> String {
    row.get(name).map_or_else(|| "null".to_string(), text)
}

fn running(board: &Value) -> Vec<Work> {
    let rows = |name: &str| board.get(name).and_then(Value::as_array).into_iter().flatten();
    let or = |row: &Value, name: &str, other: String| given(row.get(name)).map_or(other, text);
    let tasks = rows("tasks").filter(|task| task.get("status").and_then(Value::as_str) == Some("IN_PROGRESS")).map(|task| Work {
        step: false,
        id: field(task, "id"),
        role: String::new(),
        worktree: or(task, "wt", field(task, "id")),
        started: or(task, "started_at", "0".to_string()),
        owner: or(task, "owner", String::new()),
    });
    let steps = rows("steps").map(|step| Work {
        step: true,
        id: field(step, "id"),
        role: field(step, "role"),
        worktree: if field(step, "id") == "full" { "../full" } else { "_int" }.to_string(),
        started: field(step, "started_at"),
        owner: or(step, "owner", String::new()),
    });
    tasks.chain(steps).collect()
}

fn has_handoff(project: &Project, id: &str) -> Result<bool, Failure> {
    let board: Value = model::read(&project.board())?;
    let mut tasks = board.get("tasks").and_then(Value::as_array).into_iter().flatten();
    Ok(tasks.any(|task| task.get("id").and_then(Value::as_str) == Some(id) && task.get("handoff").is_some_and(|handoff| !handoff.is_null())))
}

/// `"$0" <command> ... >/dev/null`
fn quietly(ctx: &Ctx, command: &str, words: &[&str]) -> Result<(), Failure> {
    let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
    let code = super::run(ctx, command, &words, &mut Out::collect())?;
    if code == ExitCode::SUCCESS { Ok(()) } else { Err(Failure::silent(1)) }
}

fn indented(text: &str, out: &mut Out) {
    for line in text.split('\n') {
        out.raw(format!("  {line}\n"));
    }
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let config = ctx.config()?;
    let project = ctx.project()?;
    let limit = given(config.get("iteration_timeout_min")).map_or_else(|| "90".to_string(), text);
    let only_check = args.first().is_some_and(|word| word == "--check");
    let folders = Folders { home: ctx.home.clone(), project: project.state.clone(), lane: project.state.clone(), root: project.root.clone() };
    let mut seen = String::new();
    let _ = stale::run(&folders, Some(&limit), &mut seen);
    let board: Value = model::read(&project.board()).unwrap_or_else(|failure| {
        let _ = front::complain(&failure);
        Value::Null
    });
    let mut found = 0;
    for work in running(&board) {
        let Work { step, id, role, worktree, started, owner: owned_by } = &work;
        let label = if *step { format!("{id}/{role}") } else { id.clone() };
        let why = if owner::owner_gone(owned_by) {
            "its session ended".to_string()
        } else if seen.lines().any(|line| line.starts_with(&format!("STALE {label}:"))) {
            format!("no activity for {limit}m")
        } else {
            continue;
        };
        found += 1;
        if only_check {
            out.say(format!("ORPHAN {label}: {why}; run: lbo recover"));
            continue;
        }
        if *step {
            quietly(ctx, "finish", &[id, role, "READY"])?;
            out.say(format!("recovered {label} ({why}): READY, dispatch it again"));
            continue;
        }
        let folder = project.state.join("wt").join(worktree);
        let since = format!("--since=@{started}");
        let log = git::command(&folder, &["log", &since, "--format=%h %s"]).stderr(std::process::Stdio::null()).output();
        let log = log.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned()).unwrap_or_default();
        let commits = log.lines().take(5).collect::<Vec<_>>().join("\n");
        // Files it changed and did not commit are only in the worktree: say so, or the next agent starts as if they were not there.
        let status = git::command(&folder, &["status", "--porcelain"]).stderr(std::process::Stdio::null()).output();
        let status = status.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned()).unwrap_or_default();
        let changed = status.lines().take(20).map(|line| line.get(3..).unwrap_or_default()).collect::<Vec<_>>().join("\n");
        let changed = changed.trim_end_matches('\n');
        let files: Vec<&str> = if changed.is_empty() { Vec::new() } else { changed.split('\n').collect() };
        if commits.is_empty() && !changed.is_empty() && !has_handoff(&project, id)? {
            let handoff = json!({
                "done": [],
                "files": files,
                "next": "Its session ended before it committed. These files in the worktree have its uncommitted changes: read them first (git diff), keep what is right and go on from there.",
                "notes": [format!("recovered: {why}")],
            });
            quietly(ctx, "handoff", &[id, &handoff.to_string()])?;
            quietly(ctx, "finish", &[id, "PAUSED"])?;
            out.say(format!("recovered {label} ({why}): PAUSED; its uncommitted changes are in the worktree:"));
            indented(changed, out);
        } else if !commits.is_empty() || has_handoff(&project, id)? {
            if !commits.is_empty() && !has_handoff(&project, id)? {
                let mut notes = vec![format!("recovered: {why}")];
                if !changed.is_empty() {
                    notes.push("files: changed in the worktree and not committed".to_string());
                }
                let handoff = json!({
                    "done": commits.split('\n').collect::<Vec<_>>(),
                    "next": "Its session ended before the result was recorded. Check these commits against done_when and run the task check once: finish DONE if it holds, otherwise continue from them.",
                    "files": files,
                    "notes": notes,
                });
                quietly(ctx, "handoff", &[id, &handoff.to_string()])?;
            }
            quietly(ctx, "finish", &[id, "PAUSED"])?;
            out.say(format!("recovered {label} ({why}): PAUSED; it left work to verify, not redo:"));
            indented(if commits.is_empty() { "  (its handoff)" } else { &commits }, out);
        } else {
            quietly(ctx, "finish", &[id, "READY"])?;
            out.say(format!("recovered {label} ({why}): READY (no commits, no handoff)"));
        }
    }
    if found == 0 {
        out.say("ok: no orphaned work");
    }
    Ok(ExitCode::SUCCESS)
}
