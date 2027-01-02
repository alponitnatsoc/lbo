//! The loop's own state: running, waiting for the usage window, halted, done; and the usage readings.

use std::fmt::Write;
use std::time::Duration;

use crate::Failure;
use crate::args::Args;
use crate::calibration;
use crate::decisions;
use crate::folders::Folders;
use crate::ledger::{Config, Ledger, RATE_LIMIT, RETRY, Reading, Runtime, is_within_window};
use crate::model::{self, Backlog, Board, ItemStatus, LoopStatus, number};
use crate::quota::{self, Quota, Used};
use crate::requirement::is_startable;
use crate::status::requests_to_add;
use crate::store::{Change, Store};
use crate::time::Seconds;
use crate::trust::settle_kind;

const USAGE: &str = "usage: lbo.sh loop <run | halt | done> [\"note\"]  |  wait [resume_at] [--rate-limit]  |  note \"<text>\"  |  mode <auto | interactive>  |  runtime <name>";
const HALTED_BY_DRIVER: &str = "wrapper halt";

pub fn run(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let usage = || Failure::new(1, USAGE);
    let store = Store::open(folders)?;
    let mut board = Board::read(folders)?;
    let set = |board: &mut Board, status: LoopStatus, note: &[&str]| -> Result<(), Failure> {
        board.run.status = Some(status);
        board.run.wait_until = None;
        match note {
            [] => {}
            [note] => board.run.note = Some(note.to_string()),
            _ => return Err(usage()),
        }
        Ok(())
    };
    if args.option("session").is_some() && board.is_halted() && matches!(words.first(), Some(&("run" | "done"))) {
        return Err(Failure::new(1, format!("the loop is halted ({}). A session of lbo-loop leaves that as it is: end this session", board.run.note.as_deref().unwrap_or_default())));
    }
    match words.as_slice() {
        ["run", note @ ..] => set(&mut board, LoopStatus::Run, note)?,
        ["halt", note @ ..] => set(&mut board, LoopStatus::Halt, note)?,
        ["done", note @ ..] => {
            // The end of an unattended run must not leave checks behind that nobody has run.
            if board.run.autonomy.as_deref() == Some("decide") && let Some(checks) = args.option("not-run") {
                return Err(Failure::new(1, format!("not done yet: these checks were deferred to the full run, and it has not run on what is there now: {checks}. lbo.sh deferred has the commands")));
            }
            if note.len() > 1 {
                return Err(usage());
            }
            let left = args.option("not-passed").map(|checks| format!("deferred, not passed: {checks}"));
            let note: Vec<String> = note.iter().map(|note| note.to_string()).chain(left).collect();
            set(&mut board, LoopStatus::Done, &[])?;
            if !note.is_empty() {
                board.run.note = Some(note.join("; "));
            }
        }
        ["note", note] => board.run.note = Some(note.to_string()),
        ["mode", mode @ ("auto" | "interactive")] => {
            board.run.mode = Some(mode.to_string());
            // Left by an unattended run that ended, or was killed. With a person present, nothing is decided for them.
            if (*mode == "interactive" || args.option("attended").is_some()) && board.run.autonomy.as_deref() == Some("decide") {
                board.run.autonomy = Some("halt".to_string());
            }
        }
        ["runtime", wanted] => {
            switch_runtime(folders, &mut board, wanted)?;
        }
        ["wait", rest @ ..] => {
            let limited = rest.contains(&"--rate-limit");
            let moment = match rest.iter().filter(|word| **word != "--rate-limit").collect::<Vec<_>>().as_slice() {
                [] => None,
                [moment] => Some(Seconds(moment.parse().map_err(|_| usage())?)),
                _ => return Err(usage()),
            };
            return wait(folders, &store, board, moment, limited, out);
        }
        // The next three are for loop.sh.
        ["begin", runtime, autonomy @ ("halt" | "decide")] => {
            begin(folders, args, &mut board, runtime, autonomy, out)?;
            // What a person started without saying what it changes goes on without them.
            let mut backlog = Backlog::read(folders)?.filter(|_| *autonomy == "decide").unwrap_or_default();
            if board.active().and_then(|id| backlog.item_mut(id)).filter(|item| item.status == Some(ItemStatus::Active)).is_some_and(settle_kind) {
                return store.save(Change::default().json(folders.board(), &board)?.json(folders.backlog(), &backlog)?);
            }
        }
        ["wake"] => return wake(folders, &store, board, out),
        ["relay", order @ ..] if !order.is_empty() => return relay(folders, &store, board, order, out),
        _ => return Err(usage()),
    }
    store.save(Change::default().json(folders.board(), &board)?)?;
    if words.first() != Some(&"begin") {
        let _ = writeln!(out, "loop: {}", words.join(" "));
    }
    Ok(())
}

fn books(folders: &Folders, board: &Board, now: Seconds) -> Result<(Runtime, Ledger), Failure> {
    let config: Config = model::read_config(folders)?;
    let runtime = Runtime::find(folders, &config, None, board)?;
    let ledger = Ledger::read(folders, &runtime, now)?;
    Ok((runtime, ledger))
}

fn save(folders: &Folders, store: &Store, board: &Board, runtime: &Runtime, ledger: &Ledger) -> Result<(), Failure> {
    store.save(Change::default().json(folders.board(), board)?.json(folders.ledger(runtime), ledger)?)
}

fn switch_runtime(folders: &Folders, board: &mut Board, name: &str) -> Result<(), Failure> {
    let config: Config = model::read_config(folders)?;
    let current = board.run.runtime.as_deref().unwrap_or("claude");
    let wanted = Runtime::find(folders, &config, Some(name), board)?;
    if wanted.name() != current && quota::is_any_running(board) {
        return Err(Failure::new(1, format!("work runs on {current} and is counted there. Finish it first, or run lbo.sh recover if its session has ended; then switch to {}", wanted.name())));
    }
    board.run.runtime = Some(wanted.name().to_string());
    Ok(())
}

/// A person may stop the loop while the driver is querying the runtimes or preparing to wake.
fn stopped(board: &Board, out: &mut String) -> bool {
    let status = match board.run.status {
        Some(LoopStatus::Done) => "DONE",
        Some(LoopStatus::Halt) => "HALT",
        _ => return false,
    };
    let _ = writeln!(out, "stop {status} {}", board.run.note.as_deref().unwrap_or_default());
    true
}

/// The window is used up: wait for its reset. Without a time given, the best one known is used.
fn wait(folders: &Folders, store: &Store, mut board: Board, given: Option<Seconds>, limited: bool, out: &mut String) -> Result<(), Failure> {
    let now = Seconds::now();
    if let Some(moment) = given.filter(|moment| *moment <= now || moment.since(now).0 > 8.0 * 86400.0) {
        let why = format!("{} is not a time within the next 8 days; it is in seconds since 1970 (date +%s)", moment.0);
        return Err(Failure::new(1, why));
    }
    let (runtime, mut ledger) = books(folders, &board, now)?;
    let moment = given.or(ledger.resume_at()).or(ledger.window_end());
    // The figure `start` uses; a damaged reading is replaced below.
    let used = Used::read(folders, &runtime, &ledger, now).map_or(ledger.used(), |used| used.pct);
    let last = Reading::read(folders, &runtime).unwrap_or_default().unwrap_or_default();
    if limited && used > 0.0 && used < 100.0 && !last.is_limit_tried_again(now) {
        calibration::rescale(&mut board, used);
        let _ = writeln!(out, "lbo still counted {used}% used: estimates are raised to match");
    }
    let halted = board.is_halted();
    if !halted {
        board.run.status = Some(LoopStatus::Wait);
        board.run.wait_until = moment.map(|moment| number(moment.0.floor()));
    }
    if let Some(moment) = moment {
        ledger.wait_for(moment, now);
    }
    if limited {
        ledger.fill(); // before the reading is saved below, which notes what the ledger showed
    }
    let mut change = Change::default().json(folders.board(), &board)?.json(folders.ledger(&runtime), &ledger)?;
    if limited {
        // A real limit is a measurement too: the window is full, whatever an earlier figure said.
        let mut reading = last;
        measure(&mut reading, Some(100.0), moment.map(|moment| moment.0), Some(RATE_LIMIT), now);
        note_ledger(&mut reading, &ledger, quota::running_pct(folders, &runtime, now));
        change = change.json(folders.reading(&runtime), &reading)?;
    }
    store.save(change)?;
    let _ = match moment {
        _ if halted => writeln!(out, "loop: stays HALT ({}); the usage is recorded", board.run.note.as_deref().unwrap_or_default()),
        Some(moment) => writeln!(out, "loop: WAIT, the window resets in {}", moment.since(now).as_clock()),
        None => writeln!(out, "loop: WAIT, reset time unknown (lbo-loop tries again in 15 minutes)"),
    };
    Ok(())
}

fn measure(reading: &mut Reading, used: Option<f64>, resets: Option<f64>, source: Option<&str>, now: Seconds) {
    reading.used_pct = used.map(number);
    reading.resets_at = resets.map(number);
    reading.at = Some(number(now.0.floor()));
    reading.source = source.map(String::from);
    (reading.ledger_pct, reading.running_pct) = (None, None);
}

/// Saves the ledger's value next to the figure, so that what it gains later can be added to the figure.
fn note_ledger(reading: &mut Reading, ledger: &Ledger, running: f64) {
    reading.ledger_pct = Some(number(ledger.used()));
    reading.running_pct = Some(number(running));
}

/// Whether a waiting loop may go on: prints `run <why>` or `wait <seconds>`. Several loops can wait on one account; the
/// first to wake starts the new window, and the others go on without touching what the first has recorded since.
fn wake(folders: &Folders, store: &Store, mut board: Board, out: &mut String) -> Result<(), Failure> {
    if stopped(&board, out) {
        return Ok(());
    }
    if board.run.status != Some(LoopStatus::Wait) {
        let _ = writeln!(out, "run no wait is set");
        return Ok(());
    }
    let now = Seconds::now();
    let (runtime, mut ledger) = books(folders, &board, now)?;
    let moment = match (ledger.resume_at(), &board.run.wait_until) {
        (Some(moment), _) => moment,
        (None, Some(_)) => {
            board.run.status = Some(LoopStatus::Run);
            board.run.wait_until = None;
            let how = if ledger.has_just_ended { "has reset" } else { "was already reset by another run" };
            let _ = writeln!(out, "run the {} usage window {how}", runtime.name());
            return save(folders, store, &board, &runtime, &ledger);
        }
        (None, None) => {
            let moment = Seconds(now.0.floor() + RETRY);
            ledger.retry_at(moment);
            moment
        }
    };
    board.run.wait_until = Some(number(moment.0.floor()));
    let seconds = moment.since(now).0.ceil() + 60.0;
    let _ = writeln!(out, "wait {}", seconds.min(18300.0));
    save(folders, store, &board, &runtime, &ledger)
}

/// Why a runtime cannot work now, and until when. Without a time, waiting does not help: it is not installed, for example.
struct Out {
    until: Option<Seconds>,
    why: String,
}

/// Which of two runtimes works next. Each word is a name, or `<name>@<until>:<why>` for one that loop.sh knows cannot work
/// before that moment. Prints `run <name> [<why>]`, `wait <seconds> <until> <why>`, or `none <why>` when no runtime can
/// ever go on by itself. The one that works stays until it has no room, so two that both have room never alternate.
fn relay(folders: &Folders, store: &Store, mut board: Board, order: &[&str], out: &mut String) -> Result<(), Failure> {
    if stopped(&board, out) {
        return Ok(());
    }
    let now = Seconds::now();
    let config: Config = model::read_config(folders)?;
    let current = Runtime::find(folders, &config, None, &board)?.name().to_string();
    let mut change = Change::default();
    let mut found = Vec::new();
    for word in order {
        let (name, known) = word.split_once('@').map_or((*word, None), |(name, rest)| (name, rest.split_once(':')));
        let runtime = Runtime::named(folders, &config, name)?;
        let mut ledger = Ledger::read(folders, &runtime, now)?;
        // The session met a limit and nobody knew its reset: try again later, as `wake` does.
        if name == current && board.run.status == Some(LoopStatus::Wait) && board.run.wait_until.is_none() && ledger.resume_at().is_none() {
            ledger.retry_at(Seconds(now.0.floor() + RETRY));
            change = change.json(folders.ledger(&runtime), &ledger)?;
        }
        let state = match known {
            Some((until, why)) => Some(Out { until: until.parse().ok().map(Seconds), why: why.to_string() }),
            None => out_of_room(&Quota::read(folders, &board, &config, &runtime, &ledger, now)?, &ledger, quota::is_closing(&board), now),
        };
        found.push((name, state));
    }
    let has_room = |name: &str| found.iter().any(|(known, state)| *known == name && state.is_none());
    let next = if has_room(&current) { Some(current.as_str()) } else { found.iter().find(|(_, state)| state.is_none()).map(|(name, _)| *name) };
    let why = |name: &str| found.iter().filter(|(known, _)| *known == name).find_map(|(_, state)| state.as_ref()).map_or(String::new(), |state| format!(" {name}: {}", state.why));
    let (until, text) = match next {
        // Work of a live session, one the person has open for example: it would be counted on the wrong account.
        Some(next) if next != current && quota::is_any_running(&board) => {
            (Seconds(now.0.floor() + RETRY), format!("{};{next} can take over when the work that another session runs here has ended", why(&current)).trim_start().to_string())
        }
        Some(next) => {
            let was_waiting = board.run.status == Some(LoopStatus::Wait);
            let why = if next != current { why(&current) } else if was_waiting { " it has room again".to_string() } else { String::new() };
            let _ = writeln!(out, "run {next}{why}");
            board.run.status = Some(LoopStatus::Run);
            board.run.wait_until = None;
            board.run.runtime = Some(next.to_string());
            return store.save(change.json(folders.board(), &board)?);
        }
        None => {
            let text = found.iter().map(|(name, _)| why(name).trim_start().to_string()).collect::<Vec<_>>().join("; ");
            let first = found.iter().filter_map(|(_, state)| state.as_ref()?.until).reduce(|a, b| if b < a { b } else { a });
            let Some(first) = first else {
                let _ = writeln!(out, "none {text}");
                return Ok(());
            };
            (first, text)
        }
    };
    board.run.status = Some(LoopStatus::Wait);
    board.run.wait_until = Some(number(until.0.floor()));
    let seconds = until.since(now).0.max(0.0).ceil() + 60.0;
    let _ = writeln!(out, "wait {} {} {text}", seconds.min(18300.0), until.0.floor());
    store.save(change.json(folders.board(), &board)?)
}

/// None while new work may start. A loop that waits on this account said that nothing fits any more: that counts too, or the
/// two runtimes would hand a task that fits neither to each other.
fn out_of_room(quota: &Quota, ledger: &Ledger, is_closing: bool, now: Seconds) -> Option<Out> {
    if let Some(until) = ledger.resume_at().filter(|moment| *moment > now) {
        return Some(Out { until: Some(until), why: "its usage window has no room for the next step".to_string() });
    }
    if quota.free(is_closing) > 0.0 {
        return None;
    }
    let until = quota.used().until.filter(|until| *until > now).unwrap_or(Seconds(now.0.floor() + RETRY));
    Some(Out { until: Some(until), why: format!("{}% of its usage window is used", quota.used().pct) })
}

/// A new run of loop.sh. A halt it set itself (failed or unchanged sessions) belongs to its previous run.
fn begin(folders: &Folders, args: &Args, board: &mut Board, runtime: &str, autonomy: &str, out: &mut String) -> Result<(), Failure> {
    switch_runtime(folders, board, runtime)?;
    board.run.mode = Some("auto".to_string());
    board.run.autonomy = Some(autonomy.to_string());
    let note = board.run.note.clone().unwrap_or_default();
    if board.run.status == Some(LoopStatus::Halt) && note.starts_with(HALTED_BY_DRIVER) {
        let _ = writeln!(out, "loop: clearing the previous run's {note}");
        board.run.status = Some(LoopStatus::Run);
        board.run.note = Some(String::new());
    }
    if board.run.status == Some(LoopStatus::Done) && (has_more(folders, autonomy)? || (autonomy == "decide" && args.option("not-run").is_some())) {
        let _ = writeln!(out, "loop: was DONE, goes on: there is work that can start");
        board.run.status = Some(LoopStatus::Run);
        board.run.wait_until = None;
        board.run.note = Some(String::new());
    }
    Ok(())
}

/// Whether a run has something to start, by the rule `close` has. Only an unattended run takes up waiting requests by itself.
fn has_more(folders: &Folders, autonomy: &str) -> Result<bool, Failure> {
    let Some(backlog) = Backlog::read(folders)? else { return Ok(false) };
    let requests = autonomy == "decide" && !requests_to_add(folders, &backlog)?.is_empty();
    let decisions = decisions::all(folders)?;
    Ok(requests || backlog.items.iter().any(|item| is_startable(&backlog, &decisions, item)))
}

/// Saves a usage reading and prints it. With `--keep yes`, a reading without a figure keeps the last real one (a plan
/// may report none until the first reply), and a state that is being written is not waited for.
pub fn reading(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let (used, resets, ctx) = (args.number("used")?, args.number("resets")?, args.number("ctx")?);
    let now = Seconds::now();
    if let Some(reset) = resets.filter(|reset| args.option("source") == Some("user") && !is_within_window(Seconds(*reset), now)) {
        return Err(Failure::new(1, format!("the reset {reset} is not within the next 5 hours; it is the reset of the 5-hour window, in seconds since 1970 (date +%s)")));
    }
    let shown = |value: Option<f64>| value.map_or("unknown".to_string(), |value| format!("{value}%"));
    let _ = writeln!(out, "5h {}  ctx {}", shown(used), shown(ctx));
    let keep = args.option("keep").is_some();
    let patience = if keep { Duration::from_millis(500) } else { Duration::from_secs(60) };
    let store = match Store::open_within(folders, patience) {
        Err(_) if keep => return Ok(()), // the next refresh of the status line records it
        store => store?,
    };
    let config: Config = model::read_config(folders)?;
    // Only a reading for "the runtime in use" needs the board: the status line runs outside any project too.
    let runtime = match args.option("runtime") {
        Some(name) => Runtime::named(folders, &config, name)?,
        None => Runtime::find(folders, &config, None, &Board::read(folders)?)?,
    };
    let old = Reading::read(folders, &runtime);
    let mut reading = if keep && used.is_none() { old.unwrap_or_default().unwrap_or_default() } else { Reading::default() };
    reading.ctx_pct = ctx.map(number);
    let mut change = Change::default();
    if used.is_some() || !keep {
        measure(&mut reading, used, resets, args.option("source"), now);
        match Ledger::read(folders, &runtime, now) {
            Err(_) if keep => {} // the status line shows its figures anyway
            ledger => {
                let (mut ledger, running) = (ledger?, quota::running_pct(folders, &runtime, now));
                ledger.learn(&reading, &|reset| quota::carried_pct(folders, &runtime, reset, now), now);
                note_ledger(&mut reading, &ledger, running);
                change = change.json(folders.ledger(&runtime), &ledger)?;
            }
        }
    }
    store.save(change.json(folders.reading(&runtime), &reading)?)
}

/// What `start` counts as used, for the parts of lbo written in shell: the percentage, how it is known, and until when it
/// counts (in seconds since 1970, or nothing).
pub fn used(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let config: Config = model::read_config(folders)?;
    let runtime = match args.option("runtime") {
        Some(name) => Runtime::named(folders, &config, name)?,
        None => Runtime::find(folders, &config, None, &Board::read(folders)?)?,
    };
    let now = Seconds::now();
    let used = Used::read(folders, &runtime, &Ledger::read(folders, &runtime, now)?, now)?;
    let until = used.until.map_or(String::new(), |until| until.whole().0.to_string());
    let _ = writeln!(out, "{}\n{}\n{until}", used.pct, used.source);
    Ok(())
}

/// The runtime in use and its ledger file, for the parts of lbo written in shell.
pub fn runtime(folders: &Folders, out: &mut String) -> Result<(), Failure> {
    let config: Config = model::read_config(folders)?;
    let runtime = Runtime::find(folders, &config, None, &Board::read(folders)?)?;
    let _ = writeln!(out, "{}\n{}", runtime.name(), folders.ledger(&runtime).display());
    Ok(())
}
