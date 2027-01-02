//! What a session of an unattended loop asks of lbo-loop: an answer of the Decider or a review, a try of the examples, a
//! landing. The session writes its request in its own state folder (`ask-driver/`) and waits. The driver does the work
//! with records of its own, in a folder that no session can write, and answers there (`answers/`).
//!
//! The same command again, such as after the time limit of a tool, waits for the same request.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::context::{Ctx, Project, cksum};
use crate::folders::Folders;
use crate::store::{Change, Store};
use crate::{Failure, lock, looks, outside, owner, process};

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

/// What the person's commands can change, as it was before one.
struct Seen {
    log: Vec<u8>,
    backlog: Value,
    map: Value,
    requests: BTreeSet<String>,
}

fn json_in(file: &Path) -> Value {
    fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn requests_in(state: &Path) -> BTreeSet<String> {
    let names = fs::read_dir(state.join("drafts")).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
    names.filter(|name| name.ends_with(".request.md")).collect()
}

impl Seen {
    fn of(state: &Path) -> Seen {
        let log = fs::read(state.join("decisions.jsonl")).unwrap_or_default();
        Seen { log, backlog: json_in(&state.join("backlog.json")), map: json_in(&state.join("map.json")), requests: requests_in(state) }
    }
}

/// The fields that differ between `before` and `after` are changed in `mine` too; the others stay as they are there.
fn take_fields(mine: &mut Value, before: &Value, after: &Value) {
    let (Some(mine), Some(after)) = (mine.as_object_mut(), after.as_object()) else { return };
    let empty = Map::new();
    let before = before.as_object().unwrap_or(&empty);
    for name in before.keys().chain(after.keys()).filter(|name| *name != "items" && before.get(*name) != after.get(*name)) {
        match after.get(name) {
            Some(value) => mine.insert(name.clone(), value.clone()),
            None => mine.remove(name),
        };
    }
}

fn items(backlog: &Value) -> &[Value] {
    backlog.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn named<'a>(backlog: &'a Value, id: &Value) -> Option<&'a Value> {
    items(backlog).iter().find(|item| item.get("id") == Some(id))
}

/// The same for a backlog, requirement by requirement. What a session had changed before is not taken over with it.
fn take_backlog(mine: &mut Value, before: &Value, after: &Value) {
    take_fields(mine, before, after);
    let Some(list) = mine.get_mut("items").and_then(Value::as_array_mut) else { return };
    for (at, item) in items(after).iter().enumerate() {
        let Some(id) = item.get("id") else { continue };
        let was = named(before, id);
        if was == Some(item) {
            continue;
        }
        match (list.iter_mut().find(|own| own.get("id") == Some(id)), was) {
            (Some(own), Some(was)) => take_fields(own, was, item),
            (Some(own), None) => *own = item.clone(),
            (None, None) => list.insert(at.min(list.len()), item.clone()),
            (None, Some(_)) => {} // a session had put it there; the person changed it, but did not accept it
        }
    }
    list.retain(|own| own.get("id").is_none_or(|id| named(before, id).is_none() || named(after, id).is_some()));
}

fn has_ended(item: &Value) -> bool {
    item.get("checkpoint").is_some_and(Value::is_object) || item.get("status").and_then(Value::as_str).is_some_and(|status| status == "DONE" || status == "PARTIAL")
}

/// Runs a command that only the person gives, and passes what it changed on to the driver's records: answers, requests, and
/// the backlog. A session has no part in that: it can't write there, and what it writes in its own state is never taken over.
pub fn passing_on<T>(ctx: &Ctx, project: &Project, run: impl FnOnce() -> T) -> T {
    let folder = folder_of(&ctx.home, &project.state);
    let Some(theirs) = fs::read_dir(folder.join("home/projects")).ok().and_then(|found| found.flatten().map(|entry| entry.path()).find(|path| path.join("board.json").is_file())) else { return run() };
    let before = Seen::of(&project.state);
    let result = run();
    let after = Seen::of(&project.state);
    let same = before.log == after.log && before.backlog == after.backlog && before.map == after.map && before.requests == after.requests;
    if same || owner::unattended(&project.state).is_some() {
        return result;
    }
    if let Err(failure) = pass(&folder, &theirs, project, &before, &after) {
        eprintln!("lbo: lbo-loop does not know this yet; it does when it starts again: {}", failure.message);
    }
    result
}

fn pass(folder: &Path, theirs: &Path, project: &Project, before: &Seen, after: &Seen) -> Result<(), Failure> {
    let folders = Folders { home: folder.join("home"), ..looks::folders_of(theirs, &project.root) };
    let _calm = lock::while_released(|| outside::calm(folder))?;
    let store = Store::open(&folders)?;
    let mut change = Change::default();
    if let Some(new) = after.log.strip_prefix(before.log.as_slice()).filter(|new| !new.is_empty()) {
        let entries: Vec<Value> = serde_json::Deserializer::from_slice(new).into_iter().flatten().collect();
        change = change.append(folders.decisions(), &entries)?;
    }
    if before.backlog != after.backlog {
        for file in [folders.backlog(), folder.join("known.json")].into_iter().filter(|file| file.is_file()) {
            let mut mine = json_in(&file);
            take_backlog(&mut mine, &before.backlog, &after.backlog);
            change = change.json(file, &mine)?;
        }
    }
    if before.map != after.map && folders.map().is_file() {
        let mut mine = json_in(&folders.map());
        take_fields(&mut mine, &before.map, &after.map);
        change = change.json(folders.map(), &mine)?;
    }
    let new = items(&after.backlog).iter().filter_map(|item| item.get("id")).filter(|id| named(&before.backlog, id).is_none()).filter_map(Value::as_str);
    let texts = new.map(|id| format!("reqs/{id}.md")).chain(after.requests.difference(&before.requests).map(|name| format!("drafts/{name}")));
    for name in texts {
        if let Ok(text) = fs::read_to_string(project.state.join(&name)) {
            change = change.text(theirs.join(&name), text);
        }
    }
    store.save(change)?;
    // A landing that the person took back says nothing about a later one.
    for item in items(&before.backlog).iter().filter(|item| has_ended(item)) {
        let id = item.get("id").unwrap_or(&Value::Null);
        if !named(&after.backlog, id).is_some_and(has_ended) {
            crate::proof::append(&folder.join("landings.jsonl"), &json!({"req": id, "state": "undone"}))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::take_backlog;
    use serde_json::json;

    #[test]
    fn only_what_the_person_changed() {
        let mut mine = json!({"land": "ff", "items": [{"id": "A", "status": "PARKED", "checks": ["x"]}, {"id": "B", "status": "PENDING"}]});
        // the session had taken the check out, added C and set docs, before the person took A up again and added D
        let before = json!({"land": "ff", "docs": ["**"], "items": [{"id": "A", "status": "PARKED", "checks": []}, {"id": "B", "status": "PENDING"}, {"id": "C", "status": "PENDING"}]});
        let after = json!({"land": "ff", "docs": ["**"], "items": [{"id": "A", "status": "PENDING", "checks": []}, {"id": "D", "status": "PENDING"}, {"id": "B", "status": "PENDING"}, {"id": "C", "status": "PARKED"}]});
        take_backlog(&mut mine, &before, &after);
        assert_eq!(mine, json!({"land": "ff", "items": [{"id": "A", "status": "PENDING", "checks": ["x"]}, {"id": "D", "status": "PENDING"}, {"id": "B", "status": "PENDING"}]}));
    }
}
