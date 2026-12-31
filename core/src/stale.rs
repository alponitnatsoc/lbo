//! `lbo.sh stale`: running work past the limit that shows no commit, file change or running check in that time.
//! `loop.sh` and `lbo.sh recover` read the STALE lines, and the exit code is 1 when there is one.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::Value;

use crate::Failure;
use crate::checks::{self, Check, Watchdog};
use crate::folders::Folders;
use crate::model::{self, Board, text};
use crate::time::{Minutes, Seconds};

/// A running task or role step.
struct Work {
    label: String,
    running: Minutes,
    place: Place,
}

/// Where the work shows activity: a task in its worktree, a role step in the shared worktree or the state folders.
enum Place {
    Task(PathBuf),
    Step,
}

pub fn run(folders: &Folders, limit: Option<&str>, out: &mut String) -> Result<ExitCode, Failure> {
    let limit = limit_from(limit, &folders.config())?;
    let now = Seconds::now();
    let checks = checks::running(folders, now);
    let board: Board = Board::read(folders)?;
    let mut stale = false;
    for work in running_work(&board, folders, now) {
        if work.running >= limit {
            stale |= report_if_stale(&work, folders, &checks, now, limit, out);
        }
    }
    if stale {
        return Ok(ExitCode::from(1));
    }
    let _ = writeln!(out, "ok: nothing stale");
    Ok(ExitCode::SUCCESS)
}

fn limit_from(argument: Option<&str>, config: &Path) -> Result<Minutes, Failure> {
    let limit = match argument {
        Some(argument) => argument.to_string(),
        None => match model::read::<Value>(config)?.get("stale_minutes") {
            None | Some(Value::Null) => "20".to_string(),
            Some(value) => text(value),
        },
    };
    let usage = || Failure::new(1, "usage: lbo.sh stale [minutes]");
    let minutes: u32 = limit.parse().map_err(|_| usage())?;
    Ok(Minutes(minutes.into()))
}

fn running_work(board: &Board, folders: &Folders, now: Seconds) -> Vec<Work> {
    let running = |started: Option<Seconds>| now.since(started.unwrap_or(now)).whole_minutes();
    let tasks = board.tasks.iter().filter(|task| task.is_running()).map(|task| Work {
        label: task.id.clone(),
        running: running(task.started()),
        place: Place::Task(folders.worktree(task.worktree())),
    });
    let steps = board.steps.iter().map(|step| Work {
        label: format!("{}/{}", step.id, step.role),
        running: running(step.started()),
        place: Place::Step,
    });
    tasks.chain(steps).collect()
}

fn report_if_stale(
    work: &Work,
    folders: &Folders,
    checks: &[Check],
    now: Seconds,
    limit: Minutes,
    out: &mut String,
) -> bool {
    let shared = folders.worktree("_int");
    let worktree = match &work.place {
        Place::Task(worktree) => worktree,
        Place::Step => &shared,
    };
    // A running check counts as activity: its watchdog already stops a hung command.
    if show_checks(&work.label, worktree, checks, out) {
        return false;
    }
    let Work { label, running: Minutes(running), .. } = work;
    let Minutes(minutes) = limit;
    let reason = match &work.place {
        Place::Task(worktree) if !worktree.is_dir() => " and it has no worktree to check".to_string(),
        Place::Task(worktree) => {
            if is_active(worktree, now, limit) {
                return false;
            }
            format!(", no commit or file change in its worktree for {minutes}m")
        }
        Place::Step => {
            let lane = ["logs", "findings", "spec.md"].map(|name| folders.lane.join(name));
            let project = ["drafts", "reqs"].map(|name| folders.project.join(name));
            if is_active(&shared, now, limit) || lane.iter().chain(&project).any(|path| is_active(path, now, limit)) {
                return false;
            }
            format!(", no log, finding or file change for {minutes}m")
        }
    };
    let _ = writeln!(out, "STALE {label}: running {running}m{reason}");
    true
}

/// Shows the checks running in this worktree; false when there are none.
fn show_checks(label: &str, worktree: &Path, checks: &[Check], out: &mut String) -> bool {
    let Ok(worktree) = worktree.canonicalize() else { return false };
    let mut found = false;
    for check in checks.iter().filter(|check| check.folder.starts_with(&worktree)) {
        found = true;
        let name = &check.name;
        let elapsed = check.elapsed.as_clock();
        let Seconds(age) = check.since_output.whole();
        let Minutes(limit) = check.limit;
        let _ = match (&check.watchdog, check.usual) {
            (Watchdog::Gone, _) => {
                let group = check.process_group;
                writeln!(out, "ORPHAN {label}: check {name} has no watchdog; stop it: kill -- -{group}")
            }
            (Watchdog::Alive, Some(usual)) if check.elapsed.whole() > Seconds(usual.0 * 1.5).whole() => writeln!(
                out,
                "SLOW {label}: check {name} running {elapsed}, usually {}, last output {age}s ago; it is stopped at {limit}m",
                usual.as_clock(),
            ),
            (Watchdog::Alive, Some(usual)) => writeln!(
                out,
                "CHECKING {label}: {name} running {elapsed} of about {}, last output {age}s ago",
                usual.as_clock(),
            ),
            (Watchdog::Alive, None) => {
                writeln!(out, "CHECKING {label}: {name} running {elapsed}, last output {age}s ago")
            }
        };
    }
    found
}

/// Whether this folder or file had a commit or a change within the limit.
fn is_active(path: &Path, now: Seconds, limit: Minutes) -> bool {
    let recent = |moment: Seconds| now.since(moment) < limit.in_seconds();
    let has_history = path.join(".git").exists();
    (has_history && last_commit(path).is_some_and(recent)) || any_file(path, &recent)
}

fn last_commit(worktree: &Path) -> Option<Seconds> {
    let answer = Command::new("git").arg("-C").arg(worktree).args(["log", "-1", "--format=%ct"]).output().ok()?;
    String::from_utf8(answer.stdout).ok()?.trim().parse().ok().map(Seconds)
}

/// Whether any file here, at any depth, was modified at a moment that passes the test. Links are not followed.
fn any_file(path: &Path, recent: &dyn Fn(Seconds) -> bool) -> bool {
    let Ok(kind) = fs::symlink_metadata(path) else { return false };
    if kind.is_file() {
        return Seconds::modified(path).is_some_and(recent);
    }
    if !kind.is_dir() {
        return false;
    }
    let Ok(entries) = fs::read_dir(path) else { return false };
    entries.flatten().any(|entry| any_file(&entry.path(), recent))
}
