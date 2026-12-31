//! Whether one more agent may run: the free part of the usage window, and the number of agents at once. Nothing here
//! changes a file.

use std::path::{Path, PathBuf};

use crate::Failure;
use crate::folders::Folders;
use crate::ledger::{Config, Ledger, Reading, Runtime, WINDOW};
use crate::model::{self, Backlog, Board, Gate, amount};
use crate::process::is_gone;
use crate::store::BUSY;
use crate::time::{Minutes, Seconds};

/// How long a figure counts that 0.9.0 saved, without what the ledger showed at that moment.
const FRESH: Minutes = Minutes(10);

const IF_ENDED: &str = "If its agent has replied or is gone: lbo.sh finish <id> <status> (a step: finish <id> <role> <status>), or lbo.sh recover";

/// A task or role step that is running now.
struct Running {
    label: String,
    est: f64,
    started: Option<Seconds>,
    owner: Option<String>,
}

impl Running {
    /// Whether it may still use the account. A row stays on the board when its session is killed or its repository deleted, and
    /// must not take room from every later window. It stops counting when the session has ended, or began longer ago than a
    /// window lasts. `at` is the moment asked about.
    fn is_live(&self, at: Seconds) -> bool {
        let is_recent = self.started.is_some_and(|started| at.since(started) < Seconds(WINDOW));
        is_recent && !self.owner.as_deref().and_then(|owner| owner.split('|').next()).is_some_and(is_gone)
    }
}

fn running(board: &Board) -> Vec<Running> {
    let tasks = board.tasks.iter().filter(|task| task.is_running()).map(|task| Running {
        label: task.id.clone(),
        est: amount(&task.est_pct).unwrap_or(0.0),
        started: task.started(),
        owner: task.owner.clone(),
    });
    let steps = board.steps.iter().map(|step| Running {
        label: format!("{}/{}", step.id, step.role),
        est: amount(&step.est_pct).unwrap_or(0.0),
        started: step.started(),
        owner: step.owner.clone(),
    });
    tasks.chain(steps).collect()
}

/// How the measured figure of work that ends now changes the ledger; None when it does not belong to the window that is open.
/// Live work is in the ledger with its estimate, which the figure replaces. Of other work a figure of the person may have what
/// it used already, so nothing is taken off for it.
pub fn correction(board: &Board, label: &str, ledger: &Ledger, actual: Option<f64>, now: Seconds) -> Option<f64> {
    let work = running(board).into_iter().find(|work| work.label == label)?;
    if work.is_live(now) {
        return actual.map(|actual| actual - work.est).or(ledger.is_carried_over().then_some(0.0));
    }
    let more = actual.map(|actual| (actual - work.est).max(0.0));
    let was_carried_over = work.is_live(carried_from(ledger.last_reset(), now));
    let Some(end) = ledger.window_end() else {
        return was_carried_over.then(|| more.unwrap_or(0.0));
    };
    let is_of_this_window = work.started.is_some_and(|started| started.0 >= end.0 - WINDOW);
    if is_of_this_window || was_carried_over { more } else { actual }
}

fn labels(running: &[Running]) -> String {
    running.iter().map(|work| work.label.as_str()).collect::<Vec<_>>().join(" ")
}

pub fn is_any_running(board: &Board) -> bool {
    !running(board).is_empty()
}

pub fn refuse_past_max_parallel(board: &Board, runtime: &Runtime, label: &str) -> Result<(), Failure> {
    let running = running(board);
    match runtime.plan.max_parallel {
        Some(limit) if running.len() as u64 >= limit => Err(Failure::new(
            BUSY,
            format!(
                "{label} was not started: {} of {limit} agents run already ({}), the max_parallel of {}. Wait for one to finish. {IF_ENDED}",
                running.len(),
                labels(&running),
                runtime.name()
            ),
        )),
        _ => Ok(()),
    }
}

/// Whether the active requirement is between VERIFY and LAND. The gate moves only when every task is DONE, so a task
/// started here comes from a failing check, an accepted finding or the docs: the requirement cannot land without it.
pub fn is_closing(board: &Board) -> bool {
    matches!(board.feature.gate, Some(Gate::Verify | Gate::Review | Gate::Docs | Gate::Land))
}

/// The same for a role step. Others (an analyst, a validator that audits the suite, a step for another backlog item) can
/// wait for the next window.
pub fn is_closing_step(folders: &Folders, board: &Board, id: &str, role: &str) -> Result<bool, Failure> {
    let closes = ["verifier", "diagnostician", "security", "performance", "architect", "docs", "decider"];
    if !is_closing(board) || !closes.contains(&role) {
        return Ok(false);
    }
    let is_other_item = board.active() != Some(id) && Backlog::read(folders)?.is_some_and(|backlog| backlog.item(id).is_some());
    Ok(!is_other_item)
}

/// The estimates of the work that a window begins with which follows this reset: it ran when the last one ended, and nothing
/// says how much of it came after. One that began two windows ago can have no part in a window that is open now.
pub fn carried_pct(folders: &Folders, runtime: &Runtime, reset: Seconds, now: Seconds) -> f64 {
    running_pct(folders, runtime, carried_from(Some(reset), now))
}

fn carried_from(reset: Option<Seconds>, now: Seconds) -> Seconds {
    Seconds(reset.map_or(f64::MIN, |reset| reset.0).max(now.0 - WINDOW))
}

/// The live work on this runtime, with the board it is on, in every project. A board that cannot be read is left out: its
/// own commands report it.
fn live_work(folders: &Folders, runtime: &Runtime, at: Seconds) -> Vec<(PathBuf, Vec<Running>)> {
    let boards = folders.every_board().into_iter().filter_map(|file| model::read::<Board>(&file).ok().map(|board| (file, board)));
    let on_runtime = boards.filter(|(_, board)| board.run.runtime.as_deref().unwrap_or("claude") == runtime.name());
    let live = on_runtime.map(|(file, board)| (file, running(&board).into_iter().filter(|work| work.is_live(at)).collect::<Vec<_>>()));
    live.filter(|(_, work)| !work.is_empty()).collect()
}

/// The sum of its estimates.
pub fn running_pct(folders: &Folders, runtime: &Runtime, now: Seconds) -> f64 {
    live_work(folders, runtime, now).iter().flat_map(|(_, work)| work).map(|work| work.est).sum()
}

/// `<project>: <its work>` for each other project, for the message.
fn in_other_projects(folders: &Folders, runtime: &Runtime, now: Seconds) -> String {
    let own = folders.board();
    let others = live_work(folders, runtime, now).into_iter().filter(|(file, _)| *file != own);
    let names = others.map(|(file, work)| {
        let project = file.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
        format!("{project}: {}", labels(&work))
    });
    names.collect::<Vec<_>>().join("; ")
}

/// What is used of the window that is open now, in percent, and how lbo knows. The rules are at `Ledger`.
pub struct Used {
    pub pct: f64,
    pub source: String,
    /// When it stops counting.
    pub until: Option<Seconds>,
}

impl Used {
    pub fn read(folders: &Folders, runtime: &Runtime, ledger: &Ledger, now: Seconds) -> Result<Used, Failure> {
        let reading = Reading::read(folders, runtime)?;
        let by_figure = reading.and_then(|reading| Used::by_figure(&reading, ledger, running_pct(folders, runtime, now), now));
        Ok(by_figure.unwrap_or_else(|| Used {
            pct: rounded(ledger.used()),
            source: "ledger of estimates, running work included".to_string(),
            until: ledger.window_end(),
        }))
    }

    /// None when the figure does not belong to the window that is open now.
    fn by_figure(reading: &Reading, ledger: &Ledger, running: f64, now: Seconds) -> Option<Used> {
        let (figure, at) = (amount(&reading.used_pct)?, reading.measured_at()?);
        let age = now.since(at);
        let was_reset = ledger.was_reset_since(at);
        let is_outdated = match reading.reset() {
            Some(reset) => reset <= now || (was_reset && !reading.is_longer_limit()),
            None => was_reset || age >= Seconds(WINDOW),
        };
        if age < Seconds(0.0) || is_outdated {
            return None;
        }
        let since = match amount(&reading.ledger_pct) {
            None if age < FRESH.in_seconds() => running,
            None => return None,
            Some(_) if was_reset => ledger.used(),
            Some(before) => (ledger.used() - before + amount(&reading.running_pct).unwrap_or(0.0)).max(0.0),
        };
        Some(Used {
            pct: rounded(figure + since),
            source: format!("measured {figure}% {} ago, the rest is estimates of work since or running then", age.as_clock()),
            until: reading.reset().or(ledger.window_end()).or(Some(Seconds(at.0 + WINDOW))),
        })
    }
}

/// Sums of tenths are not exact.
fn rounded(percent: f64) -> f64 {
    (percent * 100.0).round() / 100.0
}

/// Whether one more piece of work fits.
pub struct Quota {
    used: Used,
    /// What runs on this board, for the message.
    running: Vec<Running>,
    elsewhere: String,
    reserve: f64,
    /// The person's own share. Nothing may use it, closing work included.
    keep: f64,
}

impl Quota {
    pub fn read(folders: &Folders, board: &Board, config: &Config, runtime: &Runtime, ledger: &Ledger, now: Seconds) -> Result<Quota, Failure> {
        let used = Used::read(folders, runtime, ledger, now)?;
        Ok(Quota {
            used,
            running: running(board),
            elsewhere: in_other_projects(folders, runtime, now),
            reserve: config.reserve_pct.unwrap_or(10.0),
            keep: runtime.plan.keep_pct.unwrap_or(0.0),
        })
    }

    pub fn used(&self) -> &Used {
        &self.used
    }

    /// What new work may still use; below zero when the window is overdrawn. Closing work may use the reserve.
    pub fn free(&self, is_closing: bool) -> f64 {
        rounded(self.limit(is_closing) - self.used.pct)
    }

    fn limit(&self, is_closing: bool) -> f64 {
        if is_closing { 100.0 - self.keep } else { 100.0 - self.keep - self.reserve }
    }

    pub fn refuse_past_limit(&self, label: &str, est: f64, is_closing: bool) -> Result<(), Failure> {
        let limit = self.limit(is_closing);
        if est > limit {
            return Err(Failure::new(1, format!("{label} was not started: it needs {est}%, and even an empty window has {limit}% for it. Waiting does not help: split it")));
        }
        let free = self.free(is_closing);
        if est <= free {
            return Ok(());
        }
        let Used { pct, source, .. } = &self.used;
        let hint = if self.running.is_empty() { String::new() } else { format!(" Running here: {}. {IF_ENDED}.", labels(&self.running)) };
        let elsewhere = if self.elsewhere.is_empty() { String::new() } else { format!(" Running in other projects: {}.", self.elsewhere) };
        let reserve = if is_closing { "the reserve included".to_string() } else { format!("{}% is the reserve", self.reserve) };
        let reserve = if self.keep > 0.0 { format!("{reserve}, {}% is kept for the person", self.keep) } else { reserve };
        Err(Failure::new(
            BUSY,
            format!(
                "{label} was not started: it needs {est}% and {free}% is free. Used: {pct}% ({source}); limit {limit}% ({reserve}).{hint}{elsewhere} If the real figure is lower: lbo.sh usage <pct> [reset] (only a figure the person read from /usage or /status). Else a smaller slice, or lbo.sh loop wait"
            ),
        ))
    }
}
