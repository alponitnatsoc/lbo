//! `lbo brief <id> [role] [--copy]`: the file an agent works from, written to `<state>/briefs/<id>-<role>.md`. It keeps
//! the name `lbo.sh`: agents read it.

use std::io::Write;
use std::path::Path;
use std::process::{ExitCode, Stdio};

use serde_json::Value;

use crate::context::{Ctx, Project, make_folder};
use crate::json::Json;
use crate::landing::{Repo, array, field, plain, strings};
use crate::out::Out;
use crate::roles::{contract, given, raw};
use crate::rules::{for_session, in_session, of_project};
use crate::{Failure, git, model, one_worktree, process};

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

/// `.<key> // empty` of a task row, as jq -r prints it.
fn of_row(row: Option<&Json>, key: &str) -> Option<String> {
    match row?.get(key)? {
        Json::Null | Json::Bool(false) => None,
        Json::Text(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

fn line(text: &mut String, add: impl AsRef<str>) {
    text.push_str(add.as_ref());
    text.push('\n');
}

/// jq's `@sh`
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// A listed `diffcheck`, with or without the path of lbo.sh before it.
fn is_diffcheck(check: &str) -> bool {
    let bare = |text: &str| text == "diffcheck" || text.starts_with("diffcheck ");
    bare(check) || check.split_once(' ').is_some_and(|(first, rest)| first.ends_with("lbo.sh") && bare(rest))
}

/// `tail -10`
fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    lines.iter().skip(lines.len().saturating_sub(count)).copied().collect()
}

/// A deferred check runs on what has landed: the last commit of the checked-out branch, in a folder that is used again.
fn full_run(repo: &Repo, board: &Value) -> Result<(String, String), Failure> {
    let full: Vec<String> = repo.waiting_checks().iter().filter(|w| w.state == "not run").map(|w| format!("  {}", w.check.run)).collect();
    if full.is_empty() {
        return die("no deferred check is left to run; see: lbo.sh deferred");
    }
    let folder = repo.state.join("full");
    if array(board, "steps").iter().any(|step| field(step, "id") == "full") {
        return die(format!("a full run is working in {}; wait for it, or lbo.sh finish full verifier <status>", folder.display()));
    }
    let at = git::run(&repo.root, &["rev-parse", "HEAD"])?;
    let shown = |command: &mut std::process::Command| command.stdout(std::io::stderr()).status().is_ok_and(|status| status.success());
    let there = folder.to_string_lossy();
    let _quiet = one_worktree::is_clone(&folder).then(git::quiet);
    let brought = if folder.join(".git").exists() {
        shown(&mut git::command(&folder, &["checkout", "-q", "--force", "--detach", &at]))
    } else if one_worktree::is_on() {
        repo.clone_at(&folder, &at).is_ok()
    } else {
        let _ = shown(&mut repo.git(&["worktree", "prune"]));
        shown(&mut repo.git(&["worktree", "add", "-q", "--detach", &there, &at]))
    };
    if !brought {
        return die(format!("git could not bring {there} to {at}"));
    }
    Ok((full.join("\n"), at))
}

/// The commands of a Verifier: a check that has passed on exactly this content is not run again.
fn verifier_commands(repo: &Repo, board: &Value, integration: &str, lbo: &str, text: &mut String) {
    let tree = repo.tree_of(integration);
    let (mut to_run, mut have, mut wait) = (Vec::new(), String::new(), String::new());
    for check in repo.needed_checks() {
        let shown = format!("  {}", for_session(&check.run));
        let passed = (!tree.is_empty()).then(|| repo.passed(&check, &tree, None));
        if passed.as_ref().is_some_and(|p| p.ok) {
            line(&mut have, shown);
        } else if check.deferred && !passed.is_some_and(|p| p.failed) {
            line(&mut wait, shown);
        } else {
            to_run.push(shown);
        }
    }
    // one with a remark after it runs without the remark
    let listed = board.get("feature").map_or(&[][..], |f| array(f, "checks"));
    to_run.extend(listed.iter().filter_map(Value::as_str).filter(|check| is_diffcheck(check)).map(|_| format!("  {lbo} diffcheck _int")));
    let none = to_run.is_empty();
    if !none {
        line(text, format!("Commands to run, each exactly as printed:\n{}", to_run.join("\n")));
    }
    if !have.is_empty() {
        text.push_str("Passed already on exactly this content. Do not run them again; report each as PASS (recorded):\n");
        text.push_str(&have);
    }
    if !wait.is_empty() {
        text.push_str("Deferred to a full run later. Do not run them; report each as DEFERRED, never as PASS:\n");
        text.push_str(&wait);
    }
    if none && !(have.is_empty() && wait.is_empty()) {
        line(text, "No command is left to run.");
    }
}

struct Brief<'a> {
    project: Project,
    repo: Repo<'a>,
    config: Value,
    board: Value,
    row: Option<Json>,
    id: String,
    role: String,
    /// The requirement; "null" when there is none, empty in a full run.
    fid: String,
    worktree: String,
    branch: String,
    /// The name of the task's worktree.
    wtn: String,
    /// The commands of a full run; empty otherwise.
    full: String,
}

impl Brief<'_> {
    fn setting(&self, key: &str, otherwise: u32) -> String {
        given(self.config.get(key)).map_or(otherwise.to_string(), raw)
    }

    fn write(&self, ctx: &Ctx, copy: bool, text: &mut String) -> Result<(), Failure> {
        let (id, role, fid) = (self.id.as_str(), self.role.as_str(), self.fid.as_str());
        let state = self.project.state.display().to_string();
        let state = state.as_str();
        let root = self.project.root.display().to_string();
        let lbo = ctx.lbo();
        let exists = |name: String| Path::new(&name).is_file();
        let row = self.row.as_ref();

        line(text, format!("# Brief: {role} / {id}"));
        line(text, format!("Role: lbo-{role} (Codex: lbo_{role})"));
        line(text, format!("State dir: {state}   (board.json, spec.md; do not read archive.jsonl)"));
        line(text, format!("Main checkout, never write here: {root}"));
        line(text, format!("Worktree: {}", self.worktree));
        let integration = if self.full.is_empty() { format!("   (integration branch: lbo/{fid}/integration)") } else { String::new() };
        line(text, format!("Commit to branch: {}{integration}", self.branch));
        line(text, format!("Logs dir: {state}/logs"));
        if in_session() && let Some(files) = of_project(&self.project.root) {
            line(text, files);
        }
        text.push_str(include_str!("../text/brief/shell.txt"));
        line(text, format!("Build and scratch folder (outside the repo, reused between runs): {state}/build"));
        if exists(format!("{state}/reqs/{fid}.md")) {
            line(text, format!("Requirement text: {state}/reqs/{fid}.md"));
            text.push_str(include_str!("../text/brief/requirement.txt"));
        }
        match role {
            "analyst" => {
                if id == "map" {
                    line(text, format!("Task: build or revise the project map. Write it to: {state}/drafts/map.json   Current map: {state}/map.json"));
                }
                line(text, format!("Request, in the person's words: {state}/drafts/{id}.request.md"));
                line(text, format!("Write the draft to: {state}/drafts/{id}.json   and the requirement text to: {state}/reqs/{id}.md"));
                line(text, format!("Draft format: run {lbo} ref draft"));
                line(text, "If the request says where it goes (before another requirement, first), set item.before to that pending item's id; otherwise null.");
                line(text, format!("Project map: {state}/map.json   Backlog: {state}/backlog.json (read ids, titles and statuses only)"));
                line(text, format!("Impact command: {lbo} impact --files <file> [<file> ...]   (run from {root})"));
            }
            "validator" => {
                line(text, format!("Write the proposal to: {state}/findings/tests-{fid}.json   as [{{\"test\", \"file\", \"action\", \"reason\", \"req\"}}]"));
                line(text, format!("Project map: {state}/map.json"));
            }
            "diagnostician" => line(text, format!("Write the finding to: {state}/findings/diag-{fid}-{id}.md")),
            "decider" => {
                line(text, format!("Question, with its options and evidence: {state}/findings/ask-{id}.md"));
                line(text, format!("Write the decision to: {state}/findings/decision-{id}.md"));
                line(text, format!("Project map: {state}/map.json   Backlog: {state}/backlog.json (ids, titles, statuses)"));
                let decisions = self.project.state.join("decisions.jsonl");
                if decisions.is_file() {
                    line(text, "Earlier decisions:");
                    text.push_str(&last_lines(&String::from_utf8_lossy(&std::fs::read(decisions).unwrap_or_default()), 10));
                }
            }
            "security" | "performance" => {
                line(text, format!("Diff to review: {state}/findings/{fid}.diff"));
                line(text, format!("Write findings to: {state}/findings/{role}-{fid}.md"));
            }
            _ => {}
        }
        let map = self.project.state.join("map.json");
        if map.is_file() && ["analyst", "security", "performance", "validator", "architect", "worker", "diagnostician", "decider"].contains(&role) {
            if matches!(role, "worker" | "diagnostician") {
                line(text, "Project rules. They must keep holding; never remove or bypass a guard or a rule to make a check pass:");
            }
            let map: Value = model::read(&map)?;
            for rule in array(&map, "nfr") {
                let part = |name: &str| plain(rule.get(name).unwrap_or(&Value::Null));
                line(text, format!("Rule {} ({}): {}", part("id"), part("kind"), part("rule")));
            }
        }
        if row.is_some() && role == "architect" {
            line(text, format!("Task: review the diagnosis and the fix plan for {id} before its last fix round. Finding: {state}/findings/diag-{fid}-{id}.md"));
            line(text, format!("Write the review to: {state}/findings/fixreview-{fid}-{id}.md"));
        }
        if row.is_none() && role == "architect" && id == fid {
            line(text, format!("Diff to compare with the locked decisions: {state}/findings/{fid}.diff"));
            line(text, format!("Write the conformance review to: {state}/findings/conformance-{fid}.md"));
        }
        let fix_shown = of_row(row, "fix").unwrap_or_else(|| "0".to_string());
        let fix: i64 = fix_shown.parse().unwrap_or(0);
        if role == "worker" && fix >= 1 {
            line(text, format!("Fix round: {fix_shown} of 4. The cause and the fix to make are in the finding named under Done when; follow it, do not substitute another approach."));
            if fix >= 3 {
                line(text, "Dispatch at high effort (round 3 or later).");
            }
            if exists(format!("{state}/findings/fixreview-{fid}-{id}.md")) {
                line(text, format!("Architect review of this fix: {state}/findings/fixreview-{fid}-{id}.md"));
            }
        }
        let writes = self.board.get("feature").map(|f| strings(f, "writes")).unwrap_or_default().join("  ");
        if !writes.is_empty() {
            line(text, format!("Requirement write paths: {writes}"));
        }
        if !self.full.is_empty() {
            line(text, format!("Commands to run, each exactly as printed. They were deferred when earlier requirements landed:\n{}", self.full));
        } else if role == "verifier" {
            verifier_commands(&self.repo, &self.board, &format!("lbo/{fid}/integration"), &lbo, text);
        }
        if let Some(task) = row {
            let listed = match task.get("writes") {
                Some(Json::List(paths)) => paths.iter().map(|path| match path {
                    Json::Text(path) => path.clone(),
                    Json::Null => String::new(),
                    other => other.to_string(),
                }).collect::<Vec<_>>().join("  "),
                _ => String::new(),
            };
            line(text, format!("Allowed Write Paths: {listed}"));
            let test = of_row(row, "test").unwrap_or_default();
            let check = if test.is_empty() { "none".to_string() } else { format!("{lbo} exec {id}-{role} {}", quoted(&test)) };
            line(text, format!("Check command: {check}"));
            let done = match task.get("done_when") {
                Some(Json::Text(done)) => done.clone(),
                Some(other) => other.to_string(),
                None => "null".to_string(),
            };
            line(text, format!("Done when: {done}"));
            line(text, format!("Task row: {task}"));
        }
        text.push_str(&include_str!("../text/brief/graph.txt").replace("{lbo}", &lbo));
        let checked = match role {
            "merger" => "<task-id>",
            "worker" if self.wtn != "_int" => id,
            _ => "_int",
        };
        if self.full.is_empty() {
            line(text, format!("Diffcheck command: {lbo} diffcheck {checked}   (run from {root})"));
        }
        line(text, "Call commands by the exact paths in this brief: never through ~ or a variable. A headless run can approve nothing else, git included.");
        if matches!(role, "worker" | "docs") && row.is_some() {
            text.push_str(&include_str!("../text/brief/commit.txt").replace("{lbo}", &lbo).replace("{id}", id));
        }
        text.push_str(&include_str!("../text/brief/exec.txt").replace("{lbo}", &lbo));
        match role {
            "verifier" => line(text, "  Use -n 2 (two passes in a row) only where the requirement text asks for two runs, or for a command that failed intermittently in this requirement."),
            "worker" if fix >= 1 => line(text, "  Use -n 2 (two passes in a row) only when the finding says the failure was intermittent."),
            _ => {}
        }
        line(text, format!(
            "  It stops a check that prints nothing for {}m, or that runs past twice its usual time ({}m with no history), with exit 124: a hang, not a slow pass.",
            self.setting("check_quiet_min", 5),
            self.setting("check_max_min", 30)
        ));
        text.push_str(include_str!("../text/brief/background.txt"));
        let running = if row.is_some() { id.to_string() } else { format!("{id}/{role}") };
        line(text, format!("If you are resumed or continued later: first run {lbo} status (from {root}). If {running} is not listed as IN_PROGRESS, stop at once and change nothing."));
        if role == "worker" {
            line(text, format!(
                "  At most {} check runs in this task (exec refuses more). Show a test failing and then passing with that test alone, never the whole suite; run the Check command once at the end.",
                self.setting("check_runs_max", 6)
            ));
        }
        if copy {
            line(text, "\n## Role contract");
            text.push_str(&contract(role)?);
        } else {
            line(text, format!("When a command is refused, report it. Follow the installed {role} contract."));
        }
        Ok(())
    }
}

/// Puts the brief on the clipboard, where there is one.
fn to_clipboard(role: &str, brief: &str) -> bool {
    if process::which("pbcopy").is_none() {
        return false;
    }
    let Ok(mut child) = process::command("pbcopy").stdin(Stdio::piped()).spawn() else { return false };
    let written = child.stdin.take().is_some_and(|mut input| write!(input, "Act as the {role} described in this brief.\n\n{brief}").is_ok());
    child.wait().is_ok_and(|status| status.success()) && written
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let config = ctx.config()?;
    let Some(id) = args.first().filter(|id| !id.is_empty()).cloned() else { return die("usage: lbo.sh brief <id> [role] [--copy]") };
    let (mut role, mut copy) = (String::new(), false);
    for word in args.iter().skip(1) {
        if word == "--copy" {
            copy = true;
        } else {
            role.clone_from(word);
        }
    }
    let project = ctx.project()?;
    let repo = Repo::new(ctx, &project)?;
    let ordered: Json = model::read(&project.board())?;
    let board: Value = model::read(&project.board())?;
    let row = match ordered.get("tasks") {
        Some(Json::List(tasks)) => tasks.iter().find(|task| matches!(task.get("id"), Some(Json::Text(name)) if *name == id)).cloned(),
        _ => None,
    };
    if role.is_empty() {
        role = of_row(row.as_ref(), "role").unwrap_or_else(|| "worker".to_string());
    }
    let mut fid = plain(board.get("feature").and_then(|f| f.get("id")).unwrap_or(&Value::Null));
    let file = project.state.join(format!("briefs/{id}-{role}.md"));
    for name in ["briefs", "logs"] {
        make_folder(&project.state.join(name))?;
    }
    let wtn = of_row(row.as_ref(), "wt").unwrap_or_default();
    let (state, root) = (project.state.display(), project.root.display());
    let (mut worktree, mut branch) = match role.as_str() {
        "worker" => {
            let name = if wtn.is_empty() { &id } else { &wtn };
            let of = if name == "_int" { "integration" } else { name.as_str() };
            (format!("{state}/wt/{name}"), format!("lbo/{fid}/{of}"))
        }
        "architect" => (format!("(none: read {root} read-only, write only {state}/spec.md)"), "(none)".to_string()),
        "analyst" => (format!("(none: read {root} read-only, write only the draft and requirement paths below)"), "(none)".to_string()),
        "decider" => ("(none: read only; write only the decision file below)".to_string(), "(none)".to_string()),
        _ => (format!("{state}/wt/_int"), format!("lbo/{fid}/integration")),
    };
    let mut full = String::new();
    if id == "full" && role == "verifier" {
        let (commands, at) = full_run(&repo, &board)?;
        full = commands;
        worktree = format!("{state}/full");
        fid = String::new();
        branch = format!("(none: it is on commit {}, on no branch)", at.get(..9).unwrap_or(&at));
    }
    let brief = Brief { project: repo.project(), repo, config, board, row, id, role, fid, worktree, branch, wtn, full };
    let mut text = String::new();
    let written = brief.write(ctx, copy, &mut text);
    // What was written so far stays when the rest cannot be.
    std::fs::write(&file, &text).map_err(|e| Failure::new(1, format!("cannot write {}: {e}", file.display())))?;
    written?;
    if copy && to_clipboard(&brief.role, &text) {
        eprintln!("copied to clipboard");
    }
    out.say(file.display().to_string());
    Ok(ExitCode::SUCCESS)
}
