//! The checkout and its state (`$r`, `$s`, `$b`, `$fid` of lbo.sh): the clean_repo helpers, and how far git got when a
//! landing or its undoing was stopped. The proof of what lands is in `proof.rs`, on the same `Repo`.
//! By lbo.sh's rules: git holds the plan of a landing (the tag lbo/<id>) before the branch moves.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::context::{Ctx, Project, glob};
use crate::out::Out;
use crate::{Failure, content, git, model, one_worktree, process, sys};

/// In any folder, but only these whole names in these capitals: an app may have `agents/`, `Claude.swift` or `docs/agents.md`.
const AGENT_NAMES: [&str; 10] =
    ["AGENTS.md", "CLAUDE.md", ".codex", ".codex/**", ".claude", ".claude/**", ".agents", ".agents/**", "graphify-out", "graphify-out/**"];

/// Pathspecs of the files of coding agents (`AGENT_FILES`).
pub fn agent_files() -> Vec<String> {
    AGENT_NAMES.iter().map(|name| format!(":(glob)**/{name}")).collect()
}

/// Pathspecs of everything else (`NOT_AGENT_FILES`).
pub fn not_agent_files() -> Vec<String> {
    let excluded = AGENT_NAMES.iter().map(|name| format!(":(exclude,glob)**/{name}"));
    std::iter::once(".".to_string()).chain(excluded).collect()
}

/// `in_paths`: does the file match one of the patterns, as in a `case` of the shell?
pub fn in_paths(file: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|patterns| content::in_paths(file.as_bytes(), patterns))
}

/// For tests of stopped commands: end here as `kill -9` would (`stop_at`).
pub fn stop_at(point: &str) {
    if std::env::var("LBO_STOP_AT").is_ok_and(|at| at == point) {
        let _ = sys::kill(i32::try_from(std::process::id()).unwrap_or(0), sys::SIGKILL);
    }
}

/// A line of a script under `set -e` whose output the person sees.
pub fn shown(command: &mut Command) -> Result<(), Failure> {
    let status = command.status().map_err(|e| Failure::new(127, format!("cannot run git: {e}")))?;
    if status.success() {
        return Ok(());
    }
    Err(Failure::silent(u8::try_from(process::exit_code(status)).unwrap_or(1)))
}

/// Standard output of a command, whatever its status, without the line ends after it. Errors are dropped.
pub fn stdout_of(command: &mut Command) -> String {
    let answer = command.stdin(Stdio::null()).stderr(Stdio::null()).output();
    let text = answer.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned()).unwrap_or_default();
    text.trim_end_matches('\n').to_string()
}

/// Feeds `input` to a command and gives its status and output.
pub fn fed(command: &mut Command, input: &[u8], quiet: bool) -> Option<std::process::Output> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    if quiet {
        command.stderr(Stdio::null());
    } else {
        command.stderr(Stdio::inherit());
    }
    let mut child = command.spawn().ok()?;
    let pipe = child.stdin.take();
    let input = input.to_vec();
    let writer = std::thread::spawn(move || {
        if let Some(mut pipe) = pipe {
            let _ = pipe.write_all(&input);
        }
    });
    let output = child.wait_with_output().ok();
    let _ = writer.join();
    output
}

/// The names in a NUL-separated list, as bytes.
pub fn nul_names(bytes: &[u8]) -> Vec<Vec<u8>> {
    bytes.split(|byte| *byte == 0).filter(|name| !name.is_empty()).map(<[u8]>::to_vec).collect()
}

/// A list for `--pathspec-from-file=- --pathspec-file-nul`.
pub fn nul_list<T: AsRef<[u8]>>(names: &[T]) -> Vec<u8> {
    let mut list = Vec::new();
    for name in names {
        list.extend_from_slice(name.as_ref());
        list.push(0);
    }
    list
}

/// A value as jq's `\(...)` shows it.
pub fn plain(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), String::from)
}

/// The texts of an array field; empty when there is none.
pub fn strings(value: &Value, field: &str) -> Vec<String> {
    value.get(field).and_then(Value::as_array).into_iter().flatten().map(plain).collect()
}

pub fn array<'a>(value: &'a Value, field: &str) -> &'a [Value] {
    value.get(field).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

pub fn field<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// The worktree a task uses.
pub fn task_worktree(task: &Value) -> &str {
    task.get("wt").and_then(Value::as_str).unwrap_or_else(|| field(task, "id"))
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum LandingState {
    /// Landed: `on`, `before`, `after` and `how` are set.
    Landed,
    #[default]
    NotMerged,
    /// Cannot tell; look at `after`.
    CannotTell,
    /// Staged, not committed.
    Staged,
}

#[derive(Default)]
pub struct Landing {
    pub state: LandingState,
    pub on: String,
    pub before: String,
    pub after: String,
    pub how: String,
}

/// A repository, its state folder and the requirement on its board.
pub struct Repo<'a> {
    pub ctx: &'a Ctx,
    pub root: PathBuf,
    pub state: PathBuf,
    /// The active requirement (`$fid`); empty when there is none.
    pub fid: String,
    /// The files that listed checks made or changed, read once (`made`).
    pub(crate) made: RefCell<Option<HashSet<String>>>,
}

impl<'a> Repo<'a> {
    pub fn new(ctx: &'a Ctx, project: &Project) -> Result<Repo<'a>, Failure> {
        let mut repo = Repo { ctx, root: project.root.clone(), state: project.state.clone(), fid: String::new(), made: RefCell::new(None) };
        let board: Option<Value> = model::read_if_there(&project.board())?;
        repo.fid = board.as_ref().and_then(|board| board.get("feature")).map_or("", |feature| field(feature, "id")).to_string();
        Ok(repo)
    }

    pub fn project(&self) -> Project {
        Project { root: self.root.clone(), state: self.state.clone() }
    }

    /// The board as it is on disk now; null when it cannot be read.
    pub fn board(&self) -> Value {
        model::read(&self.state.join("board.json")).unwrap_or(Value::Null)
    }

    /// The backlog; None when there is none or it cannot be read.
    pub fn backlog(&self) -> Option<Value> {
        model::read(&self.state.join("backlog.json")).ok()
    }

    /// `git -C $r`, to set up further.
    pub fn git(&self, args: &[&str]) -> Command {
        git::command(&self.root, args)
    }

    pub fn read(&self, args: &[&str]) -> Option<String> {
        git::read(&self.root, args)
    }

    fn text(&self, args: &[&str]) -> String {
        self.read(args).unwrap_or_default()
    }

    pub fn ok(&self, args: &[&str]) -> bool {
        git::ok(&self.root, args)
    }

    pub fn rev(&self, name: &str) -> Option<String> {
        self.read(&["rev-parse", "-q", "--verify", name])
    }

    /// Commit `a` is in `b`.
    pub fn holds(&self, a: &str, b: &str) -> bool {
        self.ok(&["merge-base", "--is-ancestor", a, b])
    }

    /// The tree of a commit; empty when git cannot tell.
    pub fn tree_of(&self, commit: &str) -> String {
        self.rev(&format!("{commit}^{{tree}}")).unwrap_or_default()
    }

    // ---- clean_repo --------------------------------------------------------------------------------

    pub fn clean_repo(&self) -> bool {
        self.backlog().is_some_and(|backlog| backlog.get("clean_repo") == Some(&Value::Bool(true)))
    }

    /// The changes in the checkout that stop `land`. With clean_repo an untracked agent file does not: it cannot land.
    pub fn dirty(&self) -> Result<String, Failure> {
        if !self.clean_repo() {
            return git::run(&self.root, &["status", "--porcelain"]);
        }
        let tracked = git::run(&self.root, &["status", "--porcelain", "--untracked-files=no"])?;
        let mut command = self.git(&["status", "--porcelain", "--"]);
        command.args(not_agent_files()).stderr(Stdio::inherit());
        let answer = command.output().map_err(|e| Failure::new(127, format!("cannot run git: {e}")))?;
        let others = String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string();
        Ok([tracked, others].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n"))
    }

    pub fn only_staged(&self) -> bool {
        self.dirty().is_ok_and(|dirty| {
            dirty.lines().all(|line| {
                let mut chars = line.chars();
                chars.next().is_some_and(|c| "MADRT".contains(c)) && chars.as_str().starts_with("  ")
            })
        })
    }

    /// With clean_repo: the agent files in the checkout, in one line. Only a warning, whatever git keeps of them.
    pub fn agent_note(&self, out: &mut Out) {
        if !self.clean_repo() {
            return;
        }
        let in_git = |kind: &str, flags: &[&str]| {
            let mut command = self.git(&["-c", "core.quotePath=false", "ls-files"]);
            command.args(flags).arg("--").args(agent_files());
            let found: BTreeSet<String> = stdout_of(&mut command)
                .lines()
                .filter_map(|line| {
                    let parts: Vec<&str> = line.split('/').collect();
                    let folder = parts.iter().rposition(|part| [".codex", ".claude", ".agents", "graphify-out"].contains(part));
                    if let Some(at) = folder {
                        return Some(format!("{}/ ({kind})", parts.get(..=at).unwrap_or_default().join("/")));
                    }
                    matches!(parts.last(), Some(&("AGENTS.md" | "CLAUDE.md"))).then(|| format!("{line} ({kind})"))
                })
                .collect();
            found.into_iter().collect::<Vec<_>>()
        };
        let mut all = in_git("tracked", &[]);
        all.extend(in_git("untracked", &["--others", "--exclude-standard"]));
        all.extend(in_git("ignored", &["--others", "--ignored", "--exclude-standard", "--directory"]));
        let hooks = self.text(&["rev-parse", "--path-format=absolute", "--git-path", "hooks"]);
        for hook in glob(Path::new(&hooks)) {
            if fs::read(&hook).is_ok_and(|text| text.windows(8).any(|window| window == b"graphify")) {
                all.push(format!("graphify hook {}", name_of(&hook)));
            }
        }
        if all.is_empty() {
            return;
        }
        let listed = all.iter().take(20).cloned().collect::<Vec<_>>().join(", ");
        let more = if all.len() <= 20 { "" } else { ", and more" };
        out.say(format!("warning: clean_repo is on, and the checkout has: {listed}{more}. They stop nothing: leave them to the person. lbo itself needs those of graphify"));
    }

    // ---- landing and undoing -----------------------------------------------------------------------

    /// The worktree of a task; a name that is no task is one itself.
    pub fn wt_of(&self, id: &str) -> String {
        let board = self.board();
        let task = array(&board, "tasks").iter().find(|task| field(task, "id") == id);
        task.map_or(id, task_worktree).to_string()
    }

    /// The branch of a worktree: a later task can work in it too.
    pub fn branch_of(&self, worktree: &str) -> String {
        let name = if worktree == "_int" { "integration" } else { worktree };
        format!("lbo/{}/{name}", self.fid)
    }

    pub fn integration(&self) -> String {
        format!("lbo/{}/integration", self.fid)
    }

    /// Removes a worktree when nothing in it can be lost.
    pub fn put_away(&self, folder: &Path) -> bool {
        if one_worktree::is_on() {
            return self.is_int(folder) && self.rest(folder); // a session in its sandbox removes none
        }
        let Some(head) = git::read(folder, &["rev-parse", "-q", "--verify", "HEAD"]) else { return false };
        if self.text(&["for-each-ref", "--count=1", "--contains", &head, "refs/heads", "refs/tags"]).is_empty() {
            return false;
        }
        let path = folder.to_string_lossy();
        if self.ok(&["worktree", "remove", &path]) {
            return true;
        }
        // Git removes no worktree with submodules without --force, so look first, in them too: also for commits and
        // stashes made there.
        let submodules = git::read(folder, &["ls-files", "-s"]).is_some_and(|files| files.lines().any(|line| line.starts_with("160000 ")));
        let clean = |args: &[&str]| git::read(folder, args).is_some_and(|found| found.is_empty());
        submodules
            && clean(&["status", "--porcelain", "--untracked-files=normal", "--ignore-submodules=none"])
            && clean(&["submodule", "foreach", "-q", "--recursive", "git log -1 --format=%H HEAD --branches --not --remotes; git stash list"])
            && self.ok(&["worktree", "remove", "--force", &path])
    }

    /// Moves a worktree that `put_away` refuses to kept/, on no branch, so that it stops nothing.
    pub fn set_aside(&self, folder: &Path, out: &mut Out) -> bool {
        self.set_aside_with(folder, false, out)
    }

    /// The same. With `ignored`, also what git ignores, when somebody may have changed it.
    pub fn set_aside_with(&self, folder: &Path, ignored: bool, out: &mut Out) -> bool {
        if one_worktree::is_on() && !one_worktree::is_clone(folder) {
            // another worktree is put away by lbo-loop, before the next session
            return !self.is_int(folder) || self.rest_keeping(folder, out);
        }
        if !folder.join(".git").exists() {
            let _ = self.ok(&["worktree", "repair"]); // git was killed while it removed the folder
        }
        let branch = branch_in(folder);
        let short = branch.strip_prefix("lbo/").unwrap_or(&branch);
        let name = if short.is_empty() { name_of(folder) } else { short.to_string() }.replace('/', "-");
        let kept = self.state.join("kept");
        let mut to = kept.join(&name);
        let mut n = 2;
        while to.exists() {
            to = kept.join(format!("{name}-{n}"));
            n += 1;
        }
        let _ = fs::create_dir_all(&kept);
        let to_text = to.to_string_lossy().into_owned();
        if one_worktree::is_clone(folder) {
            if fs::rename(folder, &to).is_err() {
                return false;
            }
            out.say(format!("kept the old checkout, with files or commits that are saved nowhere else: {to_text}"));
            return true;
        }
        if !self.ok(&["worktree", "move", &folder.to_string_lossy(), &to_text]) {
            // it has submodules, or git does not know the folder any more
            if fs::rename(folder, &to).is_err() {
                return false;
            }
            let _ = self.ok(&["worktree", "repair", &to_text]);
        }
        if to.join(".git").exists() {
            // else git would act on a repository around the state folder
            let files = git::read(&to, &["ls-files", "-s"]).unwrap_or_default();
            for sub in files.lines().filter(|line| line.starts_with("160000 ")).filter_map(|line| line.split_once('\t')) {
                // a submodule has the path of its folder in its settings
                let at = to.join(sub.1);
                let Ok(link) = fs::read_to_string(at.join(".git")) else { continue };
                let Some(dir) = link.lines().find_map(|line| line.strip_prefix("gitdir: ")) else { continue };
                let Ok(dir) = fs::canonicalize(at.join(dir)) else { continue };
                let mut command = self.git(&["config", "-f"]);
                command.arg(dir.join("config")).arg("core.worktree").arg(&at);
                let _ = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
            }
            let _ = git::ok(&to, &["-c", "core.hooksPath=/dev/null", "checkout", "-q", "--detach"]);
            // what git ignores is build output, and can be gigabytes; `put_away` deletes it too
            if !ignored {
                let _ = git::ok(&to, &["clean", "-fdXq"]);
            }
        }
        out.say(format!("kept the old worktree, with files or commits that are saved nowhere else: {to_text}"));
        true
    }

    /// The new files (by content) and the changed lines between two commits, without white space.
    fn changes(&self, from: &str, to: &str, sign: u8) -> BTreeSet<Vec<u8>> {
        let mut found = BTreeSet::new();
        let raw = stdout_of(&mut self.git(&["diff-tree", "-r", "--no-renames", "--no-abbrev", "--diff-filter=AM", from, to]));
        for line in raw.lines() {
            let blob = line.split_whitespace().nth(3).unwrap_or_default();
            if !blob.is_empty() && !blob.starts_with("e69de29bb2d1d6434b8b29ae775ad8c2e48c5391") {
                // not the empty file
                found.insert(blob.as_bytes().to_vec());
            }
        }
        let mut patch = self.git(&["diff-tree", "-r", "-p", "-U0", "--no-renames", "--no-ext-diff", "--no-textconv", from, to]);
        let patch = patch.stdin(Stdio::null()).stderr(Stdio::null()).output().map(|answer| answer.stdout).unwrap_or_default();
        let header = [sign, sign, sign, b' '];
        for line in patch.split(|byte| *byte == b'\n').filter(|line| !line.starts_with(&header)) {
            let Some(line) = line.strip_prefix(&[sign]) else { continue };
            let line: Vec<u8> = line.iter().copied().filter(|byte| !b" \t\r".contains(byte)).collect();
            if line.iter().any(|byte| !byte.is_ascii_punctuation()) {
                found.insert(line);
            }
        }
        found
    }

    /// Something that the landing `before..after` brought was brought between `from` and `to` too, in any file: git calls
    /// moved code undone.
    pub fn traces(&self, before: &str, after: &str, from: &str, to: &str) -> bool {
        let stat = stdout_of(&mut self.git(&["diff-tree", "-r", "--numstat", before, after]));
        let adds = stat.lines().any(|line| line.split_whitespace().next().is_some_and(|added| added != "0"));
        let sign = if adds { b'+' } else { b'-' };
        !self.changes(before, after, sign).is_disjoint(&self.changes(from, to, sign))
    }

    /// Every line that `before..after` added or took out, by file name alone, without white space and as often as it did.
    /// A file that is no text, and one that came or went, counts as a whole.
    fn all_changes(&self, from: &str, to: &str) -> BTreeMap<Vec<u8>, usize> {
        let mut found: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
        let binary: BTreeSet<Vec<u8>> = {
            let stat = self.git(&["diff-tree", "-r", "-z", "--numstat", "--no-renames", from, to]).stdin(Stdio::null()).stderr(Stdio::null()).output();
            nul_names(&stat.map(|answer| answer.stdout).unwrap_or_default()).into_iter().filter_map(|line| line.strip_prefix(b"-\t-\t").map(<[u8]>::to_vec)).collect()
        };
        let raw = self.git(&["diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev", from, to]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        let parts = nul_names(&raw.map(|answer| answer.stdout).unwrap_or_default());
        for pair in parts.chunks(2) {
            let [about, path] = pair else { continue };
            let about = String::from_utf8_lossy(about);
            let fields: Vec<&str> = about.split(' ').collect();
            let (mode, blob, status) = (fields.get(1).unwrap_or(&""), fields.get(3).unwrap_or(&""), fields.get(4).unwrap_or(&""));
            let mut whole = match *status {
                "A" | "D" => format!("{status} ").into_bytes(),
                _ if binary.contains(path) => b"M ".to_vec(),
                _ if fields.first().is_some_and(|was| was.trim_start_matches(':') != *mode) => format!("mode {mode} ").into_bytes(),
                _ => continue,
            };
            whole.extend_from_slice(path);
            if binary.contains(path) {
                whole.extend_from_slice(blob.as_bytes());
            }
            *found.entry(whole).or_default() += 1;
        }
        let mut patch = self.git(&["diff-tree", "-r", "-p", "-U0", "--no-renames", "--no-ext-diff", "--no-textconv", from, to]);
        let patch = patch.stdin(Stdio::null()).stderr(Stdio::null()).output().map(|answer| answer.stdout).unwrap_or_default();
        let (mut file, mut in_hunk) = (Vec::new(), false);
        for line in patch.split(|byte| *byte == b'\n') {
            if line.starts_with(b"diff --git ") {
                (file, in_hunk) = (line.to_vec(), false);
            } else if line.starts_with(b"@@ ") {
                in_hunk = true;
            } else if in_hunk && line.starts_with(b"+") || in_hunk && line.starts_with(b"-") {
                let plain = line.iter().copied().filter(|byte| !b" \t\r".contains(byte));
                *found.entry([file.as_slice(), b"\n"].concat().into_iter().chain(plain).collect()).or_default() += 1;
            }
        }
        found
    }

    /// Is all of `before..after` among what was brought between `from` and `to`?
    pub fn is_all_in(&self, before: &str, after: &str, from: &str, to: &str) -> bool {
        let (work, there) = (self.all_changes(before, after), self.all_changes(from, to));
        !work.is_empty() && work.iter().all(|(what, count)| there.get(what).is_some_and(|found| found >= count))
    }

    /// The commit by which `rollback` undid the landing `before..after` on a branch, if any.
    pub fn undo_commit(&self, before: &str, after: &str, branch: &str) -> String {
        let grep = format!("--grep=This undoes {before}..{after}.");
        self.text(&["log", "-1", "--format=%H", "--fixed-strings", &grep, &format!("{after}..{branch}")])
    }

    /// `land` writes the tag lbo/<id>, "landed on <branch>, before <commit>", before it merges. So the tag, the
    /// integration branch and the branch named in the tag tell how far a landing got that is not recorded; the checkout
    /// does not matter.
    pub fn landing(&self, id: &str) -> Landing {
        let mut landing = Landing::default();
        landing.state = self.landing_into(id, &mut landing);
        landing
    }

    fn landing_into(&self, id: &str, landing: &mut Landing) -> LandingState {
        use LandingState::{CannotTell, Landed, NotMerged, Staged};
        let tip = self.rev(&format!("refs/heads/lbo/{id}/integration^{{commit}}")).unwrap_or_default();
        let tag = format!("refs/tags/lbo/{id}");
        let Some(x) = self.rev(&format!("{tag}^{{commit}}")) else { return NotMerged };
        let subject = self.text(&["for-each-ref", "--format=%(contents:subject)", &tag]);
        let start = format!("lbo checkpoint {id}: landed on ");
        let Some(rest) = subject.strip_prefix(&start) else { return NotMerged };
        let Some((on, was)) = rest.rsplit_once(", before ") else { return NotMerged };
        // The tag of an earlier round, or of other state for the same repository, says nothing about this one: that
        // landing was there when this requirement started, was undone, or had another integration branch.
        let board = self.board();
        let base = board.get("feature").map_or("", |feature| field(feature, "base"));
        if !base.is_empty() && self.holds(&x, base) {
            return NotMerged;
        }
        let landed = self.landed_tip(id);
        if !landed.is_empty() && (tip.is_empty() || !self.holds(&landed, &tip)) {
            return NotMerged;
        }
        landing.on = on.to_string();
        let was = was.to_string();
        let Some(at) = self.rev(&format!("refs/heads/{on}^{{commit}}")) else { return NotMerged };
        if !self.undo_commit(&was, &x, &at).is_empty() {
            return NotMerged;
        }
        if tip.is_empty() {
            // 0.9.0 removed the branches before it recorded the landing
            if base.is_empty() || !self.holds(&x, &at) || x == was {
                return NotMerged;
            }
            landing.after = x;
            landing.how = "ff".to_string();
            landing.before = was;
            return Landed;
        }
        if at != tip && self.holds(&at, &tip) {
            if at == x {
                // landed, and the integration branch got more since: the first "before" counts
                landing.before = was;
                return NotMerged;
            }
            if x != tip || at != was {
                return NotMerged;
            }
            landing.before = was;
            let staged = branch_in(&self.root) == on
                && !self.text(&["status", "--porcelain"]).is_empty()
                && self.only_staged()
                && self.text(&["write-tree"]) == self.tree_of(&tip);
            return if staged { Staged } else { NotMerged };
        }
        if x == tip && self.holds(&tip, &at) {
            landing.after = tip;
            landing.how = "ff".to_string();
        } else {
            let list = self.text(&["rev-list", "--first-parent", "--reverse", &format!("{was}..{at}")]);
            let first = list.lines().next().unwrap_or_default().to_string();
            let squashed = !first.is_empty()
                && self.rev(&format!("{first}^1")).as_deref() == Some(was.as_str())
                && !self.holds(&first, &tip)
                && (first == x || self.tree_of(&first) == self.tree_of(&tip) || self.tree_of(&first) == self.tree_of(&x));
            if squashed {
                landing.after = first;
                landing.how = "squash".to_string();
            } else if x == tip {
                landing.after = first;
                return CannotTell;
            } else {
                return NotMerged;
            }
        }
        landing.before = was;
        Landed
    }

    /// One line when the landing of `id` was begun and is not recorded.
    pub fn landed_note(&self, id: &str) -> Option<String> {
        let open = !id.is_empty()
            && self.backlog().is_some_and(|backlog| {
                array(&backlog, "items").iter().any(|item| {
                    field(item, "id") == id && field(item, "status") == "ACTIVE" && matches!(item.get("checkpoint"), None | Some(Value::Null | Value::Bool(false)))
                })
            });
        if !open {
            return None;
        }
        let landing = self.landing(id);
        let on = landing.on;
        match landing.state {
            LandingState::Landed => Some(format!("UNFINISHED: {id} is merged into {on}, but that is not recorded. Finish it: lbo.sh land")),
            LandingState::CannotTell => Some(format!("UNFINISHED: a landing of {id} on {on} was interrupted, and {on} has moved. lbo.sh land says what to do")),
            LandingState::Staged => Some(format!("UNFINISHED: the landing of {id} is staged on {on}, not committed. Finish it: the same lbo.sh land command again")),
            LandingState::NotMerged => None,
        }
    }

    /// What only the person can tell is said, but does not block: `land` cannot record it.
    pub fn finish_landing_first(&self, id: &str, out: &mut Out) -> Result<(), Failure> {
        match self.landed_note(id) {
            Some(note) if note.contains("Finish it: ") => Err(Failure::new(1, note)),
            Some(note) => {
                out.say(note);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// The integration commit that a squash landing had, from its tag.
    pub fn landed_tip(&self, id: &str) -> String {
        let body = self.text(&["for-each-ref", "--format=%(contents:body)", &format!("refs/tags/lbo/{id}")]);
        body.lines().filter_map(|line| line.strip_prefix("integration ")).collect::<Vec<_>>().join("\n")
    }

    /// All commits of a branch have landed, or are on the checked-out branch.
    pub fn in_landing(&self, id: &str, landed: &str, branch: &str) -> bool {
        let tip = self.landed_tip(id); // a squash commit has the content, not the commits
        self.holds(branch, landed) || (!tip.is_empty() && self.holds(branch, &tip)) || self.holds(branch, "HEAD")
    }

    /// The branches `lbo/<id>/...`.
    fn branches(&self, id: &str) -> Vec<String> {
        let list = self.text(&["for-each-ref", "--format=%(refname:short)", &format!("refs/heads/lbo/{id}/")]);
        list.split_whitespace().map(String::from).collect()
    }

    /// The worktrees in the state folder, in the order of their names.
    pub fn worktrees(&self) -> Vec<PathBuf> {
        glob(&self.state.join("wt"))
    }

    /// Removes the worktrees and branches, but only what is certainly saved. Gives the integration branch when it has
    /// more than what landed (`$more`).
    pub fn after_landing(&self, id: &str, landed: &str, out: &mut Out) -> Result<String, Failure> {
        let mut kept = String::new();
        let own = format!("lbo/{id}/");
        for folder in self.worktrees() {
            if branch_in(&folder).starts_with(&own) && !self.put_away(&folder) && !self.set_aside(&folder, out) {
                kept.push(' ');
                kept.push_str(&folder.to_string_lossy());
            }
        }
        let mut more = String::new();
        for branch in self.branches(id) {
            if !self.in_landing(id, landed, &branch) {
                kept.push(' ');
                kept.push_str(&branch);
                if branch == format!("lbo/{id}/integration") {
                    more = branch;
                }
            } else if !self.ok(&["branch", "-q", "-D", &branch]) {
                kept.push(' ');
                kept.push_str(&branch);
            }
        }
        let _ = fs::remove_dir_all(self.state.join("graph-int"));
        self.prune()?;
        if !kept.is_empty() {
            out.say(format!("kept, because it may have work that did not land:{kept}"));
        }
        Ok(more)
    }

    /// Forgets worktrees whose folder is gone. A session in its sandbox leaves that to the driver.
    pub fn prune(&self) -> Result<(), Failure> {
        if one_worktree::is_on() { Ok(()) } else { shown(&mut self.git(&["worktree", "prune"])) }
    }

    /// Work of the requirement that is not in the commit, or not committed, each with a space before it.
    pub fn not_landed(&self, id: &str, commit: &str) -> String {
        let mut found = String::new();
        let board = self.board();
        let own = format!("lbo/{id}/");
        for folder in self.worktrees() {
            if !branch_in(&folder).starts_with(&own) {
                continue;
            }
            let name = name_of(&folder);
            let patterns = writes_in(&board, &name);
            let mut left = !git::read(&folder, &["status", "--porcelain", "--untracked-files=no"]).unwrap_or_default().is_empty();
            if !left {
                // a new file counts when a task may write it; else it is build output, as in `park`
                let untracked = stdout_of(&mut git::command(&folder, &["ls-files", "-z", "--others", "--exclude-standard"]));
                left = untracked.split('\0').filter(|file| !file.is_empty()).any(|file| in_paths(file, &patterns) && !self.by_check(file));
            }
            if left {
                found.push(' ');
                found.push_str(&folder.to_string_lossy());
            }
        }
        for branch in self.branches(id) {
            if !self.holds(&branch, commit) {
                found.push(' ');
                found.push_str(&branch);
            }
        }
        found
    }
}

/// The paths that the tasks of a worktree may write.
pub fn writes_in(board: &Value, worktree: &str) -> Vec<String> {
    array(board, "tasks").iter().filter(|task| task_worktree(task) == worktree).flat_map(|task| strings(task, "writes")).collect()
}

/// The branch of a folder; empty when it is on none.
pub fn branch_in(folder: &Path) -> String {
    git::read(folder, &["symbolic-ref", "-q", "--short", "HEAD"]).unwrap_or_default()
}

pub fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}
