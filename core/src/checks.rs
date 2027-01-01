//! Checks that `lbo.sh exec` is running now, from the logs/<name>.log.run record each one keeps.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::folders::Folders;
use crate::model;
use crate::process::is_gone;
use crate::time::{Minutes, Seconds};

#[derive(Deserialize)]
struct Record {
    pid: u32,
    pg: u32,
    name: String,
    cwd: PathBuf,
    log: PathBuf,
    start: f64,
    max: i64,
    usual: Option<f64>,
}

pub enum Watchdog {
    Alive,
    /// The command lives on without the `lbo.sh exec` that would stop it.
    Gone,
}

pub struct Check {
    pub watchdog: Watchdog,
    pub name: String,
    pub folder: PathBuf,
    pub process_group: u32,
    pub elapsed: Seconds,
    pub usual: Option<Seconds>,
    pub limit: Minutes,
    pub since_output: Seconds,
    pub log: PathBuf,
    /// Neither the command nor its watchdog runs any more; `running` leaves these out.
    pub ended: bool,
}

/// The running checks, in the order of their names. The record of a check that has ended is deleted.
pub fn running(folders: &Folders, now: Seconds) -> Vec<Check> {
    let mut checks = recorded(&folders.lane.join("logs"), now);
    checks.retain(|check| !check.ended);
    checks
}

/// Every record in this logs folder, also of a check that has ended, which is shown once: its record is deleted.
pub fn recorded(logs: &Path, now: Seconds) -> Vec<Check> {
    let Ok(entries) = fs::read_dir(logs) else { return Vec::new() };
    let mut paths: Vec<PathBuf> =
        entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "run")).collect();
    paths.sort();
    let mut checks = Vec::new();
    for path in paths {
        // An unreadable record may be one that is being written at this moment: leave it alone.
        let Ok(record) = model::read::<Record>(&path) else { continue };
        let alive = !is_gone(&record.pid.to_string());
        let ended = !alive && is_gone(&record.pg.to_string());
        let since_output = now.since(Seconds::modified(&record.log).unwrap_or(now));
        if ended {
            let _ = fs::remove_file(&path); // another command may have deleted it first
        }
        checks.push(Check {
            watchdog: if alive { Watchdog::Alive } else { Watchdog::Gone },
            name: record.name,
            folder: record.cwd,
            process_group: record.pg,
            elapsed: now.since(Seconds(record.start)),
            usual: record.usual.map(Seconds),
            limit: Minutes(record.max),
            since_output,
            log: record.log,
            ended,
        });
    }
    checks
}
