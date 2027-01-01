//! What `doctor` shows that belongs to other parts of the port. TO WIRE when they are merged: replace each body by a
//! call to the owner's function. As they are, `doctor` says nothing about graphs, unfinished or undone landings and
//! agent files in a clean repository.

use crate::context::Project;

/// `graph_state "$r" "$(graph_dir)"`: "missing", "stale" or "fresh" (the graph commands' part).
pub fn graph_state(_project: &Project) -> &'static str {
    "missing"
}

/// `hook_on "$r"` (the graph commands' part).
pub fn hook_on(_project: &Project) -> bool {
    false
}

/// `landed_note <id>`: the UNFINISHED line, without its line end (the landing part).
pub fn landed_note(_project: &Project, _id: &str) -> Option<String> {
    None
}

/// `undo_commit before after branch` (the landing part).
pub fn undo_commit(_project: &Project, _before: &str, _after: &str, _branch: &str) -> Option<String> {
    None
}

/// `traces before after from to` (the landing part). True keeps `doctor` from reporting what it cannot tell.
pub fn traces(_project: &Project, _before: &str, _after: &str, _from: &str, _to: &str) -> bool {
    true
}

/// `agent_note`: the warning line, without its line end (the landing part).
pub fn agent_note(_project: &Project) -> Option<String> {
    None
}
