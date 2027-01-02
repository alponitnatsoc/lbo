//! The acceptance examples, run on the code from before the change. When all of them pass there, the request already works:
//! building something only to see a test fail would add what nobody asked for.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::cmd::testdiff::is_test_file;
use crate::landing::{Repo, array, field};
use crate::folders::Folders;
use crate::model::{Backlog, Board, Item};
use crate::proof::{append, records_in};
use crate::store::{Change, Store};
use crate::trust::Kind;
use crate::{Failure, check_sandbox, desk, looks};

/// One acceptance line that a command can test.
pub struct Example {
    /// Its number in the list, from 1.
    pub line: usize,
    pub text: String,
    /// The command that tests this line alone; None while nothing names one.
    pub command: Option<String>,
}

fn log(repo: &Repo) -> std::path::PathBuf {
    repo.state.join("logs/examples.jsonl")
}

/// The lines that a command can test, each with its own: the one named in `named`, or the line's proof when no other line has the
/// same. What only the person can judge is left out.
pub fn of_item(item: &Item, named: &BTreeMap<String, String>) -> Vec<Example> {
    let lines = item.accept_lines();
    let shared = |proof: &str| lines.iter().filter(|line| line.proof.as_deref() == Some(proof)).count() > 1;
    let testable = lines.iter().enumerate().filter(|(_, line)| line.proof.as_deref() != Some("person") && !line.text.trim().is_empty());
    testable
        .filter_map(|(at, line)| {
            let own = line.proof.clone().filter(|proof| !shared(proof));
            let command = named.get(&(at + 1).to_string()).cloned().or(own).filter(|command| !command.trim().is_empty());
            // a line without any proof is not testable, until somebody names a command
            (command.is_some() || line.proof.is_some()).then(|| Example { line: at + 1, text: line.text.clone(), command })
        })
        .collect()
}

/// Do the examples have to be seen before product code is written? In a session of an unattended loop, and where lbo-loop lands.
pub fn are_needed() -> bool {
    desk::served().is_some() || check_sandbox::on().is_some()
}

impl Repo<'_> {
    pub fn full_item(&self) -> Option<Item> {
        serde_json::from_value(self.item()?).ok()
    }

    pub fn record_examples(&self, seen: &Value) -> Result<(), Failure> {
        append(&log(self), seen)
    }

    /// The last run of the examples of this requirement.
    pub fn examples_seen(&self) -> Option<Value> {
        records_in(&log(self)).into_iter().rfind(|seen| field(seen, "req") == self.fid)
    }

    /// Why the examples still have to run, with the way on. None when they ran, or when there is none to run.
    pub fn examples_missing(&self) -> Option<String> {
        if !are_needed() || self.kind() != Kind::Behavior {
            return None;
        }
        let item = self.full_item()?;
        let lines = of_item(&item, &BTreeMap::new());
        let seen = self.examples_seen().unwrap_or_default();
        let ran = |text: &str| array(&seen, "lines").iter().any(|line| field(line, "text") == text);
        if lines.iter().all(|line| ran(&line.text)) {
            return None;
        }
        Some(format!(
            "  the acceptance examples of {fid} have not run on the code from before. First one task that writes only tests: one for each of these lines, with exactly its example:{list}\n  \
             Then, before any product code: lbo.sh examples '{{\"<number of the line>\": \"<command that runs only its test>\"}}'. When all pass, {fid} already works and is parked",
            fid = self.fid,
            list = lines.iter().map(|line| format!("\n    {}. {}", line.line, line.text)).collect::<String>()
        ))
    }
}

/// A task that writes more than tests does not start before the examples ran.
pub fn refuse_before(repo: &Repo, task: &str) -> Result<(), Failure> {
    if desk::served().is_none() {
        return Ok(());
    }
    let board = repo.board();
    let Some(task) = array(&board, "tasks").iter().find(|row| field(row, "id") == task) else { return Ok(()) };
    let writes = crate::landing::strings(task, "writes");
    if !writes.is_empty() && writes.iter().all(|path| is_test_file(path.to_ascii_lowercase().as_bytes())) {
        return Ok(());
    }
    repo.examples_missing().map_or(Ok(()), |missing| Err(Failure::new(1, format!("{} writes product code, so it was not started:\n{missing}", field(task, "id")))))
}

/// What ran, as it is recorded.
pub fn seen(repo: &Repo, old: &str, lines: &[(Example, u8, String)]) -> Value {
    let lines: Vec<Value> = lines.iter().map(|(example, code, log)| json!({"line": example.line, "text": example.text, "cmd": example.command, "rc": code, "log": log})).collect();
    json!({"req": repo.fid, "old": old, "lines": lines})
}

/// The texts of the lines that passed on the old code, and whether that is all of them.
pub fn already_work(seen: &Value) -> (Vec<String>, bool) {
    let lines = array(seen, "lines");
    let works: Vec<String> = lines.iter().filter(|line| line.get("rc").and_then(Value::as_u64) == Some(0)).map(|line| field(line, "text").to_string()).collect();
    let all = !works.is_empty() && works.len() == lines.len();
    (works, all)
}

/// Why the requirement is set aside, for the person: each example, and how lbo saw it.
pub fn already_works(seen: &Value) -> String {
    let proof: Vec<String> = array(seen, "lines").iter().map(|line| format!("\"{}\" (this test passed: {})", field(line, "text"), field(line, "cmd"))).collect();
    format!("already works: nothing was built, because lbo tried every example on the code as it was, and each already holds: {}", proof.join("; "))
}

/// The requirement says from now on which of its examples worked before it was built: the report names them.
pub fn keep_worked(repo: &Repo, works: &[String]) -> Result<(), Failure> {
    let folders = Folders { home: repo.ctx.home.clone(), ..looks::folders_of(&repo.state, &repo.root) };
    let store = Store::open(&folders)?;
    let mut backlog = Backlog::read(&folders)?.unwrap_or_default();
    if let Some(item) = backlog.item_mut(&repo.fid) {
        item.other.insert("already_worked".to_string(), json!(works));
    }
    store.save(Change::default().json(folders.backlog(), &backlog)?)
}

/// Takes checks off the board and the requirement again that an earlier try of the examples had added.
pub fn take_out(repo: &Repo, checks: &[String]) -> Result<(), Failure> {
    let folders = Folders { home: repo.ctx.home.clone(), ..looks::folders_of(&repo.state, &repo.root) };
    let store = Store::open(&folders)?;
    let mut board = Board::read(&folders)?;
    let mut backlog = Backlog::read(&folders)?.unwrap_or_default();
    board.feature.checks.retain(|check| !checks.contains(check));
    if let Some(item) = backlog.item_mut(&repo.fid) {
        item.checks.retain(|check| !checks.contains(check));
    }
    store.save(Change::default().json(folders.board(), &board)?.json(folders.backlog(), &backlog)?)
}

/// Is this file a test, or run by one of the commands?
pub fn is_proof(path: &Path, commands: &[String]) -> bool {
    let name = path.to_string_lossy();
    is_test_file(name.to_ascii_lowercase().as_bytes()) || commands.iter().any(|command| crate::trust::runs_file(command, &name))
}
