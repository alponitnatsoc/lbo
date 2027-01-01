//! What must be true before a requirement may land, and the checks that landings left for the full run.
//!
//! `exec` records the content that a check ran on, as a git tree. So a commit that only records work, a merge that changes
//! nothing and a squash all keep the proof, and only a change of content asks for the check again.
#![allow(dead_code)] // until the port is complete

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use serde::Serialize;
use serde_json::{Value, json};

use crate::check_lines::{self, Check};
use crate::context::Ctx;
use crate::landing::{LandingState, Repo, array, fed, field, in_paths, nul_list, nul_names, plain, stdout_of, strings};
use crate::out::Out;
use crate::{Failure, cmd, front, git};

/// Runs of the same check, in the record of `exec`.
#[derive(Clone)]
struct Record {
    rc: f64,
    tree: String,
    commit: String,
    log: String,
    made: Vec<String>,
    invocation: String,
    i: Option<f64>,
    repeat: Option<f64>,
}

/// One run that counts as evidence.
pub struct Run {
    pub rc: i64,
    pub commit: String,
    pub log: String,
    pub tree: String,
    pub made: Vec<String>,
}

/// What `passed` says.
pub struct Passed {
    pub ok: bool,
    /// Why not.
    pub why: String,
    /// It ran on this content and failed.
    pub failed: bool,
}

impl Passed {
    /// May the check wait for the full run, after `passed` said no? Not when it has failed on this content.
    pub fn waits(&self, check: &Check) -> bool {
        check.deferred && !self.failed
    }
}

/// A deferred check that has not passed since on content that has the landing.
#[derive(Serialize, Clone)]
pub struct Waiting {
    #[serde(flatten)]
    pub check: Check,
    pub reqs: Vec<String>,
    pub commits: Vec<String>,
    /// Those whose landing the checked-out branch does not have.
    pub away: Vec<String>,
    /// On what is there now: "not run", "failed", or "away": it passed, and only what this branch does not have is left.
    pub state: &'static str,
    pub log: String,
}

/// The lines of a file with one JSON value on each; damaged lines are passed over.
fn records_in(file: &Path) -> Vec<Value> {
    let text = fs::read(file).unwrap_or_default();
    text.split(|byte| *byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect()
}

fn truthy(value: Option<&Value>) -> bool {
    !matches!(value, None | Some(Value::Null | Value::Bool(false)))
}

/// `^([a-z][.):] *)?APPROVED?\b`, in any capitals.
pub fn is_approve(decision: &str) -> bool {
    let text = decision.to_ascii_lowercase();
    let mut letters = text.chars();
    let option = letters.next().is_some_and(|c| c.is_ascii_lowercase()) && letters.next().is_some_and(|c| ".):".contains(c));
    let text = if option { text.get(2..).unwrap_or_default().trim_start_matches(' ') } else { &text };
    text.strip_prefix("approve")
        .map(|rest| rest.strip_prefix('d').unwrap_or(rest))
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

/// Appends records in this order of fields.
fn append(file: &Path, record: &impl Serialize) -> Result<(), Failure> {
    let line = serde_json::to_string(record).map_err(|e| Failure::new(1, format!("cannot write {}: {e}", file.display())))?;
    let written = fs::OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()));
    written.map_err(|e| Failure::new(1, format!("cannot write {}: {e}", file.display())))
}

fn unix_time() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// Runs another command of lbo in this process and gives what it says, with its refusal, as `"$0" <command> 2>&1` would.
pub fn captured(ctx: &Ctx, command: &str, args: &[&str]) -> (bool, String) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let mut out = Out::collect();
    let result = cmd::run(ctx, command, &args, &mut out);
    let mut text = out.take();
    let ok = match result {
        Ok(code) => format!("{code:?}") == format!("{:?}", ExitCode::SUCCESS),
        Err(failure) => {
            if !failure.message.is_empty() {
                text.push_str(&format!("lbo: {}\n", failure.message));
            }
            false
        }
    };
    (ok, text.trim_end_matches('\n').to_string())
}

fn indented(text: &str, most: usize) -> String {
    text.lines().take(most).map(|line| format!("    {line}\n")).collect()
}

impl Repo<'_> {
    // ---- what a requirement may write --------------------------------------------------------------

    pub fn docs_paths(&self) -> Vec<String> {
        match self.backlog().as_ref().and_then(|backlog| backlog.get("docs")) {
            None | Some(Value::Null | Value::Bool(false)) => Vec::new(),
            Some(Value::Array(paths)) => paths.iter().map(plain).collect(),
            Some(path) => vec![plain(path)],
        }
    }

    /// Of the whole requirement.
    pub fn writes_of(&self) -> Vec<String> {
        let board = self.board();
        let own = strings(board.get("feature").unwrap_or(&Value::Null), "writes");
        if !own.is_empty() {
            return own;
        }
        array(&board, "tasks").iter().flat_map(|task| strings(task, "writes")).collect()
    }

    fn base(&self) -> String {
        self.board().get("feature").map_or("", |feature| field(feature, "base")).to_string()
    }

    /// The commit that the own changes of an integration branch are compared with. After main was merged in, that is main.
    pub fn start_of(&self, integration: &str) -> String {
        let base = self.base();
        let at = self.read(&["merge-base", "HEAD", integration]).unwrap_or_default();
        if !base.is_empty() && !at.is_empty() && Some(&at) != self.read(&["rev-parse", integration]).as_ref() && self.holds(&base, &at) {
            at
        } else {
            base
        }
    }

    // ---- what was decided --------------------------------------------------------------------------

    /// decisions.jsonl; None when it is not all JSON.
    fn decisions(&self) -> Option<Vec<Value>> {
        let text = fs::read(self.state.join("decisions.jsonl")).ok()?;
        serde_json::Deserializer::from_slice(&text).into_iter::<Value>().collect::<Result<_, _>>().ok()
    }

    /// The last decision `<feature>-<kind>`.
    fn last_decision(&self, kind: &str) -> Option<Value> {
        let id = format!("{}-{kind}", self.fid);
        self.decisions()?.into_iter().rev().find(|decision| field(decision, "id") == id)
    }

    /// Who said yes to testdiff, files or checks, for a message.
    pub fn yes_by(&self, kind: &str) -> String {
        if !self.state.join("decisions.jsonl").exists() {
            return String::new();
        }
        let last = self.last_decision(kind).unwrap_or(Value::Null);
        if field(&last, "by") == "person" {
            return "by the person".to_string();
        }
        let by = last.get("by").filter(|by| truthy(Some(by))).map_or("an agent".to_string(), plain);
        format!("in the person's name by {by}: {}", plain(last.get("why").unwrap_or(&Value::Null)))
    }

    /// The tip of the integration branch when the last decision `<feature>-<kind>` said APPROVE.
    pub fn approved(&self, kind: &str) -> Option<String> {
        let last = self.last_decision(kind)?;
        let yes = is_approve(field(&last, "decision")) && field(&last, "limit") == "none";
        Some(field(&last, "tip").to_string()).filter(|tip| yes && !tip.is_empty())
    }

    // ---- content -----------------------------------------------------------------------------------

    /// The git tree of what a check in this folder tests: the commit, unsaved changes, and new files that may be
    /// committed. Empty when git cannot tell.
    pub fn content(&self, folder: &Path) -> String {
        let Some(top) = git::read(folder, &["rev-parse", "--show-toplevel"]) else { return String::new() };
        let top = Path::new(&top);
        let mut patterns = self.writes_of();
        patterns.extend(self.docs_paths());
        let mut list = git::command(top, &["ls-files", "-z", "--others", "--exclude-standard"]);
        let untracked = list.stdin(Stdio::null()).stderr(Stdio::inherit()).output().map(|answer| answer.stdout).unwrap_or_default();
        let new: Vec<Vec<u8>> = nul_names(&untracked).into_iter().filter(|file| in_paths(&String::from_utf8_lossy(file), &patterns)).collect();
        let Some(changed) = git::read(top, &["--no-optional-locks", "status", "--porcelain", "--untracked-files=no"]) else { return String::new() };
        if new.is_empty() && changed.is_empty() {
            return git::read(top, &["rev-parse", "-q", "--verify", "HEAD^{tree}"]).unwrap_or_default();
        }
        // never the real index
        let index = self.state.join(format!("logs/.index.{}", std::process::id()));
        if let Some(own) = git::read(top, &["rev-parse", "--path-format=absolute", "--git-path", "index"]) {
            let _ = fs::copy(own, &index);
        }
        let with_index = |args: &[&str]| {
            let mut command = git::command(top, args);
            command.env("GIT_INDEX_FILE", &index).stderr(Stdio::null());
            command
        };
        // When git cannot save the files (a sandbox keeps .git read-only), the index still has the old content: print
        // nothing then.
        let added = with_index(&["add", "-u"]).stdin(Stdio::null()).status().is_ok_and(|status| status.success())
            && (new.is_empty() || {
                let mut add = with_index(&["--literal-pathspecs", "add", "--pathspec-from-file=-", "--pathspec-file-nul"]);
                fed(&mut add, &nul_list(&new), true).is_some_and(|answer| answer.status.success())
            });
        let tree = if added { stdout_of(&mut with_index(&["write-tree"])) } else { String::new() };
        let _ = fs::remove_file(&index);
        tree
    }

    /// The files in the allowed paths that are changed or new in a folder and not committed.
    pub fn loose(&self, folder: &Path) -> Vec<String> {
        let Some(top) = git::read(folder, &["rev-parse", "--show-toplevel"]) else { return Vec::new() };
        let top = Path::new(&top);
        let mut patterns = self.writes_of();
        patterns.extend(self.docs_paths());
        let changed = ["--no-optional-locks", "diff", "--name-only", "--no-renames", "--ignore-submodules=untracked", "-z", "HEAD"];
        let changed = stdout_of(&mut git::command(top, &changed));
        let new = stdout_of(&mut git::command(top, &["ls-files", "-z", "--others", "--exclude-standard"]));
        let files = changed.split('\0').chain(new.split('\0')).filter(|file| !file.is_empty() && in_paths(file, &patterns));
        files.map(|file| file.replace('\n', "?")).collect()
    }

    /// Did a listed check make or change the file? What another command left, such as a generator, must be committed.
    pub fn by_check(&self, file: &str) -> bool {
        if let Some(made) = self.made.borrow().as_ref() {
            return made.contains(file);
        }
        let mut made = HashSet::new();
        for check in self.needed_checks() {
            for run in self.evidence(&check).into_iter().filter(|run| run.rc == 0) {
                made.extend(run.made.iter().flat_map(|name| name.split('\n')).map(String::from));
            }
        }
        let found = made.contains(file);
        *self.made.borrow_mut() = Some(made);
        found
    }

    /// A check may have run since `by_check` read the records.
    pub fn forget_made(&self) {
        *self.made.borrow_mut() = None;
    }

    /// Does the commit have the work of the branch, merged, squashed into one commit, or picked one by one?
    pub fn brought_in(&self, branch: &str, commit: &str) -> bool {
        if self.holds(branch, commit) {
            return true;
        }
        let Some(at) = self.read(&["merge-base", branch, commit]) else { return false };
        // merging it would change nothing
        if stdout_of(&mut self.git(&["merge-tree", "--write-tree", commit, branch])) == self.tree_of(commit) {
            return true;
        }
        let patch_ids = |command: &mut Command| {
            let patches = command.stdin(Stdio::null()).stderr(Stdio::null()).output().map(|answer| answer.stdout).unwrap_or_default();
            let ids = fed(&mut self.git(&["patch-id", "--stable"]), &patches, false).map(|answer| answer.stdout).unwrap_or_default();
            let ids = String::from_utf8_lossy(&ids).into_owned();
            ids.lines().filter_map(|line| line.split(' ').next().map(String::from)).collect::<Vec<_>>()
        };
        let own = patch_ids(&mut self.git(&["diff", "--no-ext-diff", "--no-color", "--binary", &at, branch]));
        if !own.is_empty() {
            let there = patch_ids(&mut self.git(&["log", "-p", "--no-ext-diff", "--no-color", "--binary", &format!("{at}..{commit}")]));
            if own.iter().any(|id| there.contains(id)) {
                return true;
            }
        }
        !stdout_of(&mut self.git(&["cherry", commit, branch])).lines().any(|line| line.starts_with('+'))
    }

    /// What the tasks of the requirement have that is not in the commit that would land, with the way on.
    pub fn left_out(&self, commit: &str) -> Option<String> {
        let integration = self.integration();
        let board = self.board();
        let tasks = array(&board, "tasks");
        let worktree = |task: &Value| task.get("wt").and_then(Value::as_str).unwrap_or_else(|| field(task, "id")).to_string();
        // only of tasks on the board: a dropped one is not needed
        let mut names: BTreeSet<String> = tasks.iter().map(worktree).collect();
        names.insert("_int".to_string());
        let mut list = String::new();
        for name in &names {
            let folder = self.state.join("wt").join(name);
            if !crate::landing::branch_in(&folder).starts_with(&format!("lbo/{}/", self.fid)) {
                continue;
            }
            for file in self.loose(&folder) {
                if !file.is_empty() && !self.by_check(&file) {
                    list.push_str(&format!("\n    {}: {file}", folder.display()));
                }
            }
        }
        if !list.is_empty() {
            let first = list.split('\n').take(21).collect::<Vec<_>>().join("\n");
            return Some(format!("  not committed, in its allowed paths:{first}\n  Commit it or delete it: one task with that folder's name as \"wt\" and these files as \"writes\", which commits what {} needs and deletes the rest", self.fid));
        }
        let mut out = String::new();
        for name in names.iter().filter(|name| *name != "_int") {
            let branch = format!("lbo/{}/{name}", self.fid);
            if self.rev(&format!("refs/heads/{branch}^{{commit}}")).is_none() {
                continue;
            }
            if !self.brought_in(&branch, commit) && !self.brought_in(&branch, "HEAD") {
                out.push_str(&format!(" {branch}"));
            }
        }
        (!out.is_empty()).then(|| {
            format!("  tasks that are DONE, but whose work is not in {integration}:{out}\n  Merge it: the Merger (lbo.sh ref team), then the checks again. Only when the person (unattended: the Decider) says that it is not needed, or is\n  there in another form: lbo.sh set-aside <task>, which keeps the branch under lbo-old/")
        })
    }

    /// Do only documents differ between the tree a check ran on (with the commit there) and the tree to land? Err says
    /// what differs (`$differs`).
    pub fn same_content(&self, ran_on: &str, commit: &str, to_land: &str) -> Result<(), String> {
        if ran_on == to_land {
            return Ok(());
        }
        let mut command = self.git(&["-c", "core.quotePath=false", "diff-tree", "-r", "--no-renames", "--name-status", ran_on, to_land]);
        let answer = command.stdin(Stdio::null()).stderr(Stdio::null()).output();
        let Some(answer) = answer.ok().filter(|answer| answer.status.success()) else { return Err(" (git no longer has it)".to_string()) };
        let docs = self.docs_paths();
        let mut differs = String::new();
        for line in String::from_utf8_lossy(&answer.stdout).lines() {
            let (status, file) = line.split_once('\t').unwrap_or((line, ""));
            if file.is_empty() || in_paths(file, &docs) {
                continue;
            }
            // A new file that a check left behind, and that was never committed, must not make every check run again.
            if status == "D" && !self.ok(&["cat-file", "-e", &format!("{commit}:{file}")]) && self.by_check(file) {
                continue;
            }
            differs.push(' ');
            differs.push_str(file);
            if differs.len() >= 200 {
                break;
            }
        }
        if differs.is_empty() { Ok(()) } else { Err(differs) }
    }

    // ---- which checks must have passed -------------------------------------------------------------

    /// The lines of a board, or of anything with feature.checks, feature.deferred and feature.data.
    pub fn check_lines(&self, board: &Value) -> Vec<Check> {
        let home = std::env::var("HOME").unwrap_or_default();
        check_lines::check_lines(board, &self.ctx.skill_dir.to_string_lossy(), &home)
    }

    /// The line of one check given alone.
    pub fn check_line(&self, check: &Value) -> Option<Check> {
        self.check_lines(&json!({"feature": {"checks": [check]}})).into_iter().next()
    }

    /// Which checks must have passed on the content that lands. Only this decides it: `land`, `gate next` and the
    /// Verifier's brief ask here. A check that protects data (`data_checks` in the backlog) never waits, and those of the
    /// requirement count also when the board does not have them. A listed `diffcheck` is not one: `unproven` always looks
    /// at the changed files itself.
    pub fn needed_checks(&self) -> Vec<Check> {
        let mut board = self.board();
        let backlog: Value = crate::model::read(&self.ctx.backlog_file(&self.state)).unwrap_or(Value::Null);
        let items = array(&backlog, "items");
        let id = board.get("feature").map_or("", |feature| field(feature, "id")).to_string();
        let live = items.iter().filter(|item| !matches!(field(item, "status"), "REPLACED" | "REMOVED"));
        let data: Vec<Value> = live.flat_map(|item| array(item, "data_checks").to_vec()).collect();
        let Some(feature) = board.get_mut("feature").and_then(Value::as_object_mut) else { return Vec::new() };
        let list = |name: &str, feature: &serde_json::Map<String, Value>| feature.get(name).and_then(Value::as_array).cloned().unwrap_or_default();
        let mut deferred = list("deferred", feature);
        deferred.retain(|check| !data.contains(check));
        let mut checks = list("checks", feature);
        let own: Vec<Value> = items.iter().filter(|item| field(item, "id") == id).flat_map(|item| array(item, "data_checks").to_vec()).filter(|check| !checks.contains(check)).collect();
        checks.extend(own);
        feature.insert("data".to_string(), Value::Array(data));
        feature.insert("deferred".to_string(), Value::Array(deferred));
        feature.insert("checks".to_string(), Value::Array(checks));
        self.check_lines(&board)
    }

    /// Every run of a check that counts, the first one first (`runs_of`).
    ///
    /// A log name is only a label. A failure of the exact command counts even when it was run fewer times. Only one
    /// complete invocation can prove -n, on the same commit and content throughout.
    pub fn evidence(&self, check: &Check) -> Vec<Run> {
        let Some(command) = &check.cmd else { return Vec::new() };
        let root = self.root.to_string_lossy();
        let state = self.state.to_string_lossy();
        let (full, worktrees) = (format!("{state}/full"), format!("{state}/wt/"));
        let mut series: HashMap<String, Record> = HashMap::new();
        let mut found = Vec::new();
        for r in records_in(&self.state.join("logs/runs.jsonl")) {
            let text = |name: &str| field(&r, name).to_string();
            let number = |name: &str| r.get(name).and_then(Value::as_f64);
            let Some(rc) = number("rc") else { continue };
            let record = Record {
                rc,
                tree: text("tree"),
                commit: text("commit"),
                log: text("log"),
                made: strings(&r, "made"),
                invocation: text("invocation"),
                i: number("i"),
                repeat: number("repeat"),
            };
            if field(&r, "cmd") != command || record.tree.is_empty() || record.commit.is_empty() || record.log.is_empty() {
                continue;
            }
            let cwd = field(&r, "cwd");
            let at_root = match r.get("prefix") {
                Some(prefix) => prefix.as_str() == Some(""),
                None => cwd == root || cwd == full || cwd.strip_prefix(&worktrees).is_some_and(|rest| !rest.contains('/')),
            };
            if !at_root {
                continue;
            }
            let result = |r: &Record| Run { rc: r.rc as i64, commit: r.commit.clone(), log: r.log.clone(), tree: r.tree.clone(), made: r.made.clone() };
            if record.rc != 0.0 {
                found.push(result(&record));
                series.retain(|_, earlier| earlier.tree != record.tree);
            } else if check.repeat == 1 {
                // older exec allowed an echo after a failure
                let single = match r.get("repeat") {
                    Some(repeat) if !repeat.is_null() => record.repeat == Some(1.0) && record.i == Some(1.0),
                    _ => {
                        let request = field(&r, "req");
                        let prefix = if request.is_empty() { String::new() } else { format!("{request}-") };
                        record.i == Some(1.0) && record.log.ends_with(&format!("/{prefix}{}.log", field(&r, "name"))) && !field(&r, "cmd").contains([';', '\n'])
                    }
                };
                if single {
                    found.push(result(&record));
                }
            } else if record.repeat == Some(check.repeat as f64) && !record.invocation.is_empty() {
                let id = record.invocation.clone();
                let earlier = series.remove(&id);
                if record.i == Some(1.0) {
                    series.insert(id, record);
                } else if let Some(earlier) = earlier
                    && earlier.i.map(|i| i + 1.0) == record.i
                    && earlier.tree == record.tree
                    && earlier.commit == record.commit
                {
                    let mut made = earlier.made;
                    made.extend(record.made.clone());
                    let whole = Record { made, ..record };
                    if whole.i == Some(check.repeat as f64) {
                        found.push(result(&whole));
                    } else {
                        series.insert(id, whole);
                    }
                }
            }
        }
        found
    }

    /// Has the check passed on this tree? With `exact`, the commit and tree must be those, unless its second part says
    /// that the tree is enough.
    pub fn passed(&self, check: &Check, tree: &str, exact: Option<(&str, bool)>) -> Passed {
        let mut why = "it never ran on this content".to_string();
        let mut since = false;
        for run in self.evidence(check).iter().rev() {
            if let Some((commit, tree_is_enough)) = exact {
                if run.tree != tree || !(run.rc != 0 || run.commit == commit || tree_is_enough) {
                    continue;
                }
            } else if let Err(differs) = self.same_content(&run.tree, &run.commit, tree) {
                if !since {
                    since = true;
                    why = format!("its last run was on other content; different since then:{differs}");
                }
                continue;
            }
            if run.rc == 0 {
                return Passed { ok: true, why, failed: false };
            }
            return Passed { ok: false, why: format!("it FAILED on this content (exit {}), log: {}", run.rc, run.log), failed: true };
        }
        Passed { ok: false, why, failed: false }
    }

    /// The checks whose last run on the content of the requirement as it is now failed.
    pub fn failed_now(&self) -> Vec<String> {
        let integration = self.state.join("wt/_int");
        let mut trees = vec![self.tree_of(&self.integration())];
        if integration.join(".git").exists() {
            trees.push(self.content(&integration));
        }
        trees.retain(|tree| !tree.is_empty());
        let checks = self.needed_checks().into_iter();
        let failed = checks.filter(|check| {
            trees.iter().any(|tree| {
                let passed = self.passed(check, tree, None);
                !passed.ok && passed.failed
            })
        });
        failed.map(|check| check.check).collect()
    }

    /// One named check that failed on the reviewed content, with a yes for that. `failed` is what `passed` said.
    pub fn baseline_approved(&self, check: &Check, tip: &str, failed: bool) -> bool {
        if !failed {
            return false;
        }
        let id = format!("{}-checks", self.fid);
        let Some(decisions) = self.decisions() else { return false };
        let about = |d: &&Value| field(d, "id") == id && d.get("check").is_none_or(|named| named.is_null() || named.as_str() == Some(&check.check));
        let Some(last) = decisions.iter().rev().find(about) else { return false };
        let yes = field(last, "check") == check.check
            && field(last, "limit") == "none"
            && is_approve(field(last, "decision"))
            && (!check.data || field(last, "by") == "person");
        let approved = field(last, "tip");
        if !yes || approved.is_empty() {
            return false;
        }
        let at = self.tree_of(approved);
        !at.is_empty() && self.same_content(&at, approved, &self.tree_of(tip)).is_ok()
    }

    /// Manual merges prove what is checked out, including the merge resolution (`landing_tip`).
    pub fn landing_tip(&self) -> Result<String, Failure> {
        let head = git::run(&self.root, &["rev-parse", "HEAD"])?;
        let Some(tip) = self.rev(&format!("{}^{{commit}}", self.integration())) else { return Ok(head) };
        // An interrupted landing whose content is not that of the integration branch: a hook changed it. What is there
        // must pass.
        if self.landing(&self.fid).state == LandingState::CannotTell {
            return Ok(head);
        }
        let board = self.board();
        let land = board.get("feature").and_then(|feature| feature.get("land")).and_then(Value::as_str).unwrap_or("manual");
        Ok(if land == "manual" && (self.holds(&tip, &head) || self.tree_of(&tip) == self.tree_of(&head)) { head } else { tip })
    }

    /// What is missing before the requirement may land, with the way on; None when it may. One kind at a time: solving
    /// one can change the content. `proof_tip` is what must be proven, when that is not the tip of the integration branch.
    pub fn unproven(&self, proof_tip: Option<&str>) -> Result<Option<String>, Failure> {
        let integration = self.integration();
        let folder = self.state.join("wt/_int");
        let board = self.board();
        let mut open: Vec<String> = array(&board, "tasks")
            .iter()
            .filter(|task| field(task, "status") != "DONE")
            .map(|task| format!("{} ({})", field(task, "id"), plain(task.get("status").unwrap_or(&Value::Null))))
            .collect();
        // those two never touch its files
        let steps = array(&board, "steps").iter().filter(|step| !matches!(field(step, "role"), "analyst" | "decider"));
        open.extend(steps.map(|step| format!("{}/{} (running)", field(step, "id"), field(step, "role"))));
        if !open.is_empty() {
            return Ok(Some(format!("  not finished: {}\n  Finish them (lbo.sh recover, when nothing works on them any more). A task that is not needed: lbo.sh tasks drop <id>", open.join(", "))));
        }
        let mut tip = self.rev(&format!("refs/heads/{integration}^{{commit}}")).unwrap_or_default();
        if let Some(left) = self.left_out(if tip.is_empty() { "HEAD" } else { &tip }) {
            return Ok(Some(left));
        }
        // no branch: it needed no commit, or was merged by hand. Only what protects data must still be proven, on what is
        // checked out
        let mut data_only = false;
        let mut base = String::new();
        if tip.is_empty() {
            tip = git::run(&self.root, &["rev-parse", "HEAD"])?;
            data_only = true;
        } else {
            base = self.start_of(&integration);
        }
        if !base.is_empty() && self.rev(&format!("{base}^{{commit}}")).is_some() {
            if !self.writes_of().is_empty() {
                let (ok, said) = captured(self.ctx, "diffcheck", &["_int"]);
                if !ok {
                    let lines: Vec<&str> = said.lines().filter(|line| !line.starts_with("WARNING")).collect();
                    return Ok(Some(format!(
                        "  changed files outside its allowed paths and the project's docs:\n{}  Not needed: one task (\"wt\": \"_int\", \"writes\": these files) that puts them back to git show {}:<path>, or deletes new ones.\n  Needed: ask the person (unattended: the Decider, with the id {fid}-files), then: lbo.sh decide --by person {fid}-files \"<question>\" \"APPROVE\" \"<why>\"",
                        indented(&lines.join("\n"), 20),
                        base.get(..9).unwrap_or(&base),
                        fid = self.fid
                    )));
                }
            }
            let (ok, said) = captured(self.ctx, "testdiff", &["all"]);
            if !ok {
                return Ok(Some(format!(
                    "  assertions or tests that existed before were changed or removed:\n{}  Ask the person (unattended: the Decider, with the id {fid}-testdiff), then: lbo.sh decide --by person {fid}-testdiff \"<question>\" \"APPROVE\" \"<why>\"\n  On a no: one task (\"wt\": \"_int\") that restores them",
                    indented(&said, 20),
                    fid = self.fid
                )));
            }
        }
        if let Some(proof_tip) = proof_tip.filter(|tip| !tip.is_empty()) {
            tip = proof_tip.to_string();
        }
        let tree = self.tree_of(&tip);
        let mut list = String::new();
        let mut red = false;
        for check in self.needed_checks() {
            if data_only && !check.data {
                continue;
            }
            let passed = self.passed(&check, &tree, None);
            if passed.ok || passed.waits(&check) || self.baseline_approved(&check, &tip, passed.failed) {
                continue;
            }
            list.push_str(&format!("\n    {}\n      {}", check.run, passed.why));
            red |= passed.failed;
        }
        if list.is_empty() {
            return Ok(None);
        }
        let mut text = format!("  checks that have not passed on exactly this content:{list}\n");
        if !folder.join(".git").exists() {
            text.push_str("  First: lbo.sh wt _int\n");
        } else if let Err(differs) = self.same_content(&self.content(&folder), &tip, &tree) {
            text.push_str(&format!("  First: {} has changes that are not committed, and a check there tests them too:{differs}. One task (\"wt\": \"_int\") that commits them or puts them back\n", folder.display()));
        }
        text.push_str("  Run the remaining checks: lbo.sh verify");
        if red {
            text.push_str(&format!("\n  One that FAILED: Diagnostician, then a fix task (lbo.sh ref closing). When all that fails in it failed before {fid} too: ask the person\n  (unattended: the Decider, with the id {fid}-checks), then: lbo.sh decide --by person {fid}-checks \"<question>\" \"APPROVE\" \"<the tests, and how you know>\"\n  For a check that protects data only the person's own yes counts", fid = self.fid));
        }
        Ok(Some(text))
    }

    /// Not what has landed, or was ended meanwhile.
    pub fn must_prove(&self) -> bool {
        if !self.state.join("backlog.json").is_file() {
            return true;
        }
        self.backlog().is_some_and(|backlog| {
            array(&backlog, "items").iter().all(|item| field(item, "id") != self.fid || (field(item, "status") == "ACTIVE" && !truthy(item.get("checkpoint"))))
        })
    }

    /// Stops the command when something is missing. `refused` says what is not done.
    pub fn prove(&self, refused: &str, proof_tip: Option<&str>) -> Result<(), Failure> {
        match self.unproven(proof_tip)? {
            None => Ok(()),
            Some(missing) => Err(Failure::new(1, format!("{refused} yet. Missing:\n{missing}\n  Then the same command again. If the same thing is missing after that: ask the person; unattended: lbo.sh park \"<reason>\""))),
        }
    }

    /// A line in runs.jsonl for each check that waits, so that the full run can name the landings it covers.
    pub fn record_deferred(&self, commit: &str) -> Result<(), Failure> {
        let file = self.state.join("logs/runs.jsonl");
        let at = git::run(&self.root, &["rev-parse", &format!("{commit}^{{commit}}")])?;
        let tree = self.tree_of(commit);
        for check in self.needed_checks() {
            if !check.deferred || self.passed(&check, &tree, None).ok {
                continue;
            }
            // once, also when a stopped landing is repeated
            let there = records_in(&file).iter().any(|r| {
                r.get("deferred") == Some(&Value::Bool(true)) && field(r, "req") == self.fid && field(r, "commit") == at && field(r, "check") == check.check
            });
            if there {
                continue;
            }
            #[derive(Serialize)]
            struct Deferred<'a> {
                req: &'a str,
                check: &'a str,
                cmd: &'a Option<String>,
                commit: &'a str,
                tree: &'a str,
                start: u64,
                deferred: bool,
            }
            append(&file, &Deferred { req: &self.fid, check: &check.check, cmd: &check.cmd, commit: &at, tree: &tree, start: unix_time(), deferred: true })?;
        }
        Ok(())
    }

    // ---- the full run: checks that landings left for later -----------------------------------------

    /// Is the commit, or what it did, in a branch that is not lbo's own?
    pub fn in_use(&self, commit: &str) -> bool {
        let branches = self.read(&["for-each-ref", "--contains", commit, "--format=%(refname)", "refs/heads"]).unwrap_or_default();
        branches.lines().any(|name| !name.starts_with("refs/heads/lbo/") && !name.starts_with("refs/heads/lbo-old/")) || self.brought_in(commit, "HEAD")
    }

    /// Deferred checks that have not passed since on content that has the landing, one for each check.
    pub fn waiting_checks(&self) -> Vec<Waiting> {
        let file = self.state.join("logs/runs.jsonl");
        let text = fs::read(&file).unwrap_or_default();
        if !String::from_utf8_lossy(&text).contains("\"deferred\":true") {
            return Vec::new();
        }
        let now = self.tree_of("HEAD");
        if now.is_empty() {
            return Vec::new();
        }
        // The last record of each landing of each check.
        let mut rows: BTreeMap<String, BTreeMap<(String, String), Value>> = BTreeMap::new();
        for r in records_in(&file).into_iter().filter(|r| r.get("deferred").is_some()) {
            let key = (field(&r, "req").to_string(), field(&r, "commit").to_string());
            rows.entry(field(&r, "check").to_string()).or_default().insert(key, r);
        }
        let mut waiting = Vec::new();
        let mut n = 0;
        for (listed, landings) in rows {
            let landings: Vec<(String, String)> = landings.into_iter().filter(|(_, r)| truthy(r.get("deferred"))).map(|(key, _)| key).collect();
            if landings.is_empty() {
                continue;
            }
            let check = self.check_line(&Value::from(listed));
            let runs = check.as_ref().map(|check| self.evidence(check)).unwrap_or_default();
            let (mut reqs, mut commits, mut away) = (BTreeSet::new(), Vec::new(), BTreeSet::new());
            let mut here = false;
            for (req, at) in landings {
                let mut red: Vec<&str> = Vec::new();
                let mut passed = false;
                for run in runs.iter().rev() {
                    // the last run first
                    if run.commit.is_empty() || !self.brought_in(&at, &run.commit) || !self.in_use(&run.commit) || self.same_content(&run.tree, &run.commit, &self.tree_of(&run.commit)).is_err() {
                        continue;
                    }
                    if run.rc != 0 {
                        red.push(&run.tree);
                        continue;
                    }
                    if red.iter().any(|failed| self.same_content(failed, &run.commit, &run.tree).is_ok()) {
                        continue;
                    }
                    passed = true;
                    break;
                }
                if passed {
                    continue;
                }
                reqs.insert(req.clone());
                if self.brought_in(&at, "HEAD") {
                    here = true;
                } else {
                    away.insert(req);
                }
                commits.push(at);
            }
            if reqs.is_empty() {
                continue;
            }
            let (mut state, mut log) = ("not run", String::new());
            for run in runs.iter().rev() {
                if self.same_content(&run.tree, &run.commit, &now).is_err() {
                    continue;
                }
                if run.rc != 0 {
                    state = "failed";
                    log = run.log.clone();
                } else if !here {
                    state = "away";
                }
                break;
            }
            n += 1; // each with a log of its own
            let Some(mut check) = check else { continue };
            check.run = check.run.replacen("lbo.sh exec check-1 ", &format!("lbo.sh exec full-{n} "), 1);
            waiting.push(Waiting { check, reqs: reqs.into_iter().collect(), commits, away: away.into_iter().collect(), state, log });
        }
        waiting
    }

    /// Records that the landings of the deferred records for which `applies` are not asked about again.
    pub fn no_longer_deferred(&self, applies: impl Fn(&Value) -> bool, why: &str) -> Result<(), Failure> {
        let file = self.state.join("logs/runs.jsonl");
        let mut last: BTreeMap<(String, String, String), Value> = BTreeMap::new();
        for r in records_in(&file).into_iter().filter(|r| r.get("deferred").is_some()) {
            let key = (field(&r, "check").to_string(), field(&r, "req").to_string(), field(&r, "commit").to_string());
            last.insert(key, r);
        }
        for r in last.values().filter(|r| truthy(r.get("deferred")) && applies(r)) {
            #[derive(Serialize)]
            struct Dropped<'a> {
                req: &'a Value,
                check: &'a Value,
                commit: &'a Value,
                start: u64,
                deferred: bool,
                why: &'a str,
            }
            let value = |name: &str| r.get(name).unwrap_or(&Value::Null);
            append(&file, &Dropped { req: value("req"), check: value("check"), commit: value("commit"), start: unix_time(), deferred: false, why })?;
        }
        Ok(())
    }

    /// For status and report: what waits, in one line each.
    pub fn show_waiting(&self, out: &mut Out) {
        let waiting = self.waiting_checks();
        if waiting.is_empty() {
            return;
        }
        out.say("NOT PASSED YET, deferred to the full run (lbo.sh deferred):");
        for w in waiting {
            let failed = if w.state == "failed" { format!("  FAILED, log: {}", w.log) } else { String::new() };
            let away = if w.away.is_empty() { String::new() } else { format!("  not on this branch: {}", w.away.join(" ")) };
            out.say(format!("  {}  (landed with {}){failed}{away}", w.check.check, w.reqs.join(" ")));
        }
    }

    /// What `close` and `loop` are told about what waits: the values of `--not-passed` and `--not-run`.
    pub fn left_checks(&self) -> Option<(String, String)> {
        let waiting = self.waiting_checks();
        if waiting.is_empty() {
            return None;
        }
        let joined = |only_not_run: bool| {
            let checks = waiting.iter().filter(|w| !only_not_run || w.state == "not run");
            checks.map(|w| w.check.check.as_str()).collect::<Vec<_>>().join("; ")
        };
        Some((joined(false), joined(true)))
    }

    /// The deferred checks of exactly this landing.
    pub fn deferred_at(&self, requirement: &str, commit: &str) -> Vec<String> {
        let mut last: BTreeMap<String, Value> = BTreeMap::new();
        for r in records_in(&self.state.join("logs/runs.jsonl")) {
            if r.get("deferred").is_some() && field(&r, "req") == requirement && field(&r, "commit") == commit {
                last.insert(field(&r, "check").to_string(), r);
            }
        }
        last.into_iter().filter(|(_, r)| r.get("deferred") == Some(&Value::Bool(true))).map(|(check, _)| check).collect()
    }

    /// The listed checks that a full run may prove now (`batch_plan` of controller.sh), each as its record, and whether
    /// one of them is not listed any more. `reconcile` keeps only what a PARTIAL requirement waits for; `wanted` are the
    /// checks that wait.
    pub fn batch_plan(&self, head: &str, reconcile: bool, wanted: &[String]) -> Result<(Vec<Value>, bool), Failure> {
        let mut witnesses: BTreeMap<(String, String, String), Value> = BTreeMap::new();
        for r in records_in(&self.state.join("logs/runs.jsonl")).into_iter().filter(|r| r.get("deferred").is_some()) {
            let key = (field(&r, "req").to_string(), field(&r, "commit").to_string(), field(&r, "check").to_string());
            witnesses.insert(key, r);
        }
        let backlog = self.backlog().unwrap_or(Value::Null);
        let items = array(&backlog, "items");
        let mut plan = Vec::new();
        let mut unlisted = false;
        for ((req, at, check), record) in witnesses.into_iter().filter(|(_, r)| r.get("deferred") == Some(&Value::Bool(true))) {
            if !self.holds(&at, head) && self.tree_of(&at) != self.tree_of(head) {
                continue;
            }
            if !items.iter().any(|item| field(item, "id") == req && matches!(field(item, "status"), "DONE" | "PARTIAL")) {
                continue;
            }
            let waits_for_it = items.iter().any(|item| {
                let pair = json!({"check": check, "landing": at});
                field(item, "id") == req && field(item, "status") == "PARTIAL" && array(item, "missing").iter().any(|line| line.get("deferred") == Some(&pair))
            });
            if reconcile && !waits_for_it {
                continue;
            }
            let tree = self.tree_of(&at);
            if tree.is_empty() {
                continue;
            }
            if field(&record, "tree") != tree {
                return Err(Failure::new(1, format!("batch refused: invalid landing tree for {req} and {check}")));
            }
            let reverify = items.iter().find(|item| field(item, "id") == req).map(|item| strings(item, "reverify")).unwrap_or_default();
            let listed = items.iter().any(|item| (field(item, "id") == req || reverify.iter().any(|id| id == field(item, "id"))) && strings(item, "checks").contains(&check));
            if !listed {
                // Never run it, but let the other checks go on. Nobody waits for one that has passed since.
                if wanted.contains(&check) || waits_for_it {
                    eprintln!("not run: {req} has a deferral for a check that it does not list any more: {check}. List it again, or: lbo.sh deferred drop <n> \"<why>\"");
                    unlisted = true;
                }
                continue;
            }
            plan.push(record);
        }
        Ok((plan, unlisted))
    }

    /// What a run of the check covers in a plan: for each requirement its landings (`batch_covered`).
    pub fn batch_covered(&self, check: &Check, plan: &[Value]) -> Value {
        let mut covered: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for r in plan {
            let same_command = r.get("cmd").and_then(Value::as_str) == check.cmd.as_deref();
            let old_record = matches!(r.get("cmd"), None | Some(Value::Null)) && check.wrapped && matches!(r.get("repeat"), None | Some(Value::Null));
            if field(r, "check") == check.check && (same_command || old_record) {
                covered.entry(field(r, "req").to_string()).or_default().push(json!({"landing": r.get("commit"), "check": r.get("check")}));
            }
        }
        json!(covered)
    }

    /// Records the deferred checks that completed runs on exactly what is checked out have proven. The caller holds the
    /// state lock.
    pub fn batch_reconcile(&self, out: &mut Out) -> Result<(), Failure> {
        let head = git::run(&self.root, &["rev-parse", "HEAD"])?;
        let tree = self.tree_of(&head);
        let (plan, _) = self.batch_plan(&head, true, &[])?;
        let checks: BTreeSet<&str> = plan.iter().map(|r| field(r, "check")).collect();
        for listed in checks {
            let Some(check) = self.check_line(&Value::from(listed)) else { continue };
            if !self.passed(&check, &tree, Some((&head, true))).ok {
                continue;
            }
            let covered = self.batch_covered(&check, &plan).to_string();
            let mut text = String::new();
            let _ = front::internal(self.ctx, &self.project(), "backlog", &[], &["record-batch".to_string(), covered], &mut text)?;
            out.text(&text);
        }
        Ok(())
    }

    /// After a landing or a full run: brings the deferred checks up to date (`reconcile_checks`).
    pub fn reconcile_checks(&self, out: &mut Out) {
        let backlog = fs::read(self.state.join("backlog.json")).unwrap_or_default();
        if !String::from_utf8_lossy(&backlog).contains("\"deferred\": {") {
            return;
        }
        // What it cannot settle stays PARTIAL for `batch`; the landing or the full run that asks has happened already.
        if let Err(failure) = self.batch_reconcile(out) {
            if !failure.message.is_empty() {
                eprintln!("lbo: {}", failure.message);
            }
            eprintln!("the deferred checks could not be brought up to date; run: lbo.sh batch");
        }
    }

    // ---- what the proof does not cover -------------------------------------------------------------

    /// The numbers of the acceptance lines whose own check has passed on the commit, each with a space before it:
    /// acceptance requires its own passing check or person.
    pub fn met_lines(&self, commit: &str) -> String {
        let tree = self.tree_of(commit);
        let mut met = String::new();
        if tree.is_empty() {
            return met;
        }
        let backlog = self.backlog().unwrap_or(Value::Null);
        for item in array(&backlog, "items").iter().filter(|item| field(item, "id") == self.fid) {
            for (at, line) in array(item, "accept").iter().enumerate() {
                let Some(proof) = line.as_object().and_then(|line| line.get("proof")).filter(|proof| truthy(Some(proof))) else { continue };
                if proof.as_str() == Some("person") {
                    continue;
                }
                if self.check_line(proof).is_some_and(|check| self.passed(&check, &tree, None).ok) {
                    met.push_str(&format!(" {}", at + 1));
                }
            }
        }
        met
    }

    /// What the proof of the landed commit does not cover, without stopping anything.
    pub fn proof_note(&self, commit: &str, out: &mut Out) {
        let tree = self.tree_of(commit);
        if tree.is_empty() {
            return;
        }
        let needed = self.needed_checks();
        if needed.is_empty() {
            out.say(format!("note: {} lists no checks, so nothing shows that it works", self.fid));
            return;
        }
        for check in needed.iter().filter(|check| check.deferred) {
            if !self.passed(check, &tree, None).ok {
                out.say(format!("deferred to the full run, not passed: {}", check.check));
            }
        }
        if let Some(decisions) = self.decisions() {
            let ids = ["files", "checks", "testdiff"].map(|kind| format!("{}-{kind}", self.fid));
            let last: BTreeMap<&str, &Value> = decisions.iter().map(|d| (field(d, "id"), d)).collect();
            for (id, d) in last {
                if ids.iter().any(|own| own == id) && field(d, "by") != "person" && is_approve(field(d, "decision")) {
                    let value = |name: &str| plain(d.get(name).unwrap_or(&Value::Null));
                    out.say(format!("approved in your name, not by you: {id}, by {}: {}", value("by"), value("why")));
                }
            }
        }
        let records = records_in(&self.state.join("logs/runs.jsonl"));
        let passing: Vec<&Value> = records.iter().filter(|r| field(r, "req") == self.fid && r.get("rc").and_then(Value::as_f64) == Some(0.0)).collect();
        let ran: BTreeSet<(&str, &str)> = passing.iter().filter(|r| !field(r, "tree").is_empty()).map(|r| (field(r, "tree"), field(r, "commit"))).collect();
        let trees: HashSet<&str> = ran.into_iter().filter(|(ran_on, at)| self.same_content(ran_on, at, &tree).is_ok()).map(|(ran_on, _)| ran_on).collect();
        let unsaved: BTreeSet<String> = passing
            .iter()
            .filter(|r| trees.contains(field(r, "tree")))
            .flat_map(|r| strings(r, "unsaved"))
            .filter_map(|line| line.strip_prefix("?? ").map(String::from))
            .collect();
        let left: Vec<String> = unsaved.into_iter().filter(|file| !self.by_check(file)).take(5).collect();
        if !left.is_empty() {
            out.say(format!("note: these files are not in git, but were there when its checks passed: {}. If the code needs one, it is missing now", left.join(", ")));
        }
    }
}
