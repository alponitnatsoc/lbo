//! What the front end knows before a command runs: the state home, the skill folder, and for a command in a
//! repository its checkout and state folder (`ensure_home`, `root`, `project_path`, `state`, ... of lbo.sh).

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::folders::Folders;
use crate::{Failure, git, model, store};

pub struct Ctx {
    /// LBO_HOME, or ~/.agent-orchestrator; as given, since messages print it.
    pub home: PathBuf,
    /// LBO_SKILL_DIR, or the folder above the launcher's.
    pub skill_dir: PathBuf,
    /// The folder of the launcher.
    pub source_dir: PathBuf,
    /// The launcher that was started (`$self`): what briefs and permission rules name.
    pub script: PathBuf,
}

/// A repository and the folder that holds its state (`$r` and `$s`).
pub struct Project {
    pub root: PathBuf,
    pub state: PathBuf,
}

impl Project {
    pub fn board(&self) -> PathBuf {
        self.state.join("board.json")
    }
}

/// A path as a shell reads it: in quotes only when it needs them.
pub fn in_shell(path: &str) -> String {
    if path.chars().all(|c| c.is_alphanumeric() || "/_.-+@%:,".contains(c)) { path.to_string() } else { format!("'{}'", path.replace('\'', "'\\''")) }
}

impl Ctx {
    pub fn new(script: PathBuf) -> Ctx {
        let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let home = set("LBO_HOME").unwrap_or_else(|| set("HOME").unwrap_or_default().join(".agent-orchestrator"));
        let source_dir = script.parent().map(Path::to_path_buf).unwrap_or_default();
        let skill_dir = set("LBO_SKILL_DIR").unwrap_or_else(|| source_dir.parent().map(Path::to_path_buf).unwrap_or_default());
        let mut defaults = skill_dir.join("templates/config.json");
        if !defaults.is_file() {
            defaults = source_dir.join("../templates/config.json");
        }
        if defaults.is_file() {
            model::set_config_defaults(defaults);
        }
        Ctx { home, skill_dir, source_dir, script }
    }

    /// The command that calls lbo.sh, for a shell: its path in the skill folder, which permission rules and briefs name.
    pub fn lbo(&self) -> String {
        in_shell(&format!("{}/scripts/lbo.sh", self.skill_dir.display()))
    }

    /// The version in SKILL.md; empty when it cannot be read.
    pub fn version(&self) -> String {
        let text = fs::read_to_string(self.skill_dir.join("SKILL.md")).unwrap_or_default();
        let found = text.lines().find_map(|line| line.strip_prefix("  version: \"")?.strip_suffix('"'));
        found.unwrap_or_default().to_string()
    }

    pub fn config_path(&self) -> PathBuf {
        self.home.join("config.json")
    }

    /// The settings in effect (`load_config`).
    pub fn config(&self) -> Result<Value, Failure> {
        let home = self.home.clone();
        let folders = Folders { home, project: PathBuf::new(), lane: PathBuf::new(), root: PathBuf::new() };
        model::read_config(&folders).map_err(|failure| {
            eprintln!("{}", failure.message);
            Failure::new(1, format!("cannot load settings from {}", self.config_path().display()))
        })
    }

    pub fn ensure_home(&self) -> Result<(), Failure> {
        for name in ["accounts", "projects"] {
            make_folder(&self.home.join(name))?;
        }
        let config = self.config_path();
        if !config.exists() && !config.is_symlink() {
            place(&config, "{}\n")?;
            place(&self.home.join(".config-overrides"), "")?;
        }
        Ok(())
    }

    /// The state folder of the checkout at `root`, whether it exists or not.
    pub fn project_path(&self, root: &Path) -> PathBuf {
        let name = root.file_name().unwrap_or(root.as_os_str()).as_encoded_bytes();
        let sum = cksum(root.as_os_str().as_encoded_bytes());
        let mut path = self.home.clone().into_os_string();
        path.push(format!("/projects/{}-{sum}", plain_name(name)));
        PathBuf::from(path)
    }

    /// The main checkout of the repository around the current folder, also from a linked worktree or with a separate
    /// Git directory (`root`).
    pub fn root(&self) -> Result<PathBuf, Failure> {
        let here = Path::new(".");
        let asked = ["rev-parse", "--path-format=absolute", "--absolute-git-dir", "--git-common-dir", "--show-toplevel"];
        let Some(paths) = git::read(here, &asked) else {
            let mut folders: Vec<_> = fs::read_dir(here).into_iter().flatten().flatten().map(|entry| entry.file_name()).collect();
            folders.sort();
            let below = folders.iter().find(|name| !name.as_encoded_bytes().starts_with(b".") && here.join(name).join(".git").exists());
            let below = below.map_or(String::new(), |name| format!("; there is one in ./{}, run from there", name.to_string_lossy()));
            return Err(Failure::new(1, format!("not inside a git repository{below}")));
        };
        let mut paths = paths.splitn(3, '\n');
        let (git_dir, common, top) = (paths.next().unwrap_or_default(), paths.next().unwrap_or_default(), paths.next().unwrap_or_default());
        if common == git_dir {
            return Ok(self.cloned_from(Path::new(top)).unwrap_or_else(|| PathBuf::from(top)));
        }
        let listed = git::read(here, &["worktree", "list", "--porcelain"]).unwrap_or_default();
        let primary = listed.lines().next().and_then(|line| line.strip_prefix("worktree ")).unwrap_or_default();
        // A bare repository has no primary checkout. A folder with a .git file pointing to it stands in for one.
        let config = format!("{common}/config");
        if git::read(here, &["config", "--file", &config, "--bool", "core.bare"]).as_deref() == Some("true") {
            let stands_in = Path::new(common).parent().filter(|folder| folder.join(".git").exists());
            return stands_in.map(Path::to_path_buf).ok_or_else(|| {
                Failure::new(1, "a bare repository with worktrees has no main checkout, which lbo needs to land work; use a normal clone")
            });
        }
        if !primary.is_empty() && Path::new(primary).join(".git").exists() {
            return Ok(PathBuf::from(primary));
        }
        // With a separate Git directory, Git reports the metadata path even for the main worktree. Recover its checkout
        // from the project previously initialized.
        let mut known: Vec<_> = fs::read_dir(self.home.join("projects")).into_iter().flatten().flatten().map(|e| e.path()).collect();
        known.sort();
        for project in known {
            let Some(text) = fs::read(project.join("repo.json")).ok() else { continue };
            let Some(repo) = serde_json::from_slice::<Value>(&text).ok() else { continue };
            let Some(root) = repo.get("root").and_then(Value::as_str) else { continue };
            if git::read(Path::new(root), &["rev-parse", "--absolute-git-dir"]).as_deref() == Some(common) {
                return Ok(PathBuf::from(root));
            }
        }
        Err(Failure::new(1, "cannot identify the primary checkout from this linked worktree; run lbo init from the primary checkout first"))
    }

    /// The checkout that lbo cloned into a state folder, when `top` is such a clone (`Repo::clone_at`).
    fn cloned_from(&self, top: &Path) -> Option<PathBuf> {
        let name = top.file_name()?.to_str()?;
        let state = top.parent()?;
        let is_ours = (name == "full" || name == "try" || name.starts_with("build-")) && state.parent()? == fs::canonicalize(self.home.join("projects")).ok()?;
        let repo: Value = serde_json::from_slice(&fs::read(state.join("repo.json")).ok().filter(|_| is_ours)?).ok()?;
        repo.get("root").and_then(Value::as_str).map(PathBuf::from)
    }

    /// The repository around the current folder and its state, made on first use (`state`).
    pub fn project(&self) -> Result<Project, Failure> {
        let root = self.root()?;
        if !root.is_dir() {
            return Err(Failure::silent(1));
        }
        let mut existing = self.home.as_path();
        while !existing.is_dir() {
            match existing.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => existing = parent,
                _ => existing = Path::new("."),
            }
        }
        let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if real(existing).starts_with(real(&root)) {
            return Err(Failure::new(1, format!("LBO_HOME ({}) is inside the repository. State must stay outside it: unset LBO_HOME. If the sandbox blocks the default location, stop and report BLOCKED: sandbox", self.home.display())));
        }
        self.ensure_home()?;
        // A killed command left a change half made: finish it before anything here reads the state.
        if self.home.join(".unfinished.json").exists() {
            store::settle(&self.home)?;
        }
        let state = self.project_path(&root);
        for name in ["briefs", "wt", "reqs", "logs", "drafts", "findings"] {
            make_folder(&state.join(name))?; // also for state made by an older version
        }
        let board = state.join("board.json");
        if !board.is_file() {
            let remote = git::read(&root, &["remote", "get-url", "origin"]).unwrap_or_default();
            let root_text = Value::from(root.to_string_lossy()).to_string();
            let repo = format!("{{\n  \"root\": {root_text},\n  \"remote\": {}\n}}\n", Value::from(remote));
            place(&state.join("repo.json"), &repo)?;
            if !board.is_file() {
                let template = self.template("board.json");
                let empty = fs::read_to_string(&template).map_err(|e| Failure::new(1, format!("cannot read {}: {e}", template.display())))?;
                place(&board, &empty)?;
            }
        }
        Ok(Project { root, state })
    }

    pub fn template(&self, name: &str) -> PathBuf {
        self.skill_dir.join("templates").join(name)
    }

    /// The backlog, or an empty one to read when there is none yet (`backlog_file`).
    pub fn backlog_file(&self, state: &Path) -> PathBuf {
        let own = state.join("backlog.json");
        if own.is_file() { own } else { self.template("backlog.json") }
    }
}

pub fn make_folder(path: &Path) -> Result<(), Failure> {
    fs::create_dir_all(path).map_err(|e| Failure::new(1, format!("cannot create {}: {e}", path.display())))
}

/// Creates a file with this content unless it is there; never half-written, never over another's (`place`).
pub fn place(file: &Path, text: &str) -> Result<(), Failure> {
    if file.exists() {
        return Ok(());
    }
    let mut name = file.as_os_str().to_owned();
    name.push(format!(".new.{}", std::process::id()));
    let new = PathBuf::from(name);
    let written = fs::File::create(&new).and_then(|mut f| f.write_all(text.as_bytes()));
    let placed = written.and_then(|()| match fs::hard_link(&new, file) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    });
    let _ = fs::remove_file(&new);
    if file.exists() {
        return Ok(());
    }
    let why = placed.err().map_or(String::new(), |e| format!(": {e}"));
    Err(Failure::new(1, format!("cannot write {}{why}", file.display())))
}

/// A name with everything but letters, digits, `.`, `_` and `-` replaced, in the language of this process.
pub fn plain_name(name: &[u8]) -> String {
    plain(name, by_characters())
}

/// `tr -c 'A-Za-z0-9._-' '_'`: macOS tr replaces a character by one `_` in a UTF-8 locale, GNU tr each of its bytes.
fn plain(name: &[u8], by_characters: bool) -> String {
    let kept = |c: char| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' };
    match std::str::from_utf8(name) {
        Ok(text) if by_characters => text.chars().map(kept).collect(),
        _ => name.iter().map(|byte| kept(char::from(*byte))).collect(),
    }
}

fn by_characters() -> bool {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()));
    cfg!(target_os = "macos") && locale.is_some_and(|value| value.to_ascii_lowercase().replace('-', "").contains("utf8"))
}

/// The first number `cksum` prints for these bytes (POSIX CRC).
/// What `"$folder"/*` names: no hidden files, in the shell's order. Empty when there is no such folder.
pub fn glob(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries.map(|entry| entry.file_name()).filter(|name| !name.as_encoded_bytes().starts_with(b".")).collect();
    names.sort_by(|a, b| crate::sys::collate(a, b));
    names.into_iter().map(|name| folder.join(name)).collect()
}

pub fn cksum(bytes: &[u8]) -> u32 {
    let mut length = bytes.len() as u64;
    let mut tail = Vec::new();
    while length != 0 {
        tail.push((length & 0xff) as u8);
        length >>= 8;
    }
    let mut crc: u32 = 0;
    for byte in bytes.iter().chain(&tail) {
        crc ^= u32::from(*byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 == 0 { crc << 1 } else { (crc << 1) ^ 0x04c1_1db7 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::{cksum, plain};

    #[test]
    fn matches_the_shell_tools() {
        assert_eq!(cksum(b""), 4_294_967_295);
        assert_eq!(cksum(b"/tmp/x/repo"), crate::process::read(crate::process::command("sh").args(["-c", "printf %s /tmp/x/repo | cksum | cut -d' ' -f1"])).and_then(|s| s.parse().ok()).unwrap_or(0));
        assert_eq!(plain("aé b".as_bytes(), true), "a__b");
        assert_eq!(plain("aé b".as_bytes(), false), "a___b");
    }
}
