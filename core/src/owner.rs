//! Who owns running work, and whether a person is there (`owner_proc`, `owner_gone`, `is_unattended`, ... of lbo.sh).

use std::fs;
use std::io::IsTerminal;
use std::os::unix::process::parent_id;
use std::path::Path;

use serde_json::Value;

use crate::{Failure, process};

fn ps(field: &str, pid: &str) -> Option<String> {
    process::read(process::command("ps").env("LC_ALL", "C").args(["-o", field, "-p", pid]))
}

/// The start time of a process, the same text in every language setting; empty when `ps` cannot tell.
pub fn started(pid: &str) -> String {
    ps("lstart=", pid).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// This process's ancestors, its parent first, each with what `ps -o <field>=` says about it.
fn ancestors(field: &str) -> impl Iterator<Item = (u32, String)> {
    let mut pid = parent_id();
    let field = field.to_string();
    std::iter::from_fn(move || {
        if pid <= 1 {
            return None;
        }
        let here = pid;
        let said = ps(&field, &here.to_string())?;
        pid = ps("ppid=", &here.to_string()).and_then(|p| p.trim().parse().ok()).unwrap_or(0);
        Some((here, said))
    })
}

/// "pid|start time" of the claude or codex process this command runs under (`owner_proc`).
pub fn owner_proc() -> Option<String> {
    if let Some(pid) = std::env::var("LBO_OWNER_PID").ok().filter(|pid| !pid.is_empty()) {
        return Some(format!("{pid}|{}", started(&pid)));
    }
    let named = |command: &str| matches!(command.rsplit('/').next(), Some("claude" | "codex"));
    let (pid, _) = ancestors("comm=").find(|(_, command)| named(command))?;
    Some(format!("{pid}|{}", started(&pid.to_string())))
}

/// True only when the session "pid|start" has certainly ended; a reused pid has another start time (`owner_gone`).
pub fn owner_gone(owner: &str) -> bool {
    if owner.is_empty() || owner == "null" {
        return false;
    }
    let pid = owner.split('|').next().unwrap_or_default();
    if process::is_gone(pid) {
        return true;
    }
    let was = owner.split_once('|').map_or(owner, |(_, start)| start);
    let now = started(pid);
    if was.is_empty() || now.is_empty() || now == was {
        return false;
    }
    // Up to 0.8.1 it was saved in the language of the shell.
    let local = process::read(process::command("ps").args(["-o", "lstart=", "-p", pid])).unwrap_or_default();
    local.split_whitespace().collect::<Vec<_>>().join(" ") != was
}

/// The command line of a driver: the shell loop of older versions, or this program.
fn is_driver(command: &str) -> bool {
    let mut words = command.split(' ');
    let (program, first) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let script = |word: &str| word.rsplit_once('/').is_some_and(|(_, name)| name == "loop.sh" || name == "lbo-loop");
    (program.ends_with("bash") && script(first)) || (program.ends_with("lbo-core") && first == "drive")
}

/// Is nobody there to say yes? None when a person may be there; otherwise what one who is can do, for a refusal
/// (`is_unattended` and `$way_out`). True in a session of lbo-loop.
pub fn unattended(state: &Path) -> Option<String> {
    let way_out = "If the person is here after all: the same command in a terminal of their own".to_string();
    // Also when the session does not pass the variable on.
    let told = std::env::var_os("LBO_LOOP_SESSION").is_some_and(|value| !value.is_empty());
    if told || ancestors("command=").any(|(_, command)| is_driver(&command)) {
        return Some(way_out);
    }
    // A sandbox can hide both. Then the board tells, but only while lbo-loop still runs: one that was killed leaves its
    // board as it was, and must not speak for the sessions after it.
    let driver = fs::read_to_string(state.join("logs/loop-driver")).unwrap_or_default();
    let driver = driver.trim_end_matches('\n');
    if driver.is_empty() || owner_gone(driver) || std::io::stdin().is_terminal() {
        return None;
    }
    let board: Value = serde_json::from_slice(&fs::read(state.join("board.json")).ok()?).ok()?;
    let is = |name: &str, value: &str| board.get("loop").and_then(|l| l.get(name)).and_then(Value::as_str) == Some(value);
    let pid = driver.split('|').next().unwrap_or_default();
    (is("mode", "auto") && is("autonomy", "decide")).then(|| {
        format!("{way_out}. lbo-loop (process {pid}) works on this project now, so a session without a terminal counts as one of its own")
    })
}

/// The same for what only the person confirms: while lbo-loop works here, only a terminal shows that it is them, also
/// when they watch the loop.
pub fn cannot_confirm(state: &Path) -> Option<String> {
    let driver = fs::read_to_string(state.join("logs/loop-driver")).unwrap_or_default();
    let driver = driver.trim_end_matches('\n');
    let works = !driver.is_empty() && !owner_gone(driver) && !std::io::stdin().is_terminal();
    unattended(state).or_else(|| works.then(|| "lbo-loop works on this project now, so only a terminal of the person's own counts".to_string()))
}

/// Did a session of lbo-loop start this, and has it ended? Then the driver may have started another one.
pub fn session_over() -> bool {
    let set = |name: &str| std::env::var(name).unwrap_or_default();
    let (session, owner) = (set("LBO_LOOP_SESSION"), set("LBO_OWNER_PID"));
    // Codex's sandbox on Linux has process numbers of its own: there, not finding the session proves nothing.
    let namespace = fs::read_link("/proc/self/ns/pid").map(|link| link.to_string_lossy().into_owned()).unwrap_or_default();
    !session.is_empty() && !owner.is_empty() && namespace == set("LBO_OWNER_NS") && process::is_gone(&owner)
}

/// Somebody halted the loop: its session finishes what runs, and starts and lands nothing. `refused` says what is not
/// done (`not_halted`).
pub fn not_halted(state: &Path, refused: &str) -> Result<(), Failure> {
    if std::env::var_os("LBO_LOOP_SESSION").is_none_or(|value| value.is_empty()) {
        return Ok(());
    }
    let board: Value = crate::model::read(&state.join("board.json"))?;
    let field = |name: &str| board.get("loop").and_then(|l| l.get(name)).and_then(Value::as_str).unwrap_or_default();
    if field("status") != "HALT" {
        return Ok(());
    }
    Err(Failure::new(1, format!("the loop is halted ({}), so {refused}. End this session", field("note"))))
}
