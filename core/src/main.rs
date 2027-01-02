//! lbo. `scripts/lbo.sh` and `scripts/loop.sh` find this program and start it: `lbo-core cli <path of lbo.sh> [words...]`
//! for lbo and `lbo-core drive <path of loop.sh> [words...]` for lbo-loop (`front.rs`, `cmd/`).
//!
//! There is also the interface of the commands on the state files, used inside the program (`front::internal`) and by tests:
//!
//!   lbo-core <command> --home <lbo home> --project <folder> --lane <folder> --root <checkout> [--option value ...] -- [words]
//!   lbo-core lock <pid>      take the lock for the process with this id (LBO_HOME names the home)
//!
//! Options: --tiers "role=t2 ..." (start, finish, tasks), --owner (start), --by (decide), --unattended (what a
//! session without a person may not do), --met/--not-run/--not-passed (close, loop), --before/--after/--branch/--mode
//! (landed), --runtime/--used/--resets/--ctx/--source/--keep (reading).
//!
//! Rules that are easy to miss:
//! - Never print: a command writes to `Out`, and ends with a `Failure` (`die` of the shell: exit code 1).
//! - The launcher `exec`s this program, so it keeps the launcher's process id and parent.
//! - Start every subprocess with `process::command`, which passes the state lock on; `sys` is the only `unsafe` code.
//! - `interface` tells a launcher that this build is a front end; change its word when a launcher needs more.
//! - The loop driver is found in the process table as `lbo-core drive ...` (`owner.rs`): keep that command line.

mod args;
mod before;
mod calibration;
mod check_lines;
mod check_sandbox;
mod checks;
mod cmd;
mod config;
mod context;
mod content;
mod danger;
mod decisions;
mod desk;
mod driver;
mod examples;
mod exec;
mod fit;
mod folders;
mod front;
mod git;
mod install;
mod intake;
mod json;
mod landing;
mod ledger;
mod locate;
mod lock;
mod looks;
mod look;
mod model;
mod onboarding;
mod one_worktree;
mod orphans;
mod out;
mod outside;
mod owner;
mod paths;
mod process;
mod proof;
mod quota;
mod report;
mod requirement;
mod roles;
mod rules;
mod runtime;
mod secrets;
mod stale;
mod status;
mod store;
mod survey;
mod sys;
mod time;
mod trust;
mod view;
mod update;
mod unset;
mod work;

use std::fmt::Display;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use args::Args;
use folders::Folders;

/// Why a command stopped: the message for the person and the exit code.
pub struct Failure {
    pub message: String,
    pub code: u8,
}

impl Failure {
    pub fn new(code: u8, message: impl Display) -> Self {
        Failure { message: message.to_string(), code }
    }

    /// Ends a command with this code and no message: what failed has already said why.
    pub fn silent(code: u8) -> Self {
        Failure::new(code, "")
    }
}

/// Commands add their text to `out`; `main` decides what of it is shown after a failure.
fn run(mut given: impl Iterator<Item = String>, out: &mut String) -> Result<ExitCode, Failure> {
    let command = given.next().unwrap_or_default();
    // The front end: the launchers name themselves, so the program knows which one a person or agent called.
    if command == "interface" {
        out.push_str("lbo-cli-v1\n");
        return Ok(ExitCode::SUCCESS);
    }
    if command == "lock" {
        return lock(given.next());
    }
    if command == "settle" {
        let home = std::env::var_os("LBO_HOME").ok_or_else(|| Failure::new(2, "usage: lbo-core settle, with LBO_HOME set"))?;
        store::settle(&PathBuf::from(home))?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut args = Args::parse(given)?;
    if command == "overlap" {
        return overlap(&args, out);
    }
    let folders = &args.folders()?;
    // The same rule as for lbo.sh: a loop session that calls this program itself is no person either.
    if let Some(way_out) = owner::unattended(&folders.project) {
        args.set("unattended", way_out);
    }
    let orphans = if command == "status" { args::read_stdin().map_err(|e| Failure::new(1, format!("cannot read the orphaned work: {}", e.message)))? } else { String::new() };
    state_command(&command, folders, &args, &orphans, out)
}

/// The commands on state files, for the shell (above) and for the front end (`front::internal`). `orphans` is what
/// `status` shows after the board: the lines of `recover --check`.
pub fn state_command(command: &str, folders: &Folders, args: &Args, orphans: &str, out: &mut String) -> Result<ExitCode, Failure> {
    match command {
        "status" => return status::run(folders, orphans, out),
        "report" => return report::run(folders, out),
        "stale" => return stale::run(folders, args.words.first().map(String::as_str), out),
        "runtime" => driver::runtime(folders, out)?,
        "used" => driver::used(folders, args, out)?,
        "start" => work::start(folders, args, out)?,
        "finish" => work::finish(folders, args, out)?,
        "handoff" => work::handoff(folders, args, out)?,
        "tasks" => work::tasks(folders, args, out)?,
        "next" => requirement::next(folders, args, out)?,
        "feature" => requirement::feature(folders, args, out)?,
        "gate" => requirement::gate(folders, args, out)?,
        "close" => requirement::close(folders, args, out)?,
        "park" => requirement::park(folders, args, out)?,
        "landed" => requirement::landed(folders, args)?,
        "rolled-back" => requirement::rolled_back(folders, args, out)?,
        "request" => intake::request(folders, args, out)?,
        "accept" => intake::accept(folders, args, out)?,
        "backlog" => intake::backlog(folders, args, out)?,
        "map-seed" => intake::map_seed(folders, out)?,
        "map-set" => intake::map_set(folders, args, out)?,
        "map-preview" => intake::map_preview(folders, out)?,
        "map-refresh" => intake::map_refresh(folders, out)?,
        "onboard" => onboarding::record(folders, args)?,
        "decide" => decisions::decide(folders, args, out)?,
        "loop" => driver::run(folders, args, out)?,
        "reading" => driver::reading(folders, args, out)?,
        _ => return Err(Failure::new(2, "lbo-core is called by lbo.sh; run: lbo help")),
    }
    Ok(ExitCode::SUCCESS)
}

/// `lbo-core overlap -- '{"files":[...],"sets":[[...],...]}'`: for each set, the `[entry, file]` pairs that may share a file.
fn overlap(args: &Args, out: &mut String) -> Result<ExitCode, Failure> {
    #[derive(serde::Deserialize)]
    struct Question {
        files: Vec<String>,
        sets: Vec<Vec<String>>,
    }
    let [given] = args.words.as_slice() else { return Err(Failure::new(2, "usage: lbo-core overlap -- <JSON>")) };
    let question: Question = args::json_input(given)?;
    out.push_str(&serde_json::to_string(&paths::pairs(&question.files, &question.sets)).unwrap_or_default());
    out.push('\n');
    Ok(ExitCode::SUCCESS)
}

fn lock(pid: Option<String>) -> Result<ExitCode, Failure> {
    let pid = pid.and_then(|pid| pid.parse().ok());
    let home = std::env::var_os("LBO_HOME").map(PathBuf::from);
    let (Some(pid), Some(home)) = (pid, home) else { return Err(Failure::new(2, "usage: lbo-core lock <pid>, with LBO_HOME set")) };
    store::take_lock(&home, pid, store::patience())?;
    Ok(ExitCode::SUCCESS)
}

/// In a terminal a person reads it, and types `lbo`; agents call the script by its path, which stays as it is.
pub fn as_typed(text: &str) -> String {
    let mut typed = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("lbo.sh") {
        typed.push_str(before);
        let in_path = typed.ends_with(|c: char| c.is_alphanumeric() || "/_.-".contains(c));
        let whole = after.is_empty() || after.starts_with([' ', '\n', ')', '`']);
        typed.push_str(if whole && !in_path { "lbo" } else { "lbo.sh" });
        rest = after;
    }
    typed + rest
}

/// A command that failed changed nothing, so it must not say what it was about to change. These only read, or list
/// before they refuse what the person has to agree to first.
pub const SHOWS_ANYWAY: [&str; 4] = ["status", "report", "stale", "accept"];

fn main() -> ExitCode {
    let mut given = std::env::args_os().skip(1).map(|word| word.to_string_lossy().into_owned());
    match given.next().as_deref() {
        Some("cli") => return front::main(front::Program::Lbo, given),
        Some("drive") => return front::main(front::Program::Loop, given),
        _ => {}
    }
    let mut out = String::new();
    let result = run(std::env::args().skip(1), &mut out);
    if result.is_err() && !std::env::args().nth(1).is_some_and(|command| SHOWS_ANYWAY.contains(&command.as_str())) {
        out.clear();
    }
    // The reader may have closed the pipe already (`lbo status | head -1`); that is not an error.
    let mut stdout = std::io::stdout();
    let out = if stdout.is_terminal() { as_typed(&out) } else { out };
    let _ = stdout.write_all(out.as_bytes());
    match result {
        Ok(code) => code,
        Err(failure) => {
            front::complain(&failure)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::as_typed;

    #[test]
    fn a_person_reads_the_command_they_type() {
        assert_eq!(as_typed("run: lbo.sh next; lbo.sh gate (lbo.sh deferred)\n"), "run: lbo next; lbo gate (lbo deferred)\n");
        assert_eq!(as_typed("lbo.sh"), "lbo");
        assert_eq!(as_typed("/opt/skill/scripts/lbo.sh exec x y"), "/opt/skill/scripts/lbo.sh exec x y");
        assert_eq!(as_typed("edit lbo.sh.bak, naïve"), "edit lbo.sh.bak, naïve");
    }
}
