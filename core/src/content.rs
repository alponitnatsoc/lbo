//! What a check in a folder tests, and which files of a requirement are not committed there (`content`, `loose`,
//! `writes_of`, `docs_paths`, `in_paths` of lbo.sh). `exec` records both; `land` compares with them.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::Value;

use crate::context::Project;
use crate::model::{self, text};
use crate::{git, sys};

/// Does the file match one of the patterns, one per line?
pub fn in_paths(file: &[u8], patterns: &str) -> bool {
    patterns.split('\n').any(|pattern| sys::pattern_matches(pattern.as_bytes(), file))
}

/// Jq's `.docs // empty`, each value of a list.
pub fn docs_paths(backlog: &Value) -> Vec<String> {
    match backlog.get("docs") {
        None | Some(Value::Null | Value::Bool(false)) => Vec::new(),
        Some(Value::Array(docs)) => docs.iter().map(text).collect(),
        Some(doc) => vec![text(doc)],
    }
}

/// What the whole requirement may write: what it declares, else what its tasks may.
pub fn writes_of(board: &Value) -> Vec<String> {
    let listed = |of: &Value| of.get("writes").and_then(Value::as_array).into_iter().flatten().map(text).collect::<Vec<_>>();
    let declared = board.get("feature").map(listed).unwrap_or_default();
    if !declared.is_empty() {
        return declared;
    }
    board.get("tasks").and_then(Value::as_array).into_iter().flatten().flat_map(listed).collect()
}

/// The allowed paths of the whole requirement and the project's document paths, one per line.
pub fn patterns(project: &Project) -> String {
    let mut all = writes_of(&model::read(&project.board()).unwrap_or_default());
    all.extend(docs_paths(&model::read(&project.state.join("backlog.json")).unwrap_or_default()));
    all.join("\n")
}

fn top_of(folder: &Path) -> Option<PathBuf> {
    git::read(folder, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)
}

/// What git printed, as it is, also when it failed.
fn listed(folder: &Path, args: &[&str]) -> Vec<u8> {
    git::command(folder, args).stdin(Stdio::null()).stderr(Stdio::null()).output().map(|o| o.stdout).unwrap_or_default()
}

fn names(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|byte| *byte == 0).filter(|name| !name.is_empty())
}

/// The git tree of what a check in this folder tests: the commit, unsaved changes, and new files that may be committed.
/// Empty when git cannot tell.
pub fn content(project: &Project, folder: &Path) -> String {
    let Some(top) = top_of(folder) else { return String::new() };
    let patterns = patterns(project);
    let others = listed(&top, &["ls-files", "-z", "--others", "--exclude-standard"]);
    let new: Vec<&[u8]> = names(&others).filter(|file| in_paths(file, &patterns)).collect();
    let Some(changed) = git::read(&top, &["--no-optional-locks", "status", "--porcelain", "--untracked-files=no"]) else {
        return String::new();
    };
    if new.is_empty() && changed.is_empty() {
        return git::read(&top, &["rev-parse", "-q", "--verify", "HEAD^{tree}"]).unwrap_or_default();
    }
    // Never the real index.
    let index = project.state.join(format!("logs/.index.{}", std::process::id()));
    if let Some(real) = git::read(&top, &["rev-parse", "--path-format=absolute", "--git-path", "index"]) {
        let _ = fs::copy(real, &index);
    }
    // The tree of a clone that lbo made is saved in the project, where it is compared later.
    let in_clone = crate::one_worktree::is_clone(&top) && top.parent().is_some_and(|parent| fs::canonicalize(&project.state).is_ok_and(|state| state == parent));
    let objects = if in_clone { git::git_folder(&project.root).map(|(_, common)| common.join("objects")) } else { None };
    let tree = tree_with(&top, &index, &new, objects.as_deref()).unwrap_or_default();
    let _ = fs::remove_file(&index);
    tree
}

/// None when git cannot save the files (a sandbox keeps .git read-only): the index would still have the old content.
fn tree_with(top: &Path, index: &Path, new: &[&[u8]], objects: Option<&Path>) -> Option<String> {
    let quiet = |args: &[&str]| {
        let mut command = git::command(top, args);
        command.env("GIT_INDEX_FILE", index).stderr(Stdio::null());
        if let Some(objects) = objects {
            command.env("GIT_OBJECT_DIRECTORY", objects).env("GIT_ALTERNATE_OBJECT_DIRECTORIES", top.join(".git/objects"));
        }
        command
    };
    if !quiet(&["add", "-u"]).stdin(Stdio::null()).status().ok()?.success() {
        return None;
    }
    if !new.is_empty() {
        let mut add = quiet(&["--literal-pathspecs", "add", "--pathspec-from-file=-", "--pathspec-file-nul"]);
        let mut child = add.stdin(Stdio::piped()).spawn().ok()?;
        let mut list = new.join(&0);
        list.push(0);
        let sent = child.stdin.take().map(|mut input| input.write_all(&list));
        if !child.wait().ok()?.success() || !matches!(sent, Some(Ok(()))) {
            return None;
        }
    }
    crate::process::read(quiet(&["write-tree"]).env("GIT_INDEX_FILE", index))
}

/// The files in the allowed paths that are changed or new in this folder and not committed; a line end in a name is `?`.
pub fn loose(project: &Project, folder: &Path) -> Vec<OsString> {
    let Some(top) = top_of(folder) else { return Vec::new() };
    let patterns = patterns(project);
    let modules = if crate::git::in_desk(&top) { "--ignore-submodules=dirty" } else { "--ignore-submodules=untracked" };
    let mut list = listed(&top, &["--no-optional-locks", "diff", "--name-only", "--no-renames", modules, "-z", "HEAD"]);
    list.extend(listed(&top, &["ls-files", "-z", "--others", "--exclude-standard"]));
    let mine = names(&list).filter(|file| in_paths(file, &patterns));
    mine.map(|file| OsString::from_vec(file.iter().map(|&b| if b == b'\n' { b'?' } else { b }).collect())).collect()
}
