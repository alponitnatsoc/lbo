//! The loop's own state: running, waiting for the usage window, halted, done; and the usage readings.

use std::fmt::Write;
use std::time::Duration;

use crate::Failure;
use crate::args::Args;
use crate::calibration;
use crate::folders::Folders;
use crate::ledger::{Config, Ledger, Reading, Runtime};
use crate::model::{self, Backlog, Board, LoopStatus, amount, number};
use crate::status::waiting_requests;
use crate::store::{Change, Store};
use crate::time::Seconds;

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
    match words.as_slice() {
        ["run", note @ ..] => set(&mut board, LoopStatus::Run, note)?,
        ["halt", note @ ..] => set(&mut board, LoopStatus::Halt, note)?,
        ["done", note @ ..] => set(&mut board, LoopStatus::Done, note)?,
        ["note", note] => board.run.note = Some(note.to_string()),
        ["mode", mode @ ("auto" | "interactive")] => {
            board.run.mode = Some(mode.to_string());
            // Left by an unattended run that ended. With a person present, nothing is decided for them.
            if *mode == "interactive" && board.run.autonomy.as_deref() == Some("decide") {
                board.run.autonomy = Some("halt".to_string());
            }
        }
        ["runtime", wanted] => {
            let config: Config = model::read(&folders.config())?;
            board.run.runtime = Some(Runtime::find(folders, &config, Some(wanted), &board)?.name().to_string());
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
        // The next two are for loop.sh.
        ["begin", runtime, autonomy @ ("halt" | "decide")] => begin(folders, &mut board, runtime, autonomy, out)?,
        ["wake"] => return wake(folders, &store, board, out),
        _ => return Err(usage()),
    }
    store.save(Change::default().json(folders.board(), &board)?)?;
    if words.first() != Some(&"begin") {
        let _ = writeln!(out, "loop: {}", words.join(" "));
    }
    Ok(())
}

fn books(folders: &Folders, board: &Board) -> Result<(Runtime, Ledger), Failure> {
    let config: Config = model::read(&folders.config())?;
    let runtime = Runtime::find(folders, &config, None, board)?;
    let ledger = Ledger::read(folders, &runtime)?;
    Ok((runtime, ledger))
}

fn save(folders: &Folders, store: &Store, board: &Board, runtime: &Runtime, ledger: &Ledger) -> Result<(), Failure> {
    store.save(Change::default().json(folders.board(), board)?.json(folders.ledger(runtime), ledger)?)
}

/// The window is used up: wait for its reset. Without a time given, the best one known is used.
fn wait(folders: &Folders, store: &Store, mut board: Board, given: Option<Seconds>, limited: bool, out: &mut String) -> Result<(), Failure> {
    let (runtime, mut ledger) = books(folders, &board)?;
    let now = Seconds::now();
    let is_ahead = |moment: &Seconds| *moment > now;
    let measured = || -> Result<Option<Seconds>, Failure> {
        Ok(Reading::read(folders, &runtime)?.and_then(|reading| amount(&reading.resets_at)).map(Seconds).filter(is_ahead))
    };
    if let Some(moment) = given.filter(|moment| !is_ahead(moment) || moment.since(now).0 > 8.0 * 86400.0) {
        let why = format!("{} is not a time within the next 8 days; it is in seconds since 1970 (date +%s)", moment.0);
        return Err(Failure::new(1, why));
    }
    let moment = match given.or(ledger.resume_at().filter(is_ahead)) {
        Some(moment) => Some(moment),
        None => measured()?.or(ledger.window_end().filter(is_ahead)),
    };
    let used = ledger.used();
    if limited {
        ledger.set_used(used.max(100.0)); // a real limit means the window is full; the same limit is not counted twice
    }
    if limited && used > 0.0 && used < 100.0 {
        calibration::rescale(&mut board, used);
        let _ = writeln!(out, "the ledger still showed {used}% used: estimates are raised to match");
    }
    board.run.status = Some(LoopStatus::Wait);
    board.run.wait_until = moment.map(|moment| number(moment.0.floor()));
    if let Some(moment) = moment {
        ledger.wait_for(moment);
    }
    save(folders, store, &board, &runtime, &ledger)?;
    let _ = match moment {
        Some(moment) => writeln!(out, "loop: WAIT, the window resets in {}", moment.since(now).as_clock()),
        None => writeln!(out, "loop: WAIT, reset time unknown (lbo-loop tries again in 15 minutes)"),
    };
    Ok(())
}

/// Whether a waiting loop may go on: prints `run <why>` or `wait <seconds>`. Several loops can wait on one account; the
/// first to wake starts the new window, and the others go on without touching what the first has recorded since.
fn wake(folders: &Folders, store: &Store, mut board: Board, out: &mut String) -> Result<(), Failure> {
    let (runtime, mut ledger) = books(folders, &board)?;
    let now = Seconds::now();
    let moment = match (ledger.resume_at(), &board.run.wait_until) {
        (Some(moment), _) => moment,
        (None, Some(_)) => {
            board.run.status = Some(LoopStatus::Run);
            board.run.wait_until = None;
            store.save(Change::default().json(folders.board(), &board)?)?;
            let _ = writeln!(out, "run the {} usage window was already reset by another run", runtime.name());
            return Ok(());
        }
        (None, None) => Seconds(now.0.floor() + 900.0), // nobody knows the reset time: look again in 15 minutes
    };
    if moment <= now {
        ledger.clear();
        board.run.status = Some(LoopStatus::Run);
        board.run.wait_until = None;
        let _ = writeln!(out, "run the {} usage window has reset", runtime.name());
    } else {
        ledger.wait_for(moment);
        board.run.wait_until = Some(number(moment.0.floor()));
        let seconds = moment.since(now).0.ceil() + 60.0;
        let _ = writeln!(out, "wait {}", seconds.min(18300.0));
    }
    save(folders, store, &board, &runtime, &ledger)
}

/// A new run of loop.sh. A halt it set itself (failed or unchanged sessions) belongs to its previous run.
fn begin(folders: &Folders, board: &mut Board, runtime: &str, autonomy: &str, out: &mut String) -> Result<(), Failure> {
    let config: Config = model::read(&folders.config())?;
    board.run.runtime = Some(Runtime::find(folders, &config, Some(runtime), board)?.name().to_string());
    board.run.mode = Some("auto".to_string());
    board.run.autonomy = Some(autonomy.to_string());
    let note = board.run.note.clone().unwrap_or_default();
    if board.run.status == Some(LoopStatus::Halt) && note.starts_with(HALTED_BY_DRIVER) {
        let _ = writeln!(out, "loop: clearing the previous run's {note}");
        board.run.status = Some(LoopStatus::Run);
        board.run.note = Some(String::new());
    }
    if board.run.status == Some(LoopStatus::Done) && has_more(folders, autonomy)? {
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
    let requests = autonomy == "decide" && !waiting_requests(folders, &backlog).is_empty();
    Ok(requests || backlog.items.iter().any(|item| backlog.can_start(item)))
}

/// Saves a usage reading and prints it. With `--keep yes`, a reading without a figure keeps the last real one (a plan
/// may report none until the first reply), and a state that is being written is not waited for.
pub fn reading(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let (used, resets, ctx) = (args.number("used")?, args.number("resets")?, args.number("ctx")?);
    let shown = |value: Option<f64>| value.map_or("unknown".to_string(), |value| format!("{value}%"));
    let _ = writeln!(out, "5h {}  ctx {}", shown(used), shown(ctx));
    let keep = args.option("keep").is_some();
    let patience = if keep { Duration::from_millis(500) } else { Duration::from_secs(60) };
    let store = match Store::open_within(folders, patience) {
        Err(_) if keep => return Ok(()), // the next refresh of the status line records it
        store => store?,
    };
    let config: Config = model::read(&folders.config())?;
    // Only a reading for "the runtime in use" needs the board: the status line runs outside any project too.
    let runtime = match args.option("runtime") {
        Some(name) => Runtime::named(folders, &config, name)?,
        None => Runtime::find(folders, &config, None, &Board::read(folders)?)?,
    };
    let old = Reading::read(folders, &runtime);
    let mut reading = if keep && used.is_none() { old.unwrap_or_default().unwrap_or_default() } else { Reading::default() };
    reading.ctx_pct = ctx.map(number);
    if used.is_some() || !keep {
        reading.used_pct = used.map(number);
        reading.resets_at = resets.map(number);
        reading.at = Some(number(Seconds::now().0.floor()));
        reading.source = args.option("source").map(String::from);
    }
    store.save(Change::default().json(folders.reading(&runtime), &reading)?)
}

/// The runtime in use and its ledger file, for the parts of lbo written in shell.
pub fn runtime(folders: &Folders, out: &mut String) -> Result<(), Failure> {
    let config: Config = model::read(&folders.config())?;
    let runtime = Runtime::find(folders, &config, None, &Board::read(folders)?)?;
    let _ = writeln!(out, "{}\n{}", runtime.name(), folders.ledger(&runtime).display());
    Ok(())
}
