//! The driver's own lbo in an unattended loop: a second home with its own records, and a clone with its own git data, in a
//! folder that no session can write (`desk::folder_of`). What decides about a landing is in there. The driver runs the
//! ordinary lbo commands on it, with the checks in their sandbox, and only then moves the person's branch.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::{Driver, Step, check, env, fail, warn};
use crate::context::{Ctx, Project};
use crate::desk::{REQUESTS, folder_of};
use crate::examples::{already_work, already_works};
use crate::landing::{Repo, array, field, stop_at, strings};
use crate::folders::{Folders, is_plain_name};
use crate::model::{self, Backlog, Item, ItemStatus, Parked};
use crate::proof::{append, records_in};
use crate::store::{Change, Store};
use crate::{Failure, check_sandbox, git, lock, looks, one_worktree, process, sys};

/// A request of a session is a small file.
const LARGEST: u64 = 1 << 20;
/// How many requests one session may make, and how many of them may cost a model call.
const REQUESTS_MOST: usize = 200;
const CALLS_MOST: usize = 30;

pub struct Desk {
    pub folder: PathBuf,
    pub home: PathBuf,
    pub repo: PathBuf,
    /// The state folder of the clone, in `home`.
    pub state: PathBuf,
    /// The person's branch, and where the driver knows it to be.
    pub on: String,
    pub at: String,
    /// Of this session.
    seen: BTreeSet<String>,
    calls: usize,
}

/// What the session gets back. `park` is the reason for which the requirement is set aside, if it is.
#[derive(Default)]
pub struct Reply {
    pub code: u8,
    pub said: String,
    pub more: Map<String, Value>,
}

impl Reply {
    pub fn no(said: impl Into<String>) -> Reply {
        Reply { code: 1, said: said.into(), more: Map::new() }
    }

    pub fn yes(said: impl Into<String>) -> Reply {
        Reply { code: 0, said: said.into(), more: Map::new() }
    }

    pub fn park(reason: &str, said: impl Into<String>) -> Reply {
        let mut reply = Reply::no(said);
        reply.more.insert("park".to_string(), json!(reason));
        reply
    }
}

/// The branch that is checked out, and its commit, from git's files alone: it is asked every second.
pub fn head_of(git_dir: &Path, root: &Path) -> Option<(String, String)> {
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let name = head.trim_end().strip_prefix("ref: ")?.to_string();
    let on = name.strip_prefix("refs/heads/")?.to_string();
    let is_commit = |text: &str| text.len() >= 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    let loose = fs::read_to_string(git_dir.join(&name)).ok().map(|text| text.trim_end().to_string());
    let at = loose.filter(|at| is_commit(at)).or_else(|| git::read(root, &["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")]))?;
    Some((on, at))
}

fn short(commit: &str) -> &str {
    commit.get(..9).unwrap_or(commit)
}

fn private(folder: &Path) -> Result<(), String> {
    let made = fs::DirBuilder::new().recursive(true).mode(0o700).create(folder);
    made.map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    if folder.symlink_metadata().is_ok_and(|about| about.is_dir()) { Ok(()) } else { Err(format!("{} is no folder of its own", folder.display())) }
}

/// Copies the plain files of a folder, and of the folders in it. Links are left out.
fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(from).into_iter().flatten().flatten() {
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
            copy_all(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::create_dir_all(to)?;
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Before anything is taken: the folder, and a sandbox for checks that refuses what it has to. Err says why not.
pub fn probe(ctx: &Ctx, state: &Path, root: &Path, git_dir: &Path) -> Result<PathBuf, String> {
    let folder = folder_of(&ctx.home, state);
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    private(&folder)?;
    let folder = real(&folder);
    // A session writes in these, so it could move the folder away.
    let holds = |open: &&Path| folder.starts_with(real(open));
    if let Some(open) = [root, git_dir, &ctx.home].iter().find(|open| holds(open)) {
        return Err(format!("the driver keeps its own records in {}, and a session may write in {}. Use an LBO_HOME outside it", folder.display(), open.display()));
    }
    let temp = std::env::temp_dir();
    if env("LBO_CMD").is_none() && let Some(open) = [Path::new("/tmp"), Path::new("/var/tmp"), &temp].iter().find(|open| holds(open)) {
        let _ = warn(format!("loop: the driver's own records are in {}. Sessions may write beside it in {}: keep LBO_HOME out of temporary folders for real work", folder.display(), open.display()));
    }
    check_sandbox::prepare(&folder, &[root, git_dir, &ctx.home]).map_err(|failure| failure.message)?;
    match check_sandbox::refused(&folder) {
        Ok(None) => Ok(folder),
        Ok(Some(why)) => {
            let way = if cfg!(target_os = "macos") { "lbo-loop itself may run inside another sandbox: start it in a terminal of your own" } else { "Install bubblewrap (bwrap), and allow unprivileged user namespaces for it" };
            Err(format!("before a landing lbo-loop runs the checks itself, in a sandbox, and this computer has none that works: {why}. {way}"))
        }
        Err(failure) => Err(failure.message),
    }
}

impl Desk {
    /// `git` in the driver's clone.
    pub fn git(&self, folder: &Path, args: &[&str]) -> Command {
        let mut command = git::command(folder, args);
        command.stdin(Stdio::null());
        command
    }

    pub fn read(&self, args: &[&str]) -> Option<String> {
        process::read(&mut self.git(&self.repo, args))
    }

    /// Runs git and gives its output, or what it said was wrong.
    fn run(&self, folder: &Path, args: &[&str]) -> Result<String, String> {
        let answer = self.git(folder, args).output().map_err(|e| format!("cannot run git: {e}"))?;
        if answer.status.success() {
            return Ok(String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string());
        }
        Err(format!("git {} failed in the driver's clone: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&answer.stderr).trim()))
    }

    /// Brings a branch of the project into the clone. Git works out each object's name again from what it gets.
    pub fn fetch(&self, git_dir: &Path, from: &str, to: &str) -> Result<String, String> {
        let source = git_dir.display().to_string();
        let mut command = self.git(&self.repo, &["fetch", "-q", "--no-tags", "--force", "--no-recurse-submodules", "--no-write-fetch-head", &source, &format!("+refs/heads/{from}:{to}")]);
        // the one transport that stays on this computer
        let answer = command.env("GIT_ALLOW_PROTOCOL", "file").output().map_err(|e| format!("cannot run git: {e}"))?;
        if !answer.status.success() {
            return Err(format!("git could not bring {from} into the driver's clone: {}", String::from_utf8_lossy(&answer.stderr).trim()));
        }
        self.run(&self.repo, &["rev-parse", "-q", "--verify", &format!("{to}^{{commit}}")])
    }

    pub fn folders(&self) -> Folders {
        Folders { home: self.home.clone(), ..looks::folders_of(&self.state, &self.repo) }
    }

    pub fn board(&self) -> Value {
        model::read(&self.state.join("board.json")).unwrap_or_default()
    }

    pub fn item(&self, id: &str) -> Option<Item> {
        Backlog::read(&self.folders()).ok().flatten()?.item(id).cloned()
    }

    /// Changes one requirement in the driver's own backlog.
    pub fn set_item(&self, id: &str, change: impl FnOnce(&mut Item)) -> Result<(), Failure> {
        change_item(&self.folders(), id, change)
    }

    pub fn record(&self, name: &str, line: &Value) -> Result<(), Failure> {
        append(&self.folder.join(name), line)
    }

    pub fn records(&self, name: &str) -> Vec<Value> {
        records_in(&self.folder.join(name))
    }

    /// Did the driver land this requirement? A landing that was cut off counts when its whole commit is on the branch.
    pub fn has_landed(&self, root: &Path, id: &str) -> bool {
        let last = self.records("landings.jsonl").into_iter().rfind(|line| field(line, "req") == id);
        last.is_some_and(|last| {
            let on_branch = || git::ok(root, &["merge-base", "--is-ancestor", field(&last, "commit"), &format!("refs/heads/{}", field(&last, "on"))]);
            field(&last, "state") == "landed" || (field(&last, "state") == "begun" && on_branch())
        })
    }

    /// The command that runs lbo on the driver's own records.
    fn lbo(&self, here: &Path, args: &[&str]) -> Command {
        let mut command = process::command(here.join("lbo.sh"));
        command.args(args).current_dir(&self.repo).env("LBO_HOME", &self.home).env(git::DRIVER, self.repo.join(".git")).env(check_sandbox::MARK, &self.folder);
        command.env("LBO_LOOP_SESSION", "1").env("PWD", &self.repo).stdin(Stdio::null());
        for name in ["LBO_OWNER_PID", "LBO_OWNER_NS", one_worktree::MARK, crate::desk::MARK, "LBO_LOCK"] {
            command.env_remove(name);
        }
        command
    }
}

pub fn change_item(folders: &Folders, id: &str, change: impl FnOnce(&mut Item)) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let mut backlog = Backlog::read(folders)?.unwrap_or_default();
    if let Some(item) = backlog.item_mut(id) {
        change(item);
    }
    store.save(Change::default().json(folders.backlog(), &backlog)?)
}

pub fn park_item(item: &mut Item, reason: &str) {
    let now = crate::time::Seconds::now().0.floor();
    let other = Map::from_iter([("at".to_string(), json!(model::number(now))), ("branch".to_string(), json!(format!("lbo/{}/integration", item.id)))]);
    item.status = Some(ItemStatus::Parked);
    item.parked = Some(Parked { reason: Some(reason.to_string()), other });
    item.checkpoint = None;
    item.missing.clear();
}

fn has_ended(item: &Item) -> bool {
    matches!(item.status, Some(ItemStatus::Done | ItemStatus::Partial)) || item.checkpoint.is_some()
}

impl Driver<'_> {
    fn local(&self) -> Folders {
        Folders { home: self.ctx.home.clone(), ..looks::folders_of(&self.setup.state, &self.root()) }
    }

    pub(super) fn root(&self) -> PathBuf {
        self.ctx.root().unwrap_or_default()
    }

    /// Sets the driver's own records up as the person left things: they start the loop, so what is there now is theirs.
    pub(super) fn open_desk(&mut self) -> Step {
        let Some(folder) = self.desk_folder.clone() else { return Ok(()) };
        let root = self.root();
        let Some((on, at)) = head_of(Path::new(&self.setup.git_dir), &root) else {
            return fail(2, "loop: --unattended lands on the checked-out branch, and there is none with a commit here. Check one out first");
        };
        let desk = self.made_desk(folder, &root, on, at).or_else(|why| fail(2, format!("loop: cannot set up the driver's own records: {why}")))?;
        // A loop that was cut off did not look at what its last session left.
        let was_cut_off = desk.folder.join("running").exists();
        let old: Vec<Value> = if was_cut_off { array(&model::read(&desk.folder.join("known.json")).unwrap_or_default(), "items").to_vec() } else { Vec::new() };
        self.desk = Some(desk);
        if was_cut_off {
            self.audit(&old)?;
        }
        self.snapshot().or_else(|why| fail(2, format!("loop: cannot copy the backlog to the driver's own records: {why}")))?;
        Ok(())
    }

    fn made_desk(&self, folder: PathBuf, root: &Path, on: String, at: String) -> Result<Desk, String> {
        let text = |failure: Failure| failure.message;
        let io = |e: std::io::Error| e.to_string();
        for name in ["home", "answers", "tmp", "helper/logs", "helper/home"] {
            private(&folder.join(name))?;
        }
        let (home, repo) = (folder.join("home"), folder.join("repo"));
        if !repo.join(".git").is_dir() {
            let mut init = process::command("git");
            init.args(["init", "-q", "--template=", "-b", &on]).arg(&repo).env_remove(git::DRIVER).stdin(Stdio::null());
            let made = init.output().map_err(io)?;
            if !made.status.success() {
                return Err(String::from_utf8_lossy(&made.stderr).trim().to_string());
            }
        }
        for name in ["config.json", ".config-overrides"] {
            match fs::copy(self.ctx.home.join(name), home.join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(e)),
                _ => {}
            }
        }
        git::guard_own(&folder, &repo.join(".git"));
        let mut desk = Desk { folder, home, repo, state: PathBuf::new(), on, at, seen: BTreeSet::new(), calls: 0 };
        for name in ["user.name", "user.email"] {
            if let Some(value) = git::read(root, &["config", name]).filter(|value| !value.is_empty()) {
                desk.run(&desk.repo, &["config", name, &value])?;
            }
        }
        self.bring_main(&desk)?;
        let said = desk.lbo(&self.here, &["path"]).stderr(Stdio::piped()).output().map_err(io)?;
        if !said.status.success() {
            return Err(String::from_utf8_lossy(&said.stderr).trim().to_string());
        }
        desk.state = PathBuf::from(String::from_utf8_lossy(&said.stdout).trim_end());
        // The whole log only once: what a session adds to it later is never taken over (`desk::passing_on`).
        let (mine, theirs) = (desk.state.join("decisions.jsonl"), self.setup.state.join("decisions.jsonl"));
        if !mine.exists() && theirs.is_file() {
            fs::copy(theirs, mine).map_err(io)?;
        }
        lock::state(&desk.home).map_err(text)?;
        lock::release_since(lock::count().saturating_sub(1));
        Ok(desk)
    }

    /// The person's branch as it is now, checked out in the clone.
    fn bring_main(&self, desk: &Desk) -> Result<(), String> {
        let got = desk.fetch(Path::new(&self.setup.git_dir), &desk.on, "refs/lbo/main")?;
        if got != desk.at {
            return Err(format!("{} moved while it was read", desk.on));
        }
        desk.run(&desk.repo, &["checkout", "-q", "--force", "-B", &desk.on, &desk.at])?;
        desk.run(&desk.repo, &["clean", "-ffdxq"]).map(drop)
    }

    /// Takes over the backlog, the map and the texts of the requests.
    fn snapshot(&mut self) -> Result<(), String> {
        let Some(desk) = &self.desk else { return Ok(()) };
        let io = |e: std::io::Error| e.to_string();
        for name in ["backlog.json", "map.json", "onboarding.json"] {
            let (from, to) = (self.setup.state.join(name), desk.state.join(name));
            if from.is_file() {
                fs::copy(from, to).map_err(io)?;
            } else if to.exists() {
                fs::remove_file(to).map_err(io)?;
            }
        }
        for name in ["drafts", "reqs"] {
            let to = desk.state.join(name);
            let _ = fs::remove_dir_all(&to);
            fs::create_dir_all(&to).map_err(io)?;
            copy_all(&self.setup.state.join(name), &to).map_err(io)?;
        }
        fs::copy(desk.state.join("backlog.json"), desk.folder.join("known.json")).map_err(io)?;
        Ok(())
    }

    // ---- the person's branch -------------------------------------------------------------------------

    /// What to say when the person's branch is not where the driver left it.
    fn has_moved(&self) -> Option<String> {
        let desk = self.desk.as_ref()?;
        let now = head_of(Path::new(&self.setup.git_dir), &self.root());
        if now.as_ref().is_some_and(|(on, at)| *on == desk.on && *at == desk.at) {
            return None;
        }
        let now = now.map_or("no branch".to_string(), |(on, at)| format!("{on} at {at}"));
        Some(format!("the project was on {} at {}, and is now on {now}, and lbo-loop did not do that", desk.on, desk.at))
    }

    /// Stops the loop when somebody else moved the person's branch. Nothing is undone.
    pub(super) fn main_is_ours(&mut self) -> Step {
        let Some(moved) = self.has_moved() else { return Ok(()) };
        self.stop_turns();
        self.setl_status(&["halt", &format!("main moved: {moved}")], true);
        let _ = self.after_session();
        fail(1, format!("loop: halted: {moved}.\n  Nothing was undone. Look at it (git log, git reflog); when it is as you want it, start lbo-loop again, which goes on from there"))
    }

    // ---- before and after a session ------------------------------------------------------------------

    pub(super) fn before_session(&mut self) -> Step {
        self.main_is_ours()?;
        let Some(desk) = &mut self.desk else { return Ok(()) };
        (desk.seen, desk.calls) = (BTreeSet::new(), 0);
        // An answer belongs to the session that asked.
        let _ = fs::remove_dir_all(self.setup.state.join(REQUESTS));
        let answers = desk.folder.join("answers");
        let _ = fs::remove_dir_all(&answers);
        private(&answers).or_else(|why| fail(1, format!("loop: {why}")))?;
        fs::write(desk.folder.join("running"), "").or_else(|e| fail(1, format!("loop: cannot write in {}: {e}", desk.folder.display())))
    }

    /// Compares what the session left in its backlog with what the driver knows.
    pub(super) fn after_session(&mut self) -> Step {
        let Some(desk) = &self.desk else { return Ok(()) };
        let old = array(&model::read(&desk.folder.join("known.json")).unwrap_or_default(), "items").to_vec();
        self.audit(&old)?;
        if let Some(desk) = &self.desk {
            let _ = fs::remove_file(desk.folder.join("running"));
        }
        Ok(())
    }

    /// A requirement is finished only by a landing of the driver, and what it asks for stays as the person confirmed it.
    fn audit(&mut self, known: &[Value]) -> Step {
        let Some(desk) = &self.desk else { return Ok(()) };
        let (root, folders) = (self.root(), self.local());
        let mut told = Vec::new();
        let held = lock::count();
        let done = lock::state(&self.ctx.home).and_then(|()| {
            let store = Store::open(&folders)?;
            let Some(mut backlog) = Backlog::read(&folders)? else { return Ok(()) };
            let before = serde_json::to_string(&backlog).unwrap_or_default();
            for item in &mut backlog.items {
                let was: Option<Item> = known.iter().find(|old| field(old, "id") == item.id).and_then(|old| serde_json::from_value(old.clone()).ok());
                let mine = desk.item(&item.id);
                if let Some(mine) = &mine
                    && let Some(what) = restore(item, mine)
                {
                    told.push(format!("{}: the session had changed {what} of the request; it is as you confirmed it again", item.id));
                }
                let landed = desk.has_landed(&root, &item.id);
                if has_ended(item) && !landed && !was.as_ref().is_some_and(has_ended) {
                    let reason = "the session recorded it as finished, but lbo-loop did not land it, so nothing shows that it works".to_string();
                    told.push(format!("{} is set aside: {reason}", item.id));
                    park_item(item, &reason);
                } else if let Some(reason) = mine.as_ref().filter(|mine| mine.status == Some(ItemStatus::Parked) && !landed && item.status != Some(ItemStatus::Parked)).and_then(|mine| mine.parked.as_ref()?.reason.clone()) {
                    told.push(format!("{} is set aside: {reason}", item.id));
                    park_item(item, &reason);
                } else if landed && let Some(mine) = &mine && item.status == Some(ItemStatus::Done) && mine.status == Some(ItemStatus::Partial) {
                    item.status = Some(ItemStatus::Partial);
                    item.missing.clone_from(&mine.missing);
                }
            }
            if serde_json::to_string(&backlog).unwrap_or_default() == before {
                return Ok(());
            }
            let mut change = Change::default().json(folders.backlog(), &backlog)?;
            // A requirement that is set aside is not on the board any more.
            let mut board = model::Board::read(&folders)?;
            let gone = board.active().and_then(|id| backlog.item(id)).is_some_and(|item| item.status == Some(ItemStatus::Parked));
            if gone {
                let run = board.run;
                board = model::read(&self.ctx.template("board.json"))?;
                board.run = run;
                change = change.json(folders.board(), &board)?;
            }
            store.save(change)
        });
        lock::release_since(held);
        for line in told {
            self.say(format!("loop: {line}"))?;
        }
        done.or_else(|failure| fail(1, format!("loop: cannot compare the backlog with the driver's own: {}", failure.message)))
    }

    // ---- requests of the session ---------------------------------------------------------------------

    /// Answers what the session has asked since the last look.
    pub(super) fn serve(&mut self) -> Step {
        let Some(desk) = &self.desk else { return Ok(()) };
        let folder = self.setup.state.join(REQUESTS);
        let found = fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path());
        let is_plain = |path: &PathBuf| path.symlink_metadata().is_ok_and(|about| about.is_file() && about.len() <= LARGEST);
        let mut new: Vec<(String, PathBuf)> = found
            .filter(|path| path.extension().is_some_and(|end| end == "json") && is_plain(path))
            .filter_map(|path| Some((path.file_stem()?.to_str()?.to_string(), path)))
            .filter(|(name, _)| is_plain_name(name) && !desk.seen.contains(name))
            .collect();
        new.sort();
        for (name, path) in new {
            let text = fs::read_to_string(&path).unwrap_or_default();
            let asked: Value = serde_json::from_str(&text).unwrap_or_default();
            let Some(desk) = &mut self.desk else { return Ok(()) };
            desk.seen.insert(name.clone());
            let reply = if desk.seen.len() > REQUESTS_MOST { Reply::no("this session has asked lbo-loop too often; end it") } else { self.answer(field(&asked, "kind"), asked.get("about").unwrap_or(&Value::Null))? };
            let text = json!({"code": reply.code, "said": reply.said, "more": reply.more}).to_string();
            let Some(desk) = &self.desk else { return Ok(()) };
            let answer = desk.folder.join("answers").join(format!("{name}.json"));
            let part = answer.with_extension("part");
            let saved = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&part).and_then(|mut file| file.write_all(text.as_bytes())).and_then(|()| fs::rename(&part, &answer));
            saved.or_else(|e| fail(1, format!("loop: cannot write {}: {e}", answer.display())))?;
        }
        Ok(())
    }

    fn answer(&mut self, kind: &str, about: &Value) -> Step<Reply> {
        self.main_is_ours()?;
        let id = field(about, "id").to_string();
        if !is_plain_name(&id) {
            return Ok(Reply::no("lbo-loop was asked about no requirement"));
        }
        match kind {
            "land" => self.land(&id, about),
            "ask" => self.ask_role(&id, about),
            "accept" => self.accept_draft(&id, about),
            "examples" => self.try_examples(&id, about),
            _ => Ok(Reply::no(format!("lbo-loop does not know the request '{kind}'"))),
        }
    }

    /// May this session cost one more model call?
    pub(super) fn may_call(&mut self) -> bool {
        self.desk.as_mut().is_some_and(|desk| {
            desk.calls += 1;
            desk.calls <= CALLS_MOST
        })
    }

    /// Runs lbo on the driver's own records: its exit code, and what it said.
    pub(super) fn own(&mut self, args: &[&str]) -> Step<(i32, String)> {
        let Some(desk) = &self.desk else { return Ok((127, String::new())) };
        let file = desk.folder.join("tmp/said");
        let mut command = desk.lbo(&self.here, args);
        let output = File::create(&file).and_then(|out| Ok((out.try_clone()?, out)));
        let (out, err) = output.or_else(|e| fail(1, format!("loop: cannot write {}: {e}", file.display())))?;
        let mut child = command.stdout(out).stderr(err).spawn().or_else(|e| fail(1, format!("loop: cannot run lbo: {e}")))?;
        let code = loop {
            if let Err(quit) = check() {
                if let Ok(pid) = i32::try_from(child.id()) {
                    let _ = sys::kill(pid, sys::SIGTERM);
                }
                let _ = child.wait();
                return Err(quit);
            }
            match child.try_wait() {
                Ok(Some(status)) => break process::exit_code(status),
                Ok(None) => thread::sleep(Duration::from_millis(20)),
                Err(_) => break 127,
            }
        };
        Ok((code, fs::read(&file).map(|said| String::from_utf8_lossy(&said).into_owned()).unwrap_or_default()))
    }

    // ---- a landing -----------------------------------------------------------------------------------

    /// Puts the requirement on the driver's board, with the exact commit that would land on its integration branch: for a
    /// squash, one commit of the driver's on the person's branch. Ok(Err) says what stands against it.
    pub(super) fn stand(&mut self, id: &str, tip: &str, squash: Option<&str>) -> Step<Result<String, String>> {
        let Some(desk) = &self.desk else { return Ok(Err("there is no driver's desk".to_string())) };
        let Some(item) = desk.item(id) else {
            return Ok(Err(format!("{id} was not in the backlog when the loop started, and lbo-loop did not accept it, so it can't land")));
        };
        if item.status == Some(ItemStatus::Parked) {
            let reason = item.parked.as_ref().and_then(|parked| parked.reason.clone()).unwrap_or_default();
            return Ok(Err(format!("{id} is set aside ({reason}); only the person takes it up again")));
        }
        let made = (|| -> Result<(String, Value), String> {
            self.bring_main(desk)?;
            let got = desk.fetch(Path::new(&self.setup.git_dir), &format!("lbo/{id}/integration"), "refs/lbo/asked")?;
            if got != tip {
                return Err(format!("lbo/{id}/integration is at {}, not at {}", short(&got), short(tip)));
            }
            if !desk.git(&desk.repo, &["merge-base", "--is-ancestor", &desk.at, tip]).status().is_ok_and(|status| status.success()) {
                return Err(format!("{} has moved since the requirement started, so it has to be merged into lbo/{id}/integration first", desk.on));
            }
            let landing = match squash {
                None => tip.to_string(),
                Some(message) => desk.run(&desk.repo, &["commit-tree", &format!("{tip}^{{tree}}"), "-p", &desk.at, "-m", message])?,
            };
            // What an earlier round left: the worktree, its branches, and the board.
            let _ = fs::remove_dir_all(desk.state.join("wt"));
            desk.run(&desk.repo, &["worktree", "prune"])?;
            let listed = desk.run(&desk.repo, &["for-each-ref", "--format=%(refname:short)", "refs/heads/lbo/", "refs/heads/lbo-old/"])?;
            for branch in listed.lines() {
                desk.run(&desk.repo, &["branch", "-q", "-D", branch])?;
            }
            let _ = desk.run(&desk.repo, &["tag", "-d", &format!("lbo/{id}")]);
            let board = desk.board();
            let reviews = board.get("feature").filter(|feature| field(feature, "id") == id).and_then(|feature| feature.get("reviews")).cloned().unwrap_or(Value::Null);
            let empty = (|| {
                let folders = desk.folders();
                let store = Store::open(&folders)?;
                let board: Value = model::read(&self.ctx.template("board.json"))?;
                let mut backlog = Backlog::read(&folders)?.unwrap_or_default();
                for item in backlog.items.iter_mut().filter(|item| item.status == Some(ItemStatus::Active) || item.id == id) {
                    item.status = Some(ItemStatus::Pending);
                    item.checkpoint = None;
                }
                store.save(Change::default().json(folders.board(), &board)?.json(folders.backlog(), &backlog)?)
            })();
            empty.map_err(|failure: Failure| failure.message)?;
            Ok((landing, reviews))
        })();
        let (landing, reviews) = match made {
            Ok(made) => made,
            Err(why) => return Ok(Err(why)),
        };
        for args in [&["next", id][..], &["wt", "_int"][..]] {
            let (code, said) = self.own(args)?;
            if code != 0 {
                return Ok(Err(said));
            }
        }
        let Some(desk) = &self.desk else { return Ok(Err(String::new())) };
        if let Err(why) = desk.run(&desk.state.join("wt/_int"), &["reset", "-q", "--hard", &landing]) {
            return Ok(Err(why));
        }
        if reviews.is_object() {
            let kept = (|| {
                let folders = desk.folders();
                let store = Store::open(&folders)?;
                let mut board = model::Board::read(&folders)?;
                board.feature.other.insert("reviews".to_string(), reviews);
                store.save(Change::default().json(folders.board(), &board)?)
            })();
            if let Err(failure) = kept {
                return Ok(Err(failure.message));
            }
        }
        Ok(Ok(landing))
    }

    fn land(&mut self, id: &str, about: &Value) -> Step<Reply> {
        let (tip, message) = (field(about, "tip").to_string(), field(about, "message").to_string());
        let is_commit = tip.len() >= 40 && tip.bytes().all(|byte| byte.is_ascii_hexdigit());
        let squash = match field(about, "mode") {
            "ff" => None,
            "squash" if !message.is_empty() => Some(message.as_str()),
            _ => return Ok(Reply::no("lbo-loop was asked for a landing without its mode or message")),
        };
        if !is_commit {
            return Ok(Reply::no("lbo-loop was asked for a landing without a commit"));
        }
        self.say(format!("loop: {id} asks to land; lbo-loop runs its checks itself"))?;
        let landing = match self.stand(id, &tip, squash)? {
            Ok(landing) => landing,
            Err(why) => return self.not_landed(id, &why),
        };
        // Checks that the session added count too. They only add: none of the request's own is left out.
        let known = self.desk.as_ref().map(|desk| strings(desk.board().get("feature").unwrap_or(&Value::Null), "checks")).unwrap_or_default();
        for check in strings(about, "checks").iter().filter(|check| !known.contains(check)) {
            let (code, said) = self.own(&["feature", "check", check])?;
            if code != 0 {
                return self.not_landed(id, &said);
            }
        }
        let (code, said) = self.own(&["verify"])?;
        if code != 0 {
            return self.not_landed(id, &said);
        }
        let proof = match self.fit_facts() {
            Ok(proof) => proof,
            Err(failure) => return self.not_landed(id, &failure.message),
        };
        let (code, said) = self.own(&["land", "ff"])?;
        if code != 0 {
            return self.not_landed(id, &said);
        }
        if let Some(facts) = proof
            && let Some(reply) = self.does_it_fit(id, &tip, &facts)?
        {
            self.say(format!("loop: {id} did not land"))?;
            return Ok(reply);
        }
        match self.move_main(id, &tip, &landing)? {
            Ok(()) => {}
            Err(why) => return self.not_landed(id, &why),
        }
        // The driver's own record of how it ended: what only the person can confirm keeps it PARTIAL.
        self.close(id)?;
        self.say(format!("loop: landed {id} on {} at {}", self.desk.as_ref().map_or("", |desk| &desk.on), short(&landing)))?;
        Ok(Reply::yes(format!("lbo-loop ran the checks of {id} itself and landed it at {landing}")))
    }

    /// The acceptance examples on the code from before. When all pass, the requirement is set aside: it already works.
    fn try_examples(&mut self, id: &str, about: &Value) -> Step<Reply> {
        let commands = about.get("commands").cloned().unwrap_or_default().to_string();
        self.say(format!("loop: lbo-loop tries the examples of {id} on the code from before"))?;
        if let Err(why) = self.stand(id, field(about, "tip"), None)? {
            return Ok(Reply::no(why));
        }
        let (code, said) = self.own(&["examples", &commands])?;
        let Some(desk) = &self.desk else { return Ok(Reply::no("")) };
        let said = said.replace(&desk.state.display().to_string(), "<the driver's records>");
        if code != 0 {
            return Ok(Reply::no(said));
        }
        let seen = records_in(&desk.state.join("logs/examples.jsonl")).into_iter().rfind(|seen| field(seen, "req") == id).unwrap_or_default();
        let (works, all) = already_work(&seen);
        let mut reply = if all {
            let reason = already_works(&seen);
            desk.set_item(id, |item| park_item(item, &reason)).or_else(|failure| fail(1, format!("loop: {}", failure.message)))?;
            self.say(format!("loop: {id} is set aside: {reason}"))?;
            Reply::park(&reason, format!("{id} already works, so lbo-loop sets it aside. Go on with other work"))
        } else {
            if !works.is_empty() {
                self.say(format!("loop: {id}: {} already worked before: {}", if works.len() == 1 { "one example" } else { "some examples" }, works.join("; ")))?;
            }
            Reply::yes(said.trim())
        };
        reply.more.insert("seen".to_string(), seen);
        Ok(reply)
    }

    fn close(&mut self, id: &str) -> Step {
        let set = self.desk.as_ref().map(|desk| {
            let folders = desk.folders();
            let store = Store::open(&folders)?;
            let mut board = model::Board::read(&folders)?;
            board.feature.gate = Some(model::Gate::Closed);
            store.save(Change::default().json(folders.board(), &board)?)
        });
        if let Some(Err(failure)) = set {
            warn(format!("loop: the driver's own record of {id} is not closed: {}", failure.message))?;
        }
        let (code, said) = self.own(&["close"])?;
        if code != 0 {
            warn(format!("loop: the driver's own record of {id} is not closed: {}", said.trim()))?;
        }
        Ok(())
    }

    fn not_landed(&mut self, id: &str, why: &str) -> Step<Reply> {
        self.say(format!("loop: {id} did not land"))?;
        if let Some(desk) = &self.desk {
            let _ = desk.set_item(id, |item| item.checkpoint = None);
        }
        let why = why.replace(&self.desk.as_ref().map(|desk| desk.state.display().to_string()).unwrap_or_default(), "<the driver's records>");
        let lines: Vec<&str> = why.trim().lines().collect();
        let last = lines.get(lines.len().saturating_sub(60)..).unwrap_or_default().join("\n");
        Ok(Reply::no(format!("lbo-loop ran the checks of {id} itself, in a sandbox without network, and did not land it:\n{last}")))
    }

    /// Moves the person's branch to a commit that is proven. What is begun is written down first.
    fn move_main(&mut self, id: &str, tip: &str, landing: &str) -> Step<Result<(), String>> {
        self.main_is_ours()?;
        let root = self.root();
        let Some(desk) = &self.desk else { return Ok(Err(String::new())) };
        let (on, before) = (desk.on.clone(), desk.at.clone());
        let project = Project { root: root.clone(), state: self.setup.state.clone() };
        let repo = Repo::new(self.ctx, &project).or_else(|failure| fail(1, failure.message))?;
        match repo.dirty() {
            Ok(dirty) if dirty.is_empty() => {}
            _ => return Ok(Err("the checkout has uncommitted changes, so nothing lands there. lbo.sh park \"the checkout has uncommitted changes\"".to_string())),
        }
        let line = |state: &str| json!({"req": id, "state": state, "on": on, "before": before, "tip": tip, "commit": landing});
        let done = (|| -> Result<(), String> {
            if landing != tip {
                // The driver's own commit; its files are in the project already.
                let commit = desk.git(&desk.repo, &["cat-file", "commit", landing]).output().map_err(|e| e.to_string())?;
                let mut save = repo.git(&["hash-object", "-t", "commit", "-w", "--stdin"]);
                let saved = crate::landing::fed(&mut save, &commit.stdout, false).map(|answer| String::from_utf8_lossy(&answer.stdout).trim().to_string());
                if saved.as_deref() != Some(landing) {
                    return Err("git could not save the commit in the project".to_string());
                }
            }
            desk.record("landings.jsonl", &line("begun")).map_err(|failure| failure.message)?;
            stop_at("driver-begun");
            let subject = format!("lbo checkpoint {id}: landed on {on}, before {before}");
            let tagged = repo.git(&["tag", "-f", "-a", &format!("lbo/{id}"), "-m", &subject, "-m", &format!("integration {tip}"), landing]).stdout(Stdio::null()).status();
            if !tagged.is_ok_and(|status| status.success()) {
                return Err(format!("git could not write the tag lbo/{id}"));
            }
            let merged = repo.git(&["merge", "-q", "--ff-only", landing]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
            if !merged.status.success() {
                return Err(format!("git could not move {on}: {}", String::from_utf8_lossy(&merged.stderr).trim()));
            }
            stop_at("driver-moved");
            Ok(())
        })();
        if let Err(why) = done {
            let _ = desk.record("landings.jsonl", &line("refused"));
            return Ok(Err(why));
        }
        let wrong = files_differ(desk, &repo, &before, landing);
        let saved = desk.record("landings.jsonl", &line("landed"));
        if let Some(desk) = &mut self.desk {
            desk.at = landing.to_string();
        }
        if let Err(failure) = saved {
            return fail(1, format!("loop: {id} has landed, but that could not be written down: {}", failure.message));
        }
        if let Some(wrong) = wrong {
            self.stop_turns();
            self.setl_status(&["halt", &format!("{id} landed, but {wrong} is not what was checked")], true);
            return fail(1, format!("loop: halted: {id} landed at {landing}, but {wrong} in the checkout is not what was checked. Somebody changed git's data: git fsck. Undo it with: git reset --keep {before}"));
        }
        Ok(Ok(()))
    }

    /// Ends the sessions that run, the last one first.
    pub(super) fn stop_turns(&mut self) {
        while let Some(mut turn) = self.turns.pop() {
            if let Ok(pid) = i32::try_from(turn.id()) {
                let _ = sys::kill(pid, sys::SIGTERM);
            }
            let _ = turn.wait();
        }
    }
}

/// The first file that landed and has other content on disk than in the driver's clone. Git trusts an object's name when
/// it reads it, and a session can write in the project's git data.
fn files_differ(desk: &Desk, repo: &Repo, before: &str, landing: &str) -> Option<String> {
    let changed = desk.read(&["diff-tree", "-r", "--no-renames", "--raw", "--no-abbrev", "-z", "--diff-filter=AMT", before, landing])?;
    let mut parts = changed.split('\0');
    while let (Some(about), Some(path)) = (parts.next(), parts.next()) {
        let fields: Vec<&str> = about.split(' ').collect();
        let (Some(mode), Some(blob)) = (fields.get(1), fields.get(3)) else { continue };
        if !mode.starts_with("100") {
            continue; // links and submodules
        }
        if repo.read(&["hash-object", "--", path]).as_deref() != Some(*blob) {
            return Some(path.to_string());
        }
    }
    None
}

/// Puts back what the person confirmed, where the session's copy says something else. Checks may have been added.
fn restore(item: &mut Item, mine: &Item) -> Option<String> {
    let mut changed = Vec::new();
    if item.title != mine.title {
        item.title.clone_from(&mine.title);
        changed.push("the title");
    }
    if item.plain != mine.plain {
        item.plain.clone_from(&mine.plain);
        changed.push("the text");
    }
    if !mine.checks.iter().all(|check| item.checks.contains(check)) {
        item.checks.clone_from(&mine.checks);
        changed.push("the checks");
    }
    for (name, what) in [("accept", "the acceptance lines"), ("kind", "the kind"), ("data_risk", "the risks"), ("other_risk", "the risks"), ("data_checks", "the data checks"), ("reserved", "what is kept for you"), ("tags", "the tags"), ("already_worked", "what already worked")] {
        // an item that said no kind counts as a change of behavior, and may say so now
        if item.other.get(name) == mine.other.get(name) || (name == "kind" && mine.other.get(name).is_none() && item.other.get(name) == Some(&json!("behavior"))) {
            continue;
        }
        match mine.other.get(name) {
            Some(value) => item.other.insert(name.to_string(), value.clone()),
            None => item.other.remove(name),
        };
        changed.push(what);
    }
    changed.dedup();
    (!changed.is_empty()).then(|| changed.join(", "))
}
