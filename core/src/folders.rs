//! Where the files are. A project folder holds what the whole project shares; a lane folder holds one requirement's
//! board and work. Today both are the same path. Every path to a state file is made here.

use std::fs;
use std::path::{Path, PathBuf};

use crate::ledger::Runtime;

/// The step id of the full run for a batch of landings, and the name of its folder: what has landed, on no branch.
pub const FULL_RUN: &str = "full";

pub struct Folders {
    /// The state home, shared by every project: config.json, accounts/, the lock.
    pub home: PathBuf,
    /// backlog.json, map.json, decisions.jsonl, archive.jsonl, drafts/, reqs/, parked/
    pub project: PathBuf,
    /// board.json, spec.md, briefs/, logs/, findings/, wt/
    pub lane: PathBuf,
    /// The person's checkout. Only read, and only through git.
    pub root: PathBuf,
}

impl Folders {
    pub fn config(&self) -> PathBuf {
        self.home.join("config.json")
    }
    pub fn board(&self) -> PathBuf {
        self.lane.join("board.json")
    }
    /// The boards of all projects, for what they share: the account.
    pub fn every_board(&self) -> Vec<PathBuf> {
        let projects = fs::read_dir(self.home.join("projects")).into_iter().flatten().flatten();
        projects.map(|project| project.path().join("board.json")).filter(|board| board.is_file()).collect()
    }
    pub fn finding(&self, name: &str) -> PathBuf {
        self.lane.join("findings").join(name)
    }
    pub fn worktree(&self, name: &str) -> PathBuf {
        self.lane.join("wt").join(name)
    }
    /// The folder a role step works in.
    pub fn worktree_of_step(&self, id: &str) -> PathBuf {
        if id == FULL_RUN { self.lane.join(FULL_RUN) } else { self.worktree("_int") }
    }
    pub fn backlog(&self) -> PathBuf {
        self.project.join("backlog.json")
    }
    pub fn map(&self) -> PathBuf {
        self.project.join("map.json")
    }
    pub fn decisions(&self) -> PathBuf {
        self.project.join("decisions.jsonl")
    }
    pub fn archive(&self) -> PathBuf {
        self.project.join("archive.jsonl")
    }
    pub fn draft(&self, name: &str) -> PathBuf {
        self.project.join("drafts").join(name)
    }
    pub fn parked(&self, name: &str) -> PathBuf {
        self.project.join("parked").join(format!("{name}.json"))
    }
    pub fn requirement(&self, id: &str) -> PathBuf {
        self.project.join("reqs").join(format!("{id}.md"))
    }
    pub fn ledger(&self, runtime: &Runtime) -> PathBuf {
        self.account(runtime, "json")
    }
    pub fn reading(&self, runtime: &Runtime) -> PathBuf {
        self.account(runtime, "reading.json")
    }
    fn account(&self, runtime: &Runtime, ending: &str) -> PathBuf {
        self.home.join("accounts").join(format!("{}-0.{ending}", runtime.name()))
    }
}

/// A name that is safe as part of a file or branch name.
pub fn is_plain_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    !name.is_empty() && !name.starts_with(['.', '-']) && name.chars().all(plain)
}

/// The output of a git command in this folder; None when git fails.
pub fn git(folder: &Path, args: &[&str]) -> Option<String> {
    let answer = std::process::Command::new("git").arg("-C").arg(folder).args(args).output().ok()?;
    answer.status.success().then(|| String::from_utf8_lossy(&answer.stdout).trim().to_string())
}
