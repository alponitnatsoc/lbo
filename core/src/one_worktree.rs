//! Claude Code's sandbox lets a session write the git data of the worktree that it starts in, and of no other; it can
//! make, move or remove none. So lbo-loop starts a Claude session in the integration worktree, `wt/_int`, and every task
//! of that session runs there, one after another. The driver makes and repairs it before the session, and puts away what
//! other sessions left. Inside the session lbo only changes what is checked out there, and looks at other code in clones
//! of its own.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{Value, json};

use crate::context::{Ctx, Project};
use crate::folders::Folders;
use crate::landing::{Repo, branch_in, fed, in_paths, name_of, shown, writes_in};
use crate::model::{Board, TaskStatus};
use crate::out::Out;
use crate::store::{Change, Store};
use crate::{Failure, cmd, git};

/// In the environment of a session that works this way.
pub const MARK: &str = "LBO_ONE_WORKTREE";

/// Claude Code's own folder in the one that a session starts in. Its sandbox lets nobody remove it.
const CLAUDES: &str = ".claude/.cc-writes";

const NO_HOOKS: [&str; 2] = ["-c", "core.hooksPath=/dev/null"];

pub fn is_on() -> bool {
    std::env::var(MARK).is_ok_and(|value| value == "1")
}

/// A checkout that lbo made as a clone, with a git folder of its own.
pub fn is_clone(folder: &Path) -> bool {
    folder.join(".git").symlink_metadata().is_ok_and(|about| about.is_dir())
}

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

fn not_claudes() -> String {
    format!(":(exclude,top){CLAUDES}")
}

/// Git in `folder`, without the repository's hooks.
fn plain(folder: &Path, args: &[&str]) -> bool {
    git::ok(folder, &[&NO_HOOKS, args].concat())
}

impl Repo<'_> {
    pub fn int_folder(&self) -> PathBuf {
        self.state.join("wt/_int")
    }

    pub fn is_int(&self, folder: &Path) -> bool {
        name_of(folder) == "_int" && folder.parent().is_some_and(|parent| parent.ends_with("wt"))
    }

    /// A worktree of this repository, as git made it: a folder whose `.git` file leads to its data, which leads back.
    fn is_sound(&self, folder: &Path) -> bool {
        let is_file = |path: &Path| path.symlink_metadata().is_ok_and(|about| about.is_file());
        let Some((_, common)) = git::git_folder(&self.root) else { return false };
        folder.symlink_metadata().is_ok_and(|about| about.is_dir())
            && is_file(&folder.join(".git"))
            && git::git_folder(folder).is_some_and(|(own, its)| {
                let back = fs::read_to_string(own.join("gitdir")).unwrap_or_default();
                let here = fs::canonicalize(folder).map(|folder| folder.join(".git")).unwrap_or_default();
                its == common && own.parent() == Some(common.join("worktrees").as_path()) && is_file(&own.join("HEAD")) && fs::canonicalize(back.trim_end()).is_ok_and(|back| back == here)
            })
    }

    /// What is changed or new in this checkout, without what git ignores; None when git cannot tell.
    fn unsaved(&self, folder: &Path) -> Option<bool> {
        git::read(folder, &["--no-optional-locks", "status", "--porcelain", "--untracked-files=normal", "--", ":/", &not_claudes()]).map(|found| !found.is_empty())
    }

    fn is_on_a_branch(&self, folder: &Path) -> bool {
        let head = git::read(folder, &["rev-parse", "-q", "--verify", "HEAD"]).unwrap_or_default();
        !head.is_empty() && self.read(&["for-each-ref", "--count=1", "--contains", &head, "refs/heads", "refs/tags"]).is_some_and(|found| !found.is_empty())
    }

    /// On no branch, with nothing of its own.
    pub fn is_at_rest(&self, folder: &Path) -> bool {
        branch_in(folder).is_empty() && self.unsaved(folder) == Some(false) && self.is_on_a_branch(folder)
    }

    /// Checks out the last commit of the person's branch, on no branch, as in a new worktree. Only when nothing is lost.
    pub fn rest(&self, folder: &Path) -> bool {
        if self.unsaved(folder) != Some(false) || !self.is_on_a_branch(folder) {
            return false;
        }
        let Some(head) = self.rev("HEAD^{commit}") else { return false };
        plain(folder, &["checkout", "-q", "--detach", &head]) && plain(folder, &["clean", "-ffdxq", "-e", &format!("/{CLAUDES}")])
    }

    /// The same, after what is saved nowhere else went to a branch under lbo-old/kept/.
    pub fn rest_keeping(&self, folder: &Path, out: &mut Out) -> bool {
        let head = git::read(folder, &["rev-parse", "-q", "--verify", "HEAD"]).unwrap_or_default();
        if head.is_empty() {
            return false;
        }
        let on = branch_in(folder);
        let short = on.strip_prefix("lbo/").filter(|short| !short.is_empty()).unwrap_or("_int").replace('/', "-");
        let mut commit = head.clone();
        if self.unsaved(folder) != Some(false) {
            let index = self.state.join(format!("logs/.index.{}", std::process::id()));
            if let Some(real) = git::read(folder, &["rev-parse", "--path-format=absolute", "--git-path", "index"]) {
                let _ = fs::copy(real, &index);
            }
            // What was staged and then edited again is saved nowhere else either: as the commit before the last one.
            let staged = crate::process::read(git::command(folder, &["write-tree"]).env("GIT_INDEX_FILE", &index));
            let with_index = |args: &[&str]| crate::process::read(git::command(folder, args).env("GIT_INDEX_FILE", &index));
            let tree = with_index(&["add", "-A", "--", ":/", &not_claudes()]).and_then(|_| with_index(&["write-tree"]));
            let _ = fs::remove_file(&index);
            let Some(tree) = tree else { return false };
            let mut parent = head.clone();
            if let Some(staged) = staged.filter(|staged| *staged != tree && git::read(folder, &["rev-parse", "HEAD^{tree}"]).as_ref() != Some(staged)) {
                let Some(saved) = git::read(folder, &["commit-tree", &staged, "-p", &head, "-m", "What was staged"]) else { return false };
                parent = saved;
            }
            let Some(saved) = git::read(folder, &["commit-tree", &tree, "-p", &parent, "-m", &format!("What was not saved in {}", if on.is_empty() { "the worktree" } else { &on })]) else { return false };
            commit = saved;
        }
        if commit != head || !self.is_on_a_branch(folder) {
            let mut n = 1;
            while self.rev(&format!("refs/heads/lbo-old/kept/{short}-{n}")).is_some() {
                n += 1;
            }
            let kept = format!("lbo-old/kept/{short}-{n}");
            if !plain(&self.root, &["branch", "--no-track", &kept, &commit]) {
                return false;
            }
            out.say(format!("kept, with files or commits that are saved nowhere else: {kept}"));
        }
        let _ = plain(folder, &["rebase", "--quit"]);
        plain(folder, &["reset", "-q", "--hard"]) && plain(folder, &["clean", "-ffdq", "-e", &format!("/{CLAUDES}")]) && self.rest(folder)
    }

    /// In a session: the worktree on this branch. Work that it has on no branch comes along, and other work is kept.
    pub fn int_on(&self, branch: &str, out: &mut Out) -> Result<(), Failure> {
        let folder = self.int_folder();
        if !self.is_sound(&folder) {
            return die(format!("{} is not there, or no worktree of this repository any more, and a session cannot make one. End this session: lbo-loop makes it again before the next", folder.display()));
        }
        let on = branch_in(&folder);
        if on == branch {
            return Ok(());
        }
        let same = || self.tree_of(branch) == git::read(&folder, &["rev-parse", "HEAD^{tree}"]).unwrap_or_default() && self.is_on_a_branch(&folder);
        if !(on.is_empty() && same() || self.rest_keeping(&folder, out)) {
            return die(format!("{} has work that git could not save, so it stays as it is, on {}", folder.display(), if on.is_empty() { "no branch" } else { &on }));
        }
        shown(git::command(&folder, &["checkout", "-q", branch, "--"]).stdout(Stdio::null()))
    }

    /// Other code for a check, in an empty folder of lbo's: a clone that shares this repository's objects.
    pub fn clone_at(&self, folder: &Path, commit: &str) -> Result<(), Failure> {
        let (root, path) = (self.root.to_string_lossy().into_owned(), folder.to_string_lossy().into_owned());
        let mut clone = vec!["clone".to_string(), "-q".into(), "--shared".into(), "--no-checkout".into(), "--origin".into(), "lbo".into(), "--template=".into()];
        // As in a worktree, the repository's own settings count, such as line ends.
        let config = git::git_folder(&self.root).map(|(_, common)| common.join("config")).unwrap_or_default();
        let has = |name: &str| self.ok(&["config", "--local", "--get", name]);
        if config.is_file() && !has("core.worktree") && git::read(&self.root, &["config", "--local", "--bool", "core.bare"]).as_deref() != Some("true") {
            clone.extend(["-c".to_string(), format!("include.path={}", config.display())]);
        }
        clone.extend(["--".to_string(), root, path]);
        let words: Vec<&str> = clone.iter().map(String::as_str).collect();
        shown(self.git(&words).stdout(Stdio::null()))?;
        shown(&mut git::command(folder, &["-c", "core.hooksPath=/dev/null", "checkout", "-q", "--force", "--detach", commit]))
    }

    /// Gives a branch another name. `git branch -m` also writes the repository's settings, which a session in its sandbox
    /// cannot; lbo's branches have none there, so the two refs are enough.
    pub fn rename_branch(&self, from: &str, to: &str) -> Result<(), Failure> {
        if !is_on() {
            return shown(&mut self.git(&["branch", "-m", from, to]));
        }
        let Some(at) = self.rev(&format!("refs/heads/{from}")) else { return die(format!("there is no branch {from}")) };
        let both = format!("start\ncreate refs/heads/{to} {at}\ndelete refs/heads/{from} {at}\nprepare\ncommit\n");
        let answer = fed(&mut self.git(&["update-ref", "--stdin"]), both.as_bytes(), false);
        if answer.is_some_and(|answer| answer.status.success()) { Ok(()) } else { die(format!("git could not rename {from} to {to}")) }
    }

    /// Moves a folder away without asking git anything about it.
    fn move_to_kept(&self, folder: &Path) -> Option<PathBuf> {
        let kept = self.state.join("kept");
        fs::create_dir_all(&kept).ok()?;
        let to = (1..).map(|n| kept.join(format!("{}-{n}", name_of(folder)))).find(|to| to.symlink_metadata().is_err())?;
        fs::rename(folder, &to).ok().map(|()| to)
    }
}

/// Lock files that a session left when it was stopped. Nothing else works in lbo's worktrees between two sessions.
fn unlock(folder: &Path) {
    let Some((own, _)) = git::git_folder(folder) else { return };
    for file in fs::read_dir(own).into_iter().flatten().flatten().map(|entry| entry.path()) {
        if file.extension().is_some_and(|end| end == "lock") && file.symlink_metadata().is_ok_and(|about| about.is_file()) {
            let _ = fs::remove_file(file);
        }
    }
}

/// Whether somebody still works in one of lbo's worktrees: a running task in its own, or a running step, in any.
pub fn is_in_use(board: &Value, state: &Path) -> bool {
    let has = |name: &str| state.join("wt").join(name).join(".git").exists();
    let any = || fs::read_dir(state.join("wt")).into_iter().flatten().flatten().any(|folder| folder.path().join(".git").exists());
    let runs = |task: &&Value| crate::landing::field(task, "status") == "IN_PROGRESS";
    let mut tasks = crate::landing::array(board, "tasks").iter().filter(runs);
    tasks.any(|task| has(crate::landing::task_worktree(task)) || has("_int")) || (!crate::landing::array(board, "steps").is_empty() && any())
}

/// What the driver does before each Claude session, outside the sandbox: the integration worktree is there, sound, and on
/// the branch of the requirement that is open, with what is not committed in it. Without one, it is on no branch at the
/// last commit of the person's branch, ready for whichever comes next. Gives its folder.
pub fn prepare(ctx: &Ctx, project: &Project, out: &mut Out) -> Result<PathBuf, Failure> {
    let repo = Repo::new(ctx, project)?;
    let Some(head) = repo.rev("HEAD^{commit}") else {
        return die("this repository has no commit yet, and lbo needs one to begin from. Commit something first (git commit --allow-empty -m start)");
    };
    let filters = git::own_filters(&repo.root);
    if !filters.is_empty() {
        return die(format!(
            "this repository's own git settings name a filter program ({}). lbo-loop starts no program that a session could have put there, so it cannot make the worktree of a Claude session. \
             Move it to your own settings: git config --global {} \"<program>\", then git config --local --unset {0}",
            filters.join(", "), filters.first().map(String::as_str).unwrap_or_default()
        ));
    }
    let folder = repo.int_folder();
    let parent = repo.state.join("wt");
    if !parent.symlink_metadata().is_ok_and(|about| about.is_dir()) {
        return die(format!("{} is not a folder", parent.display()));
    }
    let board = repo.board();
    let integration = repo.integration();
    let has_branch = |branch: &str| repo.rev(&format!("refs/heads/{branch}^{{commit}}")).is_some();
    let open = !repo.fid.is_empty() && has_branch(&integration);
    if folder.symlink_metadata().is_ok() && !repo.is_sound(&folder) {
        match repo.move_to_kept(&folder) {
            Some(to) => out.say(format!("{} was no worktree of this repository any more; what was there is in {}", folder.display(), to.display())),
            None => return die(format!("{} is no worktree of this repository, and cannot be moved away", folder.display())),
        }
    }
    if folder.symlink_metadata().is_err() {
        shown(&mut repo.git(&["worktree", "prune"]))?;
        let path = folder.to_string_lossy();
        shown(repo.git(&[&NO_HOOKS[..], &["worktree", "add", "-q", "--force", "--detach", &path, &head]].concat()).stdout(Stdio::null()))?;
    }
    unlock(&folder);
    let on = branch_in(&folder);
    if open {
        repo.int_on(&integration, out)?;
    } else if !(on.is_empty() && repo.rest(&folder)) && !repo.rest_keeping(&folder, out) {
        return die(format!("{} has work that git could not save. Look at it, then: lbo clean", folder.display()));
    }
    for other in repo.worktrees().into_iter().filter(|other| *other != folder && other.symlink_metadata().is_ok_and(|about| about.is_dir())) {
        if repo.is_sound(&other) {
            unlock(&other);
            put_other_away(&repo, &board, &other, out)?;
        } else if let Some(to) = repo.move_to_kept(&other) {
            out.say(format!("{} was no worktree of this repository any more; what was there is in {}", other.display(), to.display()));
        }
    }
    for kind in cmd::worktrees::KINDS {
        cmd::worktrees::leftovers(&repo, kind, out);
    }
    if !repo.fid.is_empty() {
        bring_tasks(&repo, &board, out)?;
    }
    Ok(folder)
}

/// The worktree of a task, from a session that had more than one: its work is saved on its branch, and the folder goes.
fn put_other_away(repo: &Repo, board: &Value, folder: &Path, out: &mut Out) -> Result<(), Failure> {
    let branch = branch_in(folder);
    if !repo.fid.is_empty() && branch.starts_with(&format!("lbo/{}/", repo.fid)) {
        cmd::park::save(board, folder, &format!("WIP {} (kept by lbo-loop)", name_of(folder)))?;
    }
    if !repo.put_away(folder) && !repo.set_aside(folder, out) {
        out.say(format!("git cannot remove or move the worktree {}", folder.display()));
    }
    Ok(())
}

/// Tasks that are not finished and had a worktree of their own go on in the one of the requirement, with their work.
fn bring_tasks(repo: &Repo, board: &Value, out: &mut Out) -> Result<(), Failure> {
    let waits = |task: &&Value| !matches!(crate::landing::field(task, "status"), "DONE" | "IN_PROGRESS") && repo.wt_of(crate::landing::field(task, "id")) != "_int";
    let moved: Vec<String> = crate::landing::array(board, "tasks").iter().filter(waits).map(|task| crate::landing::field(task, "id").to_string()).collect();
    if moved.is_empty() {
        return Ok(());
    }
    let folder = repo.int_folder();
    let folders = Folders { home: repo.ctx.home.clone(), project: repo.state.clone(), lane: repo.state.clone(), root: repo.root.clone() };
    let store = Store::open(&folders)?;
    let mut now = Board::read(&folders)?;
    for id in moved {
        let branch = repo.branch_of(&repo.wt_of(&id));
        let is_there = repo.rev(&format!("refs/heads/{branch}^{{commit}}")).is_some();
        let mut note = None;
        if is_there && !repo.holds(&branch, &repo.integration()) {
            let patterns = writes_in(board, &repo.wt_of(&id));
            let range = format!("{}...{branch}", repo.integration());
            let files = git::read(&repo.root, &["-c", "core.quotePath=false", "diff", "--no-ext-diff", "--no-textconv", "--name-only", "--no-renames", &range, "--"]);
            let outside: Option<Vec<String>> = files.map(|files| files.lines().filter(|file| !in_paths(file, &patterns)).map(str::to_string).collect());
            let why = match outside {
                None => Some("cannot be compared with the integration branch".to_string()),
                Some(outside) if !outside.is_empty() => Some(format!("changes files that it may not write ({})", outside.join(", "))),
                Some(_) if !git::ok(&repo.root, &["merge-tree", "--write-tree", &repo.integration(), &branch]) => Some(format!("conflicts with {}", repo.integration())),
                Some(_) => None,
            };
            if let Some(why) = why {
                let n = (1..).find(|n| repo.rev(&format!("refs/heads/lbo-old/{}/{n}/{id}", repo.fid)).is_none()).unwrap_or(1);
                let old = format!("lbo-old/{}/{n}/{id}", repo.fid);
                if repo.rename_branch(&branch, &old).is_err() {
                    return die(format!("git could not rename {branch} to {old}"));
                }
                out.say(format!("{id}: its work so far {why}, and is kept: {old}"));
                note = Some(format!("Its work so far is on {old} and {why}: look at it there (git show), and bring over what is right."));
            } else {
                // A merge that somebody began is theirs to finish, and git merges nothing over files that are not committed.
                let waits = git::ok(&folder, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]) || repo.unsaved(&folder) != Some(false);
                if waits || !plain(&folder, &["merge", "-q", "--no-edit", "--no-ff", "-m", &format!("Merge the work of {id} so far"), &branch]) {
                    if !waits {
                        let _ = plain(&folder, &["merge", "--abort"]);
                    }
                    out.say(format!("{id}: its work so far is on {branch}, and not merged yet: the worktree has work that is not committed"));
                    note = Some(format!("Its work so far is on {branch}, not merged yet: when what is in the worktree is committed, git merge {branch}"));
                }
            }
        }
        let Some(task) = now.task_mut(&id).filter(|task| task.status != TaskStatus::Done) else { continue };
        task.wt = Some("_int".to_string());
        if let Some(note) = note {
            let mut handoff = task.handoff.take().filter(Value::is_object).unwrap_or_else(|| json!({}));
            let mut notes: Vec<Value> = handoff.get("notes").and_then(Value::as_array).cloned().unwrap_or_default();
            notes.push(json!(note));
            if let Some(map) = handoff.as_object_mut() {
                map.insert("notes".to_string(), json!(notes));
            }
            task.handoff = Some(handoff);
        }
    }
    store.save(Change::default().json(folders.board(), &now)?)
}

/// After the last session: an integration worktree without work of its own goes. It is made again when it is needed.
pub fn put_away_if_unused(ctx: &Ctx, project: &Project) {
    let Ok(repo) = Repo::new(ctx, project) else { return };
    let folder = repo.int_folder();
    if repo.is_sound(&folder) && repo.is_at_rest(&folder) {
        let _ = repo.put_away(&folder);
    }
}
