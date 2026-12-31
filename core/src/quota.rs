//! Whether one more agent may run: the free part of the usage window, and the number of agents at once. Nothing here
//! changes a file.

use crate::Failure;
use crate::folders::Folders;
use crate::ledger::{Config, Ledger, Reading, Runtime, WINDOW};
use crate::model::{self, Backlog, Board, Gate, amount};
use crate::store::BUSY;
use crate::time::{Minutes, Seconds};

/// How long a figure counts that 0.9.0 saved, without what the ledger showed at that moment.
const FRESH: Minutes = Minutes(10);

const IF_ENDED: &str = "If its agent has replied or is gone: lbo.sh finish <id> <status> (a step: finish <id> <role> <status>), or lbo.sh recover";

/// A task or role step that is running now.
struct Running {
    label: String,
    est: f64,
}

fn running(board: &Board) -> Vec<Running> {
    let tasks = board.tasks.iter().filter(|task| task.is_running()).map(|task| Running {
        label: task.id.clone(),
        est: amount(&task.est_pct).unwrap_or(0.0),
    });
    let steps = board.steps.iter().map(|step| Running {
        label: format!("{}/{}", step.id, step.role),
        est: amount(&step.est_pct).unwrap_or(0.0),
    });
    tasks.chain(steps).collect()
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

/// The estimates of all running work on this runtime, in every project. A board that cannot be read is left out: its own
/// commands report it.
pub fn running_pct(folders: &Folders, runtime: &Runtime) -> f64 {
    let boards = folders.every_board().into_iter().filter_map(|file| model::read::<Board>(&file).ok());
    let on_runtime = boards.filter(|board| board.run.runtime.as_deref().unwrap_or("claude") == runtime.name());
    on_runtime.flat_map(|board| running(&board)).map(|work| work.est).sum()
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
        let by_figure = reading.and_then(|reading| Used::by_figure(&reading, ledger, running_pct(folders, runtime), now));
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
    reserve: f64,
    /// The person's own share. Nothing may use it, closing work included.
    keep: f64,
}

impl Quota {
    pub fn read(folders: &Folders, board: &Board, config: &Config, runtime: &Runtime, ledger: &Ledger, now: Seconds) -> Result<Quota, Failure> {
        let used = Used::read(folders, runtime, ledger, now)?;
        Ok(Quota { used, running: running(board), reserve: config.reserve_pct.unwrap_or(10.0), keep: runtime.plan.keep_pct.unwrap_or(0.0) })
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
        let reserve = if is_closing { "the reserve included".to_string() } else { format!("{}% is the reserve", self.reserve) };
        let reserve = if self.keep > 0.0 { format!("{reserve}, {}% is kept for the person", self.keep) } else { reserve };
        Err(Failure::new(
            BUSY,
            format!(
                "{label} was not started: it needs {est}% and {free}% is free. Used: {pct}% ({source}); limit {limit}% ({reserve}).{hint} If the real figure is lower: lbo.sh usage <pct> [reset] (only a figure the person read from /usage or /status). Else a smaller slice, or lbo.sh loop wait"
            ),
        ))
    }
}
