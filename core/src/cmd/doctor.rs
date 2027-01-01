//! `lbo doctor [--providers]`: is this project, and are the providers, ready for agent work?

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;

use super::graph::{self, GraphState};
use crate::context::{Ctx, Project, glob};
use crate::landing::Repo;
use crate::out::Out;
use crate::survey::{self, raw};
use crate::{Failure, git, lock, process};

/// What stops work, what only deserves a look, and what to do about them.
#[derive(Default)]
struct Findings {
    block: String,
    warn: String,
    fix: String,
}

impl Findings {
    fn blocks(&mut self, word: &str) {
        self.block.push(' ');
        self.block.push_str(word);
    }

    fn warns(&mut self, word: &str) {
        self.warn.push(' ');
        self.warn.push_str(word);
    }

    fn add_fix(&mut self, line: &str) {
        self.fix.push_str("\n  ");
        self.fix.push_str(line);
    }
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    if !matches!(args.join(" ").as_str(), "" | "--providers") {
        return Err(Failure::new(1, "usage: lbo doctor [--providers]"));
    }
    let not_ready = ExitCode::from(1);
    let mut found = Findings::default();
    if process::which("git").is_none() {
        found.blocks("git-missing");
        found.add_fix("brew install git");
    }
    out.say("Agent providers");
    let providers = survey::provider_report(out)?;
    if !args.is_empty() {
        return Ok(if providers { ExitCode::SUCCESS } else { not_ready });
    }
    out.say("");
    if !found.block.is_empty() {
        out.raw(format!("ready: no ->{}\n{}\n", found.block, found.fix));
        return Ok(not_ready);
    }
    if git::read(Path::new("."), &["rev-parse", "--is-inside-work-tree"]).as_deref() != Some("true") {
        out.say("No Git working tree here. Open the project directory, or run git init in a new project.");
        out.say("ready: no ->git-worktree-required");
        return Ok(not_ready);
    }
    let root = ctx.root()?;
    let project = Project { state: ctx.project_path(&root), root };
    let (root, state) = (&project.root, &project.state);
    if ctx.home.join(".unfinished.json").exists() {
        return Err(Failure::new(1, "unfinished state write: run lbo recover first"));
    }
    let info = survey::inspect(root)?;
    out.say(format!("repo: {}", root.display()));
    out.say(format!("state: {}", state.display()));
    if !project.board().is_file() {
        out.say(format!("not initialized: {} (lbo init)", root.display()));
        survey::show_setup(ctx, root, state, &info, out)?;
        out.say("ready: no ->not-initialized");
        return Ok(not_ready);
    }
    for data in ["board", "backlog", "map", "onboarding"] {
        let file = state.join(format!("{data}.json"));
        if file.is_file() && !survey::read_json(&file).is_ok_and(|value| value.is_object()) {
            let file = file.display();
            return Err(Failure::new(1, format!("invalid project state: {file}. Restore a known-good copy before continuing.")));
        }
    }
    let onboarding = state.join("onboarding.json");
    if !state.join("map.json").is_file()
        && onboarding.is_file()
        && survey::read_json(&onboarding)?.get("survey").and_then(Value::as_str) == Some("audit")
    {
        found.blocks("baseline-audit-pending");
        found.add_fix("use /lbo audit in Claude Code or $lbo audit in Codex, or choose lbo init --incremental");
    }
    let head = git::ok(root, &["rev-parse", "-q", "--verify", "HEAD"]);
    if !head {
        found.blocks("no-commit-yet");
        found.add_fix("git add and commit your starting files, or git commit --allow-empty -m init for an empty project");
    }
    if head && git::read(root, &["symbolic-ref", "-q", "--short", "HEAD"]).is_none_or(|branch| branch.is_empty()) {
        found.warns("detached-HEAD");
        found.add_fix("switch the main checkout to the branch where work should land");
    }
    let kind = if info.code { "existing" } else { "new" };
    let changes = git::read(root, &["--no-optional-locks", "status", "--porcelain"]).unwrap_or_default();
    let dirty = changes.lines().filter(|line| !line.starts_with("?? graphify-out/")).count();
    if dirty > 0 {
        found.warns("uncommitted-changes-are-invisible-to-agents");
    }
    if !providers {
        found.warns("agent-work-needs-a-signed-in-provider");
    }
    let unread = unread_by_claude(ctx, root);
    if !unread.is_empty() {
        found.blocks("claude-cannot-read-the-skill");
        let list: Vec<String> = unread.iter().map(|folder| Value::from(folder.as_str()).to_string()).collect();
        found.add_fix(&format!("Claude Code's settings block reads outside the working directories. In {}/settings.json add to permissions.additionalDirectories:", claude_home().display()));
        found.add_fix(&format!("  {}", list.join(", ")));
        let program: Vec<String> = unread.iter().filter(|folder| !ctx.home.starts_with(folder)).map(|folder| format!("\"Edit(/{folder}/**)\"")).collect();
        if !program.is_empty() {
            found.add_fix("and, so that no session changes the skill, to permissions.deny:");
            found.add_fix(&format!("  {}", program.join(", ")));
        }
    }
    survey::show_setup(ctx, root, state, &info, out)?;
    let graph = graph::graph_state(root, &graph::graph_dir(&project));
    if graph == GraphState::Stale {
        found.warns("graph-older-than-HEAD");
        found.add_fix("lbo graph update   (lookups also refresh it on their own)");
    }
    let hook = if graph::hook_on(root) { "yes" } else { "no" };
    let graph = match graph {
        GraphState::Missing => "missing",
        GraphState::Stale => "stale",
        GraphState::Fresh => "fresh",
    };
    let head = if head { "yes" } else { "no" };
    out.say(format!("project: {kind}   head-commit: {head}   uncommitted: {dirty}"));
    out.say(format!("graph: {graph}   graphify-hook: {hook}"));
    // The launcher starts the program by the path it chose.
    let program = std::env::args_os().next().unwrap_or_default();
    out.say(format!("Rust program: {}", program.to_string_lossy()));

    let board = survey::read_json(&project.board())?;
    let field = |part: &str, name: &str| board.get(part).and_then(|p| p.get(name));
    let id = raw(field("feature", "id"));
    let id = if id.is_empty() { "none" } else { &id };
    out.say(format!("feature: {id} loop={} gate={}", raw(field("loop", "status")), raw(field("feature", "gate"))));
    let repo = Repo::new(ctx, &project)?;
    if !lock::busy(&ctx.home)
        && let Some(note) = repo.landed_note(&repo.fid)
    {
        out.say(note);
    }
    kept_worktrees(state, out);
    let backlog = fs::read(state.join("backlog.json")).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let items = backlog.as_ref().and_then(|b| b.get("items")).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    undone_landings(&repo, items, out);
    repo.agent_note(out);
    open_items(items, out);
    if !found.warn.is_empty() {
        out.say(format!("warnings:{}", found.warn));
    }
    if !found.fix.is_empty() {
        out.raw(format!("to fix:{}\n", found.fix));
    }
    if !found.block.is_empty() {
        out.say(format!("ready: no ->{}", found.block));
        return Ok(not_ready);
    }
    out.say("ready: yes");
    Ok(ExitCode::SUCCESS)
}

fn claude_home() -> PathBuf {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    set("CLAUDE_CONFIG_DIR").unwrap_or_else(|| set("HOME").unwrap_or_default().join(".claude"))
}

/// A folder of a Homebrew installation without its version, so that it stays right after `brew upgrade`.
fn without_version(folder: &Path) -> PathBuf {
    let text = folder.to_string_lossy();
    for part in ["/Cellar/lbo/", "/opt/lbo/"] {
        if let Some((before, _)) = text.split_once(part) {
            return PathBuf::from(format!("{before}{}", part.trim_end_matches('/')));
        }
    }
    folder.to_path_buf()
}

/// The folders of the skill and its state that Claude Code's file tools may not read: its settings can block reads
/// outside the working directories. A block in any settings file counts; added folders count only from the person's
/// own or managed settings. Both the links and what they lead to have to be allowed.
fn unread_by_claude(ctx: &Ctx, root: &Path) -> Vec<String> {
    let home = claude_home();
    let link = home.join("skills/lbo");
    let Ok(real) = link.canonicalize() else { return Vec::new() }; // Claude Code does not use the skill
    let read = |file: PathBuf| fs::read(file).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok()).unwrap_or(Value::Null);
    let managed = if cfg!(target_os = "macos") { "/Library/Application Support/ClaudeCode" } else { "/etc/claude-code" };
    let mut own = vec![read(home.join("settings.json")), read(Path::new(managed).join("managed-settings.json"))];
    own.extend(glob(&Path::new(managed).join("managed-settings.d")).into_iter().filter(|file| file.extension().is_some_and(|end| end == "json")).map(read));
    let of_project = [read(root.join(".claude/settings.json")), read(root.join(".claude/settings.local.json"))];
    let blocks = |settings: &Value| settings.pointer("/permissions/blockReadsOutsideWorkingDirectories") == Some(&Value::Bool(true));
    if !own.iter().chain(&of_project).any(blocks) {
        return Vec::new();
    }
    let person = std::env::var("HOME").unwrap_or_default();
    let added = own.iter().filter_map(|settings| settings.pointer("/permissions/additionalDirectories")?.as_array()).flatten().filter_map(Value::as_str);
    let mut allowed: Vec<PathBuf> = added.map(|folder| folder.strip_prefix("~/").map_or_else(|| PathBuf::from(folder), |rest| Path::new(&person).join(rest))).collect();
    allowed.push(root.to_path_buf());
    let mut missing: Vec<String> = Vec::new();
    for folder in [real, ctx.skill_dir.clone(), link, ctx.home.clone()] {
        let name = without_version(&folder).display().to_string();
        if !allowed.iter().any(|open| folder.starts_with(open)) && !missing.contains(&name) {
            missing.push(name);
        }
    }
    missing
}

fn kept_worktrees(state: &Path, out: &mut Out) {
    for folder in glob(&state.join("kept")) {
        if folder.is_dir() {
            let folder = folder.display();
            out.say(format!("kept worktree: {folder}   (when nothing in it is needed: git worktree remove --force '{folder}')"));
        }
    }
}

/// Requirements that are DONE while their landing is no longer on its branch.
fn undone_landings(repo: &Repo, items: &[Value], out: &mut Out) {
    let root = &repo.root;
    for item in items {
        if !matches!(item.get("status").and_then(Value::as_str), Some("DONE" | "PARTIAL")) {
            continue;
        }
        let Some(checkpoint) = item.get("checkpoint").filter(|c| !matches!(c, Value::Null | Value::Bool(false))) else { continue };
        let text = |name: &str| checkpoint.get(name).and_then(Value::as_str).unwrap_or_default();
        let (id, before, after) = (raw(item.get("id")), text("before"), text("after"));
        let (name, branch) = (text("branch"), format!("refs/heads/{}", text("branch")));
        if id.is_empty() || !git::ok(root, &["rev-parse", "-q", "--verify", &branch]) || !git::ok(root, &["cat-file", "-e", after]) {
            continue;
        }
        let undone = Some(repo.undo_commit(before, after, &branch)).filter(|commit| !commit.is_empty());
        if undone.is_none() && git::ok(root, &["merge-base", "--is-ancestor", after, &branch]) {
            continue;
        }
        if !repo.traces(before, after, undone.as_deref().unwrap_or(before), &branch) {
            out.say(format!("UNFINISHED: nothing of {id} is left on {name}, but it is DONE. If it was rolled back: lbo.sh rollback {id}"));
        } else if let Some(undone) = undone {
            let short = git::read(root, &["rev-parse", "--short", &undone]).unwrap_or_default();
            out.say(format!("look: {id} is DONE, but was undone on {name} by {short}; lines or files like it are there since. Brought back: all is well. If not, the person can record it: lbo.sh rollback {id} --done"));
        }
    }
}

/// Open backlog items that cannot start or cannot close DONE. The shell wrote these with jq: `lbo.sh` stays as it is.
fn open_items(items: &[Value], out: &mut Out) {
    let open = items.iter().filter(|item| matches!(item.get("status").and_then(Value::as_str), Some("PENDING" | "NEEDS_UPDATE")));
    let (mut unready, mut unproven) = (Vec::new(), Vec::new());
    for item in open {
        let accept: Vec<&Value> = match item.get("accept") {
            Some(Value::Array(lines)) => lines.iter().collect(),
            None | Some(Value::Null | Value::Bool(false)) => Vec::new(),
            Some(one) => vec![one],
        };
        let no_checks = match item.get("checks") {
            None | Some(Value::Null | Value::Bool(false)) => true,
            Some(Value::Array(checks)) => checks.is_empty(),
            Some(Value::Object(checks)) => checks.is_empty(),
            Some(Value::String(checks)) => checks.is_empty(),
            Some(_) => false,
        };
        let id = match item.get("id") {
            None | Some(Value::Null) => String::new(),
            id => raw(id),
        };
        if accept.is_empty() && no_checks {
            unready.push(id.clone());
        }
        let named = |line: &&Value| line.get("proof").is_some_and(|p| !matches!(p, Value::Null | Value::Bool(false)) && p.as_str() != Some(""));
        if !accept.iter().all(named) {
            unproven.push(id);
        }
    }
    if !unready.is_empty() {
        out.raw(format!("cannot start yet, no checks and no acceptance list: {}   (lbo.sh next <id> says what to add)\n", unready.join(" ")));
    }
    if !unproven.is_empty() {
        out.raw(format!("would close PARTIAL, acceptance lines without a proof: {}   (lbo.sh next <id> says how to name one)\n", unproven.join(" ")));
    }
}
