//! What a session of an unattended loop asks of lbo-loop: an answer of the Decider or a review, a try of the examples, a
//! landing. The session writes its request in its own state folder (`ask-driver/`) and waits. The driver does the work
//! with records of its own, in a folder that no session can write, and answers there (`answers/`).
//!
//! The same command again, such as after the time limit of a tool, waits for the same request.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

use crate::context::{Ctx, Project, cksum};
use crate::folders::Folders;
use crate::store::{Change, Store};
use crate::{Failure, lock, looks, owner, process};

/// In the environment of a session: the folder with the driver's answers.
pub const MARK: &str = "LBO_DESK";
/// The process id of the driver that answers.
pub const DRIVER: &str = "LBO_DESK_DRIVER";
/// Where a session's requests are, in the state folder.
pub const REQUESTS: &str = "ask-driver";

/// The folder of answers, in a session that asks the driver.
pub fn served() -> Option<PathBuf> {
    std::env::var_os(MARK).filter(|folder| !folder.is_empty()).map(PathBuf::from)
}

/// The driver's own folder for a project: next to lbo's home, never in it, as a session writes there.
pub fn folder_of(home: &Path, state: &Path) -> PathBuf {
    let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let mut all = home.into_os_string();
    all.push("-driver");
    PathBuf::from(all).join(state.file_name().unwrap_or_default())
}

pub struct Answer {
    pub code: u8,
    pub said: String,
    /// What else the driver hands over, by the kind of the request.
    pub more: Value,
}

/// Hands the request in and waits for its answer. The state lock is free meanwhile.
pub fn ask(state: &Path, kind: &str, about: &Value) -> Result<Answer, Failure> {
    let answers = served().ok_or_else(|| Failure::new(1, "only a session of lbo-loop --unattended can ask the driver"))?;
    let requests = state.join(REQUESTS);
    crate::context::make_folder(&requests)?;
    let text = json!({"kind": kind, "about": about}).to_string();
    let name = (0..).map(|n| format!("{kind}-{:08x}-{n}", cksum(text.as_bytes()))).find(|name| {
        // one that was answered and read is a new question now
        !(answers.join(format!("{name}.json")).exists() && requests.join(format!("{name}.read")).exists())
    });
    let name = name.unwrap_or_default();
    let file = requests.join(format!("{name}.json"));
    if !file.exists() {
        let cannot = |e: std::io::Error| Failure::new(1, format!("cannot write {}: {e}", file.display()));
        let part = requests.join(format!("{name}.part"));
        fs::write(&part, &text).map_err(cannot)?;
        fs::rename(&part, &file).map_err(cannot)?;
    }
    let driver = std::env::var(DRIVER).unwrap_or_default();
    let answer = answers.join(format!("{name}.json"));
    let text = lock::while_released(|| loop {
        if let Ok(text) = fs::read_to_string(&answer) {
            return Ok(text);
        }
        if owner::session_over() {
            return Err(Failure::new(1, "the session that asked has ended; lbo-loop's answer is not used"));
        }
        if driver.is_empty() || process::is_gone(&driver) {
            return Err(Failure::new(1, "lbo-loop has ended, so nobody answers. End this session"));
        }
        sleep(Duration::from_millis(100));
    })?;
    let _ = fs::write(requests.join(format!("{name}.read")), "");
    let value: Value = serde_json::from_str(&text).map_err(|e| Failure::new(1, format!("cannot read {}: {e}", answer.display())))?;
    Ok(Answer {
        code: value.get("code").and_then(Value::as_u64).and_then(|code| u8::try_from(code).ok()).unwrap_or(1),
        said: value.get("said").and_then(Value::as_str).unwrap_or_default().to_string(),
        more: value.get("more").cloned().unwrap_or_default(),
    })
}

fn log_of(project: &Project) -> Vec<u8> {
    fs::read(project.state.join("decisions.jsonl")).unwrap_or_default()
}

/// Runs something that may record the person's own answers, and passes what it recorded on to the driver's records. A
/// session has no part in that: it can't write there, and what its own log says is never taken over.
pub fn passing_on<T>(ctx: &Ctx, project: &Project, run: impl FnOnce() -> T) -> T {
    let before = log_of(project);
    let result = run();
    let state = folder_of(&ctx.home, &project.state).join("home/projects");
    let Some(theirs) = fs::read_dir(&state).ok().and_then(|found| found.flatten().map(|entry| entry.path()).find(|path| path.join("board.json").is_file())) else { return result };
    if owner::unattended(&project.state).is_some() {
        return result;
    }
    let after = log_of(project);
    let Some(new) = after.strip_prefix(before.as_slice()).filter(|new| !new.is_empty()) else { return result };
    let entries: Vec<Value> = serde_json::Deserializer::from_slice(new).into_iter().flatten().collect();
    let home = folder_of(&ctx.home, &project.state).join("home");
    let folders = Folders { home, ..looks::folders_of(&theirs, &project.root) };
    let saved = Store::open(&folders).and_then(|store| store.save(Change::default().append(folders.decisions(), &entries)?));
    if let Err(failure) = saved {
        eprintln!("lbo: the next unattended loop will not know this answer: {}", failure.message);
    }
    result
}
