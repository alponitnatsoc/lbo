//! The code graph: `lbo graph`, `lbo g` and `lbo graph-int`. graphify is used in code-only mode only: `graphify
//! update` (AST, no model), its git hook (same code path), `graphify extract --code-only`, and read-only lookups.
#![allow(dead_code)] // until the port is complete

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::Value;

use crate::context::{Ctx, Project, make_folder};
use crate::out::Out;
use crate::time::Seconds;
use crate::{Failure, git, process};

pub const GRAPHIFY_FIX: &str = "uv tool install graphifyy   (optional)";

const HOOK_ON: &str = "post-commit: installed";

const LOOKUPS: [&str; 12] = [
    "def", "callers", "callees", "chain", "importers", "tests", "outline", "affected", "query", "path", "explain", "god-nodes",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GraphState {
    Missing,
    Stale,
    Fresh,
}

impl GraphState {
    pub fn as_str(self) -> &'static str {
        match self {
            GraphState::Missing => "missing",
            GraphState::Stale => "stale",
            GraphState::Fresh => "fresh",
        }
    }
}

/// `lbo graph [status|update|hook]`.
pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let root = &project.root;
    let installed = || process::which("graphify").is_some();
    let required = || match installed() {
        true => Ok(()),
        false => Err(Failure::new(1, format!("graphify is not installed. Install it: {GRAPHIFY_FIX}"))),
    };
    match args.first().map(String::as_str).filter(|word| !word.is_empty()).unwrap_or("status") {
        "status" => {
            if !installed() {
                out.say(format!("graphify: not installed.  Install: {GRAPHIFY_FIX}"));
                return Ok(ExitCode::from(1));
            }
            let folder = graph_dir(&project);
            let state = graph_state(root, &folder);
            let hook = hook_on(root);
            out.say(format!("graph: {}   hook: {}   ({}/graph.json)", state.as_str(), if hook { "yes" } else { "no" }, folder.display()));
            if state != GraphState::Fresh {
                out.say("  update it: lbo graph update   (code only, no model; lookups also do it when it is stale)");
            }
            if !hook {
                out.say("  keep it fresh on every commit: lbo graph hook");
            }
            Ok(ExitCode::from(u8::from(state != GraphState::Fresh)))
        }
        "update" => {
            required()?;
            match graph_update(&project, false)? {
                0 => {}
                code => return Err(Failure::silent(u8::try_from(code).unwrap_or(1))),
            }
            out.say(format!("graph: {}", graph_state(root, &graph_dir(&project)).as_str()));
            Ok(ExitCode::SUCCESS)
        }
        "hook" => {
            required()?;
            if hook_on(root) {
                out.say("hook: already installed");
            } else {
                hook_install(root, out)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(Failure::new(1, "usage: lbo graph [status|update|hook]")),
    }
}

/// `lbo g <graphify args>`: a read-only lookup in the local graph, refreshed first when it is stale.
pub fn lookup(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let combined = project.state.join("graph-int/graphify-out/graph.json");
    let mut graph = combined.clone();
    if !graph.is_file() {
        graph = graph_dir(&project).join("graph.json");
    }
    if !graph.is_file() {
        return Err(Failure::new(1, "no graph yet; run: lbo graph update or use normal search"));
    }
    let folder = graph.parent().map(Path::to_path_buf).unwrap_or_default();
    if graph != combined && graph_state(&project.root, &folder) == GraphState::Stale {
        let fresh = project.state.join("graph/graphify-out/graph.json");
        if graph_update(&project, true).is_ok_and(|code| code == 0) && fresh.is_file() {
            graph = fresh;
        } else {
            eprintln!("lbo: graph refresh failed; use targeted search for current results");
        }
    }
    // Read-only lookups on the local graph; nothing here can call a model.
    let verb = args.first().map(String::as_str).unwrap_or_default();
    if !LOOKUPS.contains(&verb) && verb != "cycles" {
        return Err(Failure::new(1, "g allows only: def callers callees chain importers tests outline affected query path explain god-nodes cycles"));
    }
    let mut graphify = process::command("graphify");
    graphify.args(args).arg("--graph").arg(&graph);
    if !matches!(verb, "tests" | "affected") {
        let error = graphify.exec(); // returns only when graphify could not be started
        return Err(not_started(&error));
    }
    let (answer, code) = match graphify.stdin(Stdio::inherit()).stderr(Stdio::inherit()).output() {
        Ok(done) => (String::from_utf8_lossy(&done.stdout).trim_end_matches('\n').to_string(), process::exit_code(done.status)),
        Err(error) => {
            eprintln!("lbo: {}", not_started(&error).message);
            (String::new(), 127)
        }
    };
    if !answer.is_empty() {
        out.raw(format!("{answer}\n"));
    }
    // The graph misses some calls between modules.
    if answer.is_empty() || code != 0 || answer.lines().any(found_nothing) {
        eprintln!("lbo: an empty result proves nothing: the graph does not see every call. Search for the name in the code and the tests too (grep) before you decide what to test");
    }
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}

/// `lbo graph-int`: the integration branch's graph, and its import cycles.
pub fn integration(ctx: &Ctx, _args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let worktree = project.state.join("wt/_int");
    if !worktree.is_dir() {
        return Err(Failure::new(1, "no integration worktree; run: lbo.sh wt _int"));
    }
    let target = project.state.join("graph-int");
    let mut extract = process::command("graphify");
    extract.arg("extract").arg(&worktree).args(["--code-only", "--out"]).arg(&target);
    // How the extraction ends is not checked: the cycles lookup below fails when there is no graph.
    each_line(extract, true, |line| {
        let line = String::from_utf8_lossy(line);
        if line.contains("graph.json") {
            match line.rsplit_once("graph.json: ") {
                Some((_, rest)) => out.raw(format!("integration graph: {rest}")),
                None => out.raw(&line),
            }
        }
    });
    let mut cycles = process::command("graphify");
    cycles.args(["cycles", "--graph"]).arg(target.join("graphify-out/graph.json"));
    let status = cycles.status().map_err(|error| not_started(&error))?;
    Ok(ExitCode::from(u8::try_from(process::exit_code(status)).unwrap_or(1)))
}

/// Stale means a tracked file changed since graphify last extracted it, or a new tracked file of a kind the graph
/// covers. File contents decide, not the graph's own time: graphify does not rewrite a graph that did not change.
pub fn graph_state(root: &Path, folder: &Path) -> GraphState {
    let graph = folder.join("graph.json");
    let manifest = folder.join("manifest.json");
    if !graph.is_file() {
        return GraphState::Missing;
    }
    let stale = if manifest.is_file() { changed_since(root, &manifest) } else { older_than_head(root, &graph) };
    if stale { GraphState::Stale } else { GraphState::Fresh }
}

/// An older graphify with no manifest: fall back to the graph's time.
fn older_than_head(root: &Path, graph: &Path) -> bool {
    if !git::ok(root, &["rev-parse", "-q", "--verify", "HEAD"]) {
        return false;
    }
    let written = fs::symlink_metadata(graph).map_or_else(|_| Seconds::now().0 as i64, |about| about.mtime());
    let committed = git::read(root, &["log", "-1", "--format=%ct"]).and_then(|time| time.parse::<i64>().ok());
    committed.is_some_and(|committed| written < committed)
}

fn changed_since(root: &Path, manifest: &Path) -> bool {
    let recorded: Option<Value> = fs::read(manifest).ok().and_then(|text| serde_json::from_slice(&text).ok());
    let Some(recorded) = recorded.as_ref().and_then(Value::as_object) else { return false };
    let mut times = HashMap::new();
    let mut kinds = HashSet::new();
    for (path, about) in recorded {
        times.insert(path.as_bytes(), about.get("mtime").and_then(Value::as_f64).unwrap_or(0.0));
        kinds.extend(extension(path.as_bytes()));
    }
    let Ok(listed) = git::output(root, &["ls-files", "-z"]) else { return false };
    listed.stdout.split(|byte| *byte == 0).filter(|path| !path.is_empty()).any(|path| {
        let Ok(about) = fs::symlink_metadata(root.join(OsStr::from_bytes(path))) else { return false };
        match times.get(path) {
            Some(time) => about.mtime() as f64 > time + 1.0,
            None => extension(path).is_some_and(|kind| kinds.contains(kind)),
        }
    })
}

/// `.xyz` at the end of a path, letters and digits only.
fn extension(path: &[u8]) -> Option<&[u8]> {
    let dot = path.iter().rposition(|byte| *byte == b'.')?;
    let kind = path.get(dot..)?;
    (kind.len() > 1 && kind.iter().skip(1).all(u8::is_ascii_alphanumeric)).then_some(kind)
}

/// Whether graphify's post-commit hook is installed in this checkout.
pub fn hook_on(root: &Path) -> bool {
    if process::which("graphify").is_none() {
        return false;
    }
    let mut status = process::command("graphify");
    status.args(["hook", "status"]).current_dir(root).stdin(Stdio::null()).stderr(Stdio::null());
    status.output().is_ok_and(|answer| String::from_utf8_lossy(&answer.stdout).lines().any(|line| line.starts_with(HOOK_ON)))
}

/// Keeps `graphify-out/` in the checkout out of git's sight, without a change to the repository.
pub fn graph_exclude(root: &Path) -> Result<(), Failure> {
    if git::command(root, &["check-ignore", "-q", "graphify-out/graph.json"]).status().is_ok_and(|status| status.success()) {
        return Ok(());
    }
    let file = common_dir(root)?.join("info/exclude");
    if let Some(folder) = file.parent() {
        make_folder(folder)?;
    }
    let listed = fs::read(&file).is_ok_and(|text| text.split(|byte| *byte == b'\n').any(|line| line == b"graphify-out/"));
    if listed { Ok(()) } else { append(&file, "\ngraphify-out/\n") }
}

/// The folder of the local graph; existing in-repo graphs remain readable.
pub fn graph_dir(project: &Project) -> PathBuf {
    let own = project.state.join("graph/graphify-out");
    let theirs = project.root.join("graphify-out");
    if own.join("graph.json").is_file() || !theirs.join("graph.json").is_file() { own } else { theirs }
}

/// `graphify update` into the state folder (AST only, no model); its exit code. `quiet` drops all it writes.
pub fn graph_update(project: &Project, quiet: bool) -> Result<i32, Failure> {
    let folder = project.state.join("graph/graphify-out");
    make_folder(&folder)?;
    let mut update = process::command("graphify");
    update.args(["update", "."]).current_dir(&project.root).env("GRAPHIFY_OUT", &folder);
    if quiet {
        update.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let status = update.status().map_err(|error| not_started(&error))?;
    Ok(process::exit_code(status))
}

/// graphify's post-commit hook refreshes the graph on every commit (AST only, no model).
pub fn hook_install(root: &Path, out: &mut Out) -> Result<(), Failure> {
    graph_exclude(root)?;
    let attributes = root.join(".gitattributes");
    let had = attributes.is_file();
    let kept = if had { Some(fs::read(&attributes).map_err(|e| cannot("read", &attributes, &e))?) } else { None };
    let mut install = process::command("graphify");
    install.args(["hook", "install"]).current_dir(root);
    // A failed install is not an error here: graphify says what went wrong.
    each_line(install, false, |line| {
        let line = String::from_utf8_lossy(line);
        if !line.contains("merge driver") {
            let end = if line.ends_with('\n') { "" } else { "\n" };
            out.raw(format!("  {line}{end}"));
        }
    });
    // graphify registers its merge driver in .gitattributes; keep the repo clean by moving that to .git/info
    match kept {
        Some(kept) => {
            if fs::read(&attributes).ok().as_ref() != Some(&kept) {
                fs::write(&attributes, &kept).map_err(|e| cannot("write", &attributes, &e))?;
            }
        }
        None => {
            if attributes.is_file() {
                fs::remove_file(&attributes).map_err(|e| cannot("remove", &attributes, &e))?;
            }
        }
    }
    append(&common_dir(root)?.join("info/attributes"), "graphify-out/graph.json merge=graphify\n")
}

fn common_dir(root: &Path) -> Result<PathBuf, Failure> {
    git::run(root, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).map(PathBuf::from)
}

fn append(file: &Path, text: &str) -> Result<(), Failure> {
    let written = fs::OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| f.write_all(text.as_bytes()));
    written.map_err(|e| cannot("write", file, &e))
}

fn cannot(what: &str, file: &Path, error: &std::io::Error) -> Failure {
    Failure::new(1, format!("cannot {what} {}: {error}", file.display()))
}

fn not_started(error: &std::io::Error) -> Failure {
    match error.kind() {
        std::io::ErrorKind::NotFound => Failure::new(127, "graphify: not found"),
        _ => Failure::new(126, format!("cannot run graphify: {error}")),
    }
}

/// Runs a program and hands on each line it writes, with its line end, as a pipe would; with `errors`, those too.
/// A program that cannot be started writes nothing.
fn each_line(mut command: Command, errors: bool, mut line: impl FnMut(&[u8])) {
    let Ok((reader, writer)) = std::io::pipe() else { return };
    if errors {
        let Ok(second) = writer.try_clone() else { return };
        command.stderr(second);
    }
    let Ok(mut child) = command.stdout(writer).spawn() else { return };
    drop(command); // it holds our ends of the pipe
    let mut reader = BufReader::new(reader);
    let mut read = Vec::new();
    while reader.read_until(b'\n', &mut read).is_ok_and(|count| count > 0) {
        line(&read);
        read.clear();
    }
    let _ = child.wait();
}

/// `^ *(no|0) .*(found|tests?|affected|match)`, in any case.
fn found_nothing(line: &str) -> bool {
    let line = line.trim_start_matches(' ').to_ascii_lowercase();
    let rest = line.strip_prefix("no ").or_else(|| line.strip_prefix("0 "));
    rest.is_some_and(|rest| ["found", "test", "affected", "match"].iter().any(|word| rest.contains(word)))
}

#[cfg(test)]
mod tests {
    use super::{extension, found_nothing};

    #[test]
    fn reads_answers_and_names_as_grep_and_awk_did() {
        assert!(found_nothing("No tests found"));
        assert!(found_nothing("  0 affected files"));
        assert!(!found_nothing("10 tests"));
        assert!(!found_nothing("nothing found"));
        assert_eq!(extension(b"a/b.rs"), Some(b".rs".as_slice()));
        assert_eq!(extension(b"a.d/file"), None);
        assert_eq!(extension(b"end."), None);
    }
}
