//! The `ORPHAN` lines of `recover --check`, which `status` and `dash` show: running tasks and steps whose session has
//! ended, or that show no activity for `iteration_timeout_min`.
#![allow(dead_code)] // until the port is complete

use crate::context::{Ctx, Project};
use crate::folders::Folders;
use crate::model::{self, Board, text};
use crate::{Failure, owner, stale};

/// Each line ends with a line end; empty when no work is orphaned.
pub fn lines(ctx: &Ctx, project: &Project) -> Result<String, Failure> {
    let config = ctx.config()?;
    let limit = config.get("iteration_timeout_min").filter(|v| !v.is_null()).map_or_else(|| "90".to_string(), text);
    let folders = Folders { home: ctx.home.clone(), project: project.state.clone(), lane: project.state.clone(), root: project.root.clone() };
    let mut seen = String::new();
    let _ = stale::run(&folders, Some(&limit), &mut seen); // a limit it refuses finds nothing stale
    let board: Board = model::read(&project.board())?;
    let tasks = board.tasks.iter().filter(|task| task.is_running()).map(|task| (task.id.clone(), task.owner.clone()));
    let steps = board.steps.iter().map(|step| (format!("{}/{}", step.id, step.role), step.owner.clone()));
    let mut lines = String::new();
    for (label, owned_by) in tasks.chain(steps) {
        let quiet = format!("STALE {label}:");
        let why = if owner::owner_gone(owned_by.as_deref().unwrap_or_default()) {
            "its session ended".to_string()
        } else if seen.lines().any(|line| line.starts_with(&quiet)) {
            format!("no activity for {limit}m")
        } else {
            continue;
        };
        lines.push_str(&format!("ORPHAN {label}: {why}; run: lbo recover\n"));
    }
    Ok(lines)
}
