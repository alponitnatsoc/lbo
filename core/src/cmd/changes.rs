//! `diff`, `diffcheck` and `commit`: what a requirement or task changed, and committing only what it may change.

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};

use serde_json::Value;

use crate::context::{Ctx, Project};
use crate::folders::Folders;
use crate::landing::Repo;
use crate::model::{self, Decision, text};
use crate::out::Out;
use crate::{Failure, content, decisions, git, looks, process};

/// jq's `//`.
fn given(value: Option<&Value>) -> Option<&Value> {
    value.filter(|value| !matches!(value, Value::Null | Value::Bool(false)))
}

/// The board as the shell reads it: one folder, its active feature and its tasks.
pub struct Work {
    pub project: Project,
    pub board: Value,
    /// `.feature.id // empty`
    pub id: String,
}

impl Work {
    pub fn read(project: Project) -> Result<Work, Failure> {
        let board: Value = model::read(&project.board())?;
        let id = given(board.pointer("/feature/id")).map(text).unwrap_or_default();
        Ok(Work { project, board, id })
    }

    pub fn tasks(&self) -> impl Iterator<Item = &Value> {
        self.board.get("tasks").and_then(Value::as_array).into_iter().flatten()
    }

    pub fn base(&self) -> String {
        given(self.board.pointer("/feature/base")).map(text).unwrap_or_default()
    }

    pub fn integration(&self) -> String {
        format!("lbo/{}/integration", self.id)
    }

    /// The branch of a worktree (`branch_of`).
    pub fn branch_of(&self, worktree: &str) -> String {
        if worktree == "_int" { self.integration() } else { format!("lbo/{}/{worktree}", self.id) }
    }

    /// The worktree of a task; a name that is no task is one itself (`wt_of`).
    pub fn worktree_of(&self, task: &str) -> String {
        let row = self.tasks().find(|row| row.get("id").and_then(Value::as_str) == Some(task));
        row.and_then(|row| given(row.get("wt")).or_else(|| given(row.get("id")))).map_or_else(|| task.to_string(), text)
    }

    pub fn holds(&self, commit: &str, of: &str) -> bool {
        git::ok(&self.project.root, &["merge-base", "--is-ancestor", commit, of])
    }

    pub fn is_commit(&self, name: &str) -> bool {
        let asked = format!("{name}^{{commit}}");
        git::ok(&self.project.root, &["rev-parse", "-q", "--verify", &asked])
    }

    /// The commit the requirement's own changes are compared with (`start_of`): after main was merged in, that is main.
    pub fn start_of(&self, integration: &str) -> String {
        let root = &self.project.root;
        let base = self.base();
        let at = git::read(root, &["merge-base", "HEAD", integration]).unwrap_or_default();
        let tip = git::read(root, &["rev-parse", integration]).unwrap_or_default();
        if !base.is_empty() && !at.is_empty() && at != tip && self.holds(&base, &at) { at } else { base }
    }

    fn last_decision(&self, what: &str) -> Result<Option<Decision>, Failure> {
        let folders = Folders { home: PathBuf::new(), project: self.project.state.clone(), lane: self.project.state.clone(), root: self.project.root.clone() };
        let id = format!("{}-{what}", self.id);
        Ok(decisions::all(&folders)?.into_iter().rev().find(|decision| decision.id.as_deref() == Some(&id)))
    }

    /// The tip of the integration branch when the last decision `<feature>-<what>` said APPROVE; empty otherwise. Changed
    /// tests are approved by the person, or by a Decider or second model that ran. The orchestrator never approves them in
    /// the person's name, whether they are there or not.
    ///
    /// With nobody there, how much is at stake is worked out again on the work as it is now (`Repo::look_missing`).
    pub fn approved(&self, ctx: &Ctx, what: &str) -> Result<String, Failure> {
        let counts = |yes: &Decision| yes.is_yes() && (what != "testdiff" || decisions::is_separate(yes));
        let counts = |yes: &Decision| counts(yes) && !looks::waits_for_look(yes) && (yes.is_by_person() || looks::reserved(&self.project.state, &self.id, what).is_none());
        let Some(yes) = self.last_decision(what)?.filter(counts) else { return Ok(String::new()) };
        if Repo::new(ctx, &self.project)?.look_missing(&yes)?.is_some() {
            return Ok(String::new());
        }
        Ok(yes.tip.unwrap_or_default())
    }

    /// Who said that yes, for a message (`yes_by`).
    pub fn yes_by(&self, what: &str) -> Result<String, Failure> {
        let last = self.last_decision(what)?.unwrap_or_default();
        if last.is_by_person() {
            return Ok("by the person".to_string());
        }
        let by = last.by.unwrap_or_else(|| "an agent".to_string());
        Ok(format!("in the person's name by {by}: {}", last.why.unwrap_or_else(|| "null".to_string())))
    }
}

/// What git printed on standard output, whether it failed or not; its messages are dropped.
fn printed(folder: &Path, args: &[&str]) -> Vec<u8> {
    git::command(folder, args).stdin(Stdio::null()).stderr(Stdio::null()).output().map(|answer| answer.stdout).unwrap_or_default()
}

/// The names that differ, each on a line; None when git cannot compare. Its message is shown when `loud`.
fn names_between(root: &Path, from: &str, to: &str, loud: bool) -> Option<Vec<u8>> {
    let range = format!("{from}...{to}");
    let mut command = git::command(root, &["-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", &range]);
    command.stderr(if loud { Stdio::inherit() } else { Stdio::null() });
    let answer = command.output().ok()?;
    answer.status.success().then_some(answer.stdout)
}

fn lines(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|byte| *byte == b'\n').filter(|line| !line.is_empty())
}

pub fn diff(ctx: &Ctx, out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let board: Value = model::read(&project.board())?;
    let field = |name: &str| board.get("feature").and_then(|feature| feature.get(name)).map_or_else(|| "null".to_string(), text);
    let (id, base) = (field("id"), field("base"));
    let file = project.state.join("findings").join(format!("{id}.diff"));
    let into = fs::File::create(&file).map_err(|e| Failure::new(1, format!("cannot write {}: {e}", file.display())))?;
    let range = format!("{base}...lbo/{id}/integration");
    let status = git::command(&project.root, &["diff", &range]).stdout(into).status();
    let status = status.map_err(|e| Failure::new(127, format!("cannot run git: {e}")))?;
    if !status.success() {
        return Ok(ExitCode::from(u8::try_from(process::exit_code(status)).unwrap_or(1)));
    }
    let count = fs::read(&file).unwrap_or_default().iter().filter(|byte| **byte == b'\n').count();
    out.say(format!("{} ({count} lines)", file.display()));
    Ok(ExitCode::SUCCESS)
}

/// The files outside that were there at a yes, and have not changed after it: what changed then has none.
struct Outside {
    approved: Vec<u8>,
    since: Vec<u8>,
}

impl Outside {
    fn of(root: &Path, from: &str, yes: &str, to: &str) -> Outside {
        if yes.is_empty() {
            return Outside { approved: Vec::new(), since: Vec::new() };
        }
        let since = printed(root, &["-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", yes, to, "--"]);
        Outside { approved: names_between(root, from, yes, false).unwrap_or_default(), since }
    }

    fn was_there(&self, file: &[u8]) -> bool {
        lines(&self.approved).any(|known| known == file)
    }

    fn covers(&self, file: &[u8]) -> bool {
        self.was_there(file) && !lines(&self.since).any(|changed| changed == file)
    }
}

/// Did the requirement change files outside its paths, and is the yes that was given at this commit to all of them?
pub fn rests_on(work: &Work, yes: &str) -> bool {
    let to = work.integration();
    let from = work.start_of(&to);
    let patterns = content::patterns(&work.project);
    let changed = names_between(&work.project.root, &from, &to, false).unwrap_or_default();
    let outside: Vec<&[u8]> = lines(&changed).filter(|file| !content::in_paths(file, &patterns)).collect();
    let known = Outside::of(&work.project.root, &from, yes, &to);
    !outside.is_empty() && outside.iter().all(|file| known.covers(file))
}

pub fn diffcheck(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let given_id = args.first().filter(|id| !id.is_empty()).ok_or_else(|| Failure::new(1, "usage: lbo.sh diffcheck <task|_int>   The whole requirement, and serial tasks: lbo.sh diffcheck _int"))?;
    let work = Work::read(ctx.project()?)?;
    if work.id.is_empty() {
        return Err(Failure::new(1, "no active feature"));
    }
    let (root, fid) = (work.project.root.clone(), work.id.clone());
    // Requirements list their own id for "the whole requirement".
    let mut id = given_id.as_str();
    if id == fid && work.tasks().all(|task| task.get("id").and_then(Value::as_str) != Some(id)) {
        id = "_int";
    }
    let mut from = work.integration();
    let worktree = work.worktree_of(id);
    let mut to = work.branch_of(&worktree);
    let folder = work.project.state.join("wt").join(&worktree);
    if folder.is_dir() && !printed(&folder, &["status", "--porcelain"]).is_empty() {
        out.say(format!("WARNING: uncommitted changes in {}", folder.display()));
    }
    let patterns;
    if id == "_int" {
        // The whole requirement: everything on integration since the base.
        to = from.clone();
        if work.base().is_empty() {
            return Err(Failure::new(1, format!("{fid} has no base commit on the board; nothing was checked")));
        }
        from = work.start_of(&to);
        patterns = content::patterns(&work.project);
    } else {
        if worktree == "_int" {
            return Err(Failure::new(1, format!("{id} is a serial task: it has no branch of its own, its work is on {from}. Use: lbo.sh diffcheck _int")));
        }
        // Every task that worked on this branch.
        let mine = work.tasks().filter(|task| given(task.get("wt")).or_else(|| task.get("id")).map(text).as_deref() == Some(&worktree));
        let writes = mine.flat_map(|task| task.get("writes").and_then(Value::as_array).into_iter().flatten());
        patterns = writes.map(text).collect::<Vec<_>>().join("\n");
    }
    // git's error would look like "no file was changed".
    for name in [&from, &to] {
        if !work.is_commit(name) {
            return Err(Failure::new(1, format!("no branch or commit {name}; usage: lbo.sh diffcheck <task|_int>   (_int: serial tasks and the whole requirement)")));
        }
    }
    let changed = names_between(&root, &from, &to, true)
        .ok_or_else(|| Failure::new(1, format!("git could not compare {from} with {to}; nothing was checked")))?;
    // The files outside that were there when the person or the Decider said APPROVE.
    let yes = if id == "_int" { work.approved(ctx, "files")? } else { String::new() };
    let known = Outside::of(&root, &from, &yes, &to);
    let (mut bad, mut count) = (false, 0);
    for file in lines(&changed) {
        count += 1;
        if content::in_paths(file, &patterns) {
            continue;
        }
        let name = String::from_utf8_lossy(file);
        if known.covers(file) {
            out.say(format!("approved in {fid}-files: {name}   ({})", work.yes_by("files")?));
        } else {
            out.say(format!("OUTSIDE: {name}{}", if known.was_there(file) { "   (changed after the yes to it)" } else { "" }));
            bad = true;
        }
    }
    if bad {
        return Ok(ExitCode::from(1));
    }
    out.say(format!("OK: {count} files, all inside Allowed Write Paths"));
    Ok(ExitCode::SUCCESS)
}

const COMMIT_USAGE: &str = "usage: lbo.sh commit <task> \"<message>\" [--executable <file>...]";

/// Workers commit through this, not git: a headless session may refuse git in another folder, and here the branch and
/// the files are checked. Nothing outside the task's Allowed Write Paths is committed.
pub fn commit(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let usage = || Failure::new(1, COMMIT_USAGE);
    let die = |message: String| Failure::new(1, message);
    let id = args.first().filter(|id| !id.is_empty()).ok_or_else(usage)?;
    let project = ctx.project()?;
    let message = args.get(1).filter(|message| !message.is_empty()).ok_or_else(usage)?;
    let mut executables = args.get(2..).unwrap_or_default();
    if !executables.is_empty() {
        executables = match executables.split_first() {
            Some((first, rest)) if first == "--executable" && !rest.is_empty() => rest,
            _ => return Err(usage()),
        };
    }
    let work = Work::read(project)?;
    let row = work.tasks().find(|task| task.get("id").and_then(Value::as_str) == Some(id));
    let row = row.ok_or_else(|| die(format!("no task {id} on the board")))?;
    if row.get("status").and_then(Value::as_str) != Some("IN_PROGRESS") {
        return Err(die(format!("{id} is not IN_PROGRESS; only a running task can commit")));
    }
    let worktree = given(row.get("wt")).map_or_else(|| id.clone(), text);
    let folder = work.project.state.join("wt").join(&worktree);
    let branch = work.branch_of(&worktree);
    if !folder.is_dir() {
        return Err(die(format!("{id} has no worktree")));
    }
    if git::read(&folder, &["symbolic-ref", "-q", "--short", "HEAD"]).as_deref() != Some(&branch) {
        return Err(die(format!("the worktree is not on {branch}; nothing was committed")));
    }
    let writes = row.get("writes").and_then(Value::as_array).into_iter().flatten();
    let patterns = writes.map(text).collect::<Vec<_>>().join("\n");
    let real = fs::canonicalize(&folder).map_err(|e| die(format!("cannot open {}: {e}", folder.display())))?;
    let mut exe: Vec<&str> = Vec::new();
    for file in executables {
        // A link anywhere in the path could lead to a file outside the worktree.
        let within = |text: &str, top: &Path| text.strip_prefix(&format!("{}/", top.display())).map(str::to_string);
        let x = within(file, &folder).unwrap_or_else(|| file.clone());
        let x = within(&x, &real).unwrap_or(x);
        let slashed = format!("/{x}/");
        if ["//", "/./", "/../"].iter().any(|part| slashed.contains(part)) {
            return Err(die(format!("{file} is not the path of a file in the worktree; nothing was committed")));
        }
        if !content::in_paths(x.as_bytes(), &patterns) {
            return Err(die(format!("{file} is outside the Allowed Write Paths of {id}; nothing was committed")));
        }
        let path = folder.join(&x);
        let regular = fs::symlink_metadata(&path).is_ok_and(|about| about.is_file());
        let parent = path.parent().and_then(|parent| fs::canonicalize(parent).ok());
        if !regular || parent.as_deref() != real.join(&x).parent() {
            return Err(die(format!("{file} is not a regular file in the worktree; nothing was committed")));
        }
        let given_as = file.get(file.len().saturating_sub(x.len())..).unwrap_or_default();
        exe.push(given_as);
    }
    let status = printed(&folder, &["status", "--porcelain", "-z", "--no-renames", "--untracked-files=all"]);
    let (mut files, mut outside): (Vec<&[u8]>, Vec<&[u8]>) = (Vec::new(), Vec::new());
    for line in status.split(|byte| *byte == 0).filter(|line| !line.is_empty()) {
        let file = line.get(3..).unwrap_or_default();
        if content::in_paths(file, &patterns) {
            files.push(file);
        } else if !line.starts_with(b"??") {
            outside.push(file); // untracked files outside are build output
        }
    }
    let all: Vec<&[u8]> = files.iter().copied().chain(exe.iter().map(|x| x.as_bytes())).collect();
    let mut count = 0;
    if !all.is_empty() {
        // Start from an empty index, so nothing staged earlier slips in.
        if !shown(&folder, &["reset", "-q"]) || !add(&folder, &all) {
            return Err(die("git refused the commit".to_string()));
        }
        if !exe.is_empty() {
            // In git first: when it refuses a file, the worktree keeps its mode.
            let mut words = vec!["update-index", "--chmod=+x", "--"];
            words.extend(&exe);
            let marked = shown(&folder, &words)
                && process::command("chmod").arg("+x").args(exe.iter().map(|x| format!("./{x}"))).current_dir(&folder).status().is_ok_and(|s| s.success());
            if !marked {
                return Err(die("could not make the files executable; nothing was committed".to_string()));
            }
        }
        count = lines(&printed(&folder, &["diff", "--cached", "--name-only", "--no-renames"])).count();
    }
    if count > 0 {
        if !shown(&folder, &["commit", "-q", "-m", message]) {
            return Err(die("git refused the commit".to_string()));
        }
        let last = git::read(&folder, &["log", "-1", "--format=%h %s"]).unwrap_or_default();
        out.say(format!("committed {count} files on {branch}: {last}"));
    }
    for file in &outside {
        out.raw("NOT COMMITTED, outside Allowed Write Paths: ");
        out.bytes(file);
        out.raw("\n");
    }
    if count == 0 {
        return Err(die(format!("nothing to commit inside the Allowed Write Paths of {id}")));
    }
    Ok(ExitCode::SUCCESS)
}

/// git with what it says shown; whether it succeeded.
fn shown(folder: &Path, args: &[&str]) -> bool {
    git::command(folder, args).status().is_ok_and(|status| status.success())
}

fn add(folder: &Path, files: &[&[u8]]) -> bool {
    let mut command = git::command(folder, &["--literal-pathspecs", "add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"]);
    let Ok(mut child) = command.stdin(Stdio::piped()).spawn() else { return false };
    let mut list = Vec::new();
    for file in files {
        list.extend_from_slice(OsStr::from_bytes(file).as_bytes());
        list.push(0);
    }
    let sent = child.stdin.take().is_some_and(|mut input| input.write_all(&list).is_ok());
    child.wait().is_ok_and(|status| status.success()) && sent
}
