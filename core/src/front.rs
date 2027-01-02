//! What a person or agent calls: `lbo-core cli <path of lbo.sh> [command ...]` for lbo, and `drive <path of loop.sh>`
//! for lbo-loop. The launchers add the first two words. This does what is
//! done around every command: the update note and role refresh, the laid-out view in a terminal, and the state lock.

use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::{ExitCode, Output, Stdio};

use crate::args::Args;
use crate::context::{Ctx, Project};
use crate::folders::Folders;
use crate::out::Out;
use crate::view::{self, Colours};
use crate::{Failure, SHOWS_ANYWAY, as_typed, cmd, lock, owner, process, rules, secrets, update};

#[derive(Clone, Copy)]
pub enum Program {
    Lbo,
    Loop,
}

pub fn main(program: Program, mut given: impl Iterator<Item = String>) -> ExitCode {
    let Some(script) = given.next() else { return complain(&Failure::new(2, "the launcher names itself first; run: lbo help")) };
    let ctx = Ctx::new(PathBuf::from(script));
    rules::call_it(&ctx);
    let words: Vec<String> = given.collect();
    let mut out = Out::stdout();
    let result = match program {
        Program::Lbo => lbo(&ctx, &words, &mut out).inspect(|code| {
            if let Some((command, args)) = words.split_first().filter(|_| *code == ExitCode::SUCCESS) {
                rules::after(&ctx, command, args, &mut out);
            }
        }),
        Program::Loop => cmd::drive(&ctx, &words, &mut out),
    };
    lock::release_all();
    result.unwrap_or_else(|failure| complain(&failure))
}

/// `die`: the message on standard error, unless there is none, and the exit code.
pub fn complain(failure: &Failure) -> ExitCode {
    if !failure.message.is_empty() {
        let message = format!("lbo: {}", failure.message);
        let message = if std::io::stderr().is_terminal() { as_typed(&message) } else { message };
        eprintln!("{}", rules::for_session(&message));
    }
    ExitCode::from(failure.code)
}

/// What lbo.sh does around every command, then the command.
fn lbo(ctx: &Ctx, words: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let (command, args) = words.split_first().map_or(("", words), |(first, rest)| (first.as_str(), rest));
    if matches!(command, "--version" | "-v") {
        out.say(format!("lbo {}", ctx.version()));
        return Ok(ExitCode::SUCCESS);
    }
    match command {
        "" | "help" | "-h" | "--help" | "setup" => update::note(ctx),
        // A person who starts work by hand gets the role files of this version first.
        "init" | "next" | "flow" => {
            let in_loop = std::env::var_os("LBO_LOOP_SESSION").is_some_and(|value| !value.is_empty());
            if std::io::stdout().is_terminal() && !in_loop && owner::owner_proc().is_none()
                && let Err(failure) = cmd::setup::refresh(ctx) {
                let _ = complain(&failure);
            }
        }
        _ => {}
    }
    if is_laid_out(command, out) {
        return laid_out(ctx, command, args, out);
    }
    // Inspection should not onboard an unrelated checkout, refresh caches, or settle a journal.
    if matches!(command, "status" | "report" | "dash") {
        let root = ctx.root()?;
        if !ctx.project_path(&root).join("board.json").is_file() {
            out.say(format!("not initialized: {} (lbo init)", root.display()));
            return Ok(ExitCode::SUCCESS);
        }
        if ctx.home.join(".unfinished.json").exists() {
            return Err(Failure::new(1, "unfinished state write: run lbo recover first"));
        }
    }
    // Agents write these files themselves; `diff` writes what the change has.
    let sweep = || {
        if let Ok(root) = ctx.root() {
            secrets::sweep(&ctx.project_path(&root));
        }
    };
    if matches!(command, "accept" | "start" | "finish" | "close" | "land" | "park" | "backlog") {
        sweep();
    }
    if takes_the_lock(command, args) {
        lock::state(&ctx.home)?;
    }
    let result = cmd::run(ctx, command, args, out);
    if command == "diff" {
        sweep();
    }
    result
}

/// The commands that hold the state lock from their start to their end.
fn takes_the_lock(command: &str, args: &[String]) -> bool {
    let first = args.first().map(String::as_str);
    match command {
        "land" | "park" | "rollback" | "next" | "wt" | "clean" => true,
        "deferred" => first == Some("drop"),
        "gate" => !args.is_empty(),
        "recover" => first != Some("--check"),
        _ => false,
    }
}

/// `"$0" <command>` inside a longer command (`flow`): with the lock that command takes when typed, and every lock it
/// took released again when it is done.
pub fn call(ctx: &Ctx, command: &str, args: &[&str], out: &mut Out) -> Result<ExitCode, Failure> {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let held = lock::count();
    let result = (|| {
        if takes_the_lock(command, &args) {
            lock::state(&ctx.home)?;
        }
        show(ctx, command, &args, out)
    })();
    lock::release_since(held);
    result
}

/// A command called by another one (`"$0" doctor` in `init`): a person gets it laid out, as when they type it.
pub fn show(ctx: &Ctx, command: &str, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    if is_laid_out(command, out) { laid_out(ctx, command, args, out) } else { cmd::run(ctx, command, args, out) }
}

fn is_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

/// What a person looks at is laid out for a terminal (`view`). LBO_VIEW=1 does it in a pipe too.
fn is_laid_out(command: &str, out: &Out) -> bool {
    matches!(command, "status" | "report" | "roles" | "impact" | "projects" | "doctor" | "decisions")
        && !is_set("LBO_PLAIN")
        && (out.is_terminal() || is_set("LBO_VIEW"))
}

/// Runs the command as a pipe gets it, in a process of its own, and lays out what it said.
fn laid_out(ctx: &Ctx, command: &str, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let plain = |roles: &str| -> Result<Output, Failure> {
        // The launcher starts the program by the path it chose.
        let mut program = process::command(std::env::args_os().next().unwrap_or_default());
        program.arg("cli").arg(&ctx.script).arg(command).args(args);
        program.env("LBO_PLAIN", "1").env("LBO_RENDER_ROLES", roles).stdin(Stdio::inherit()).stderr(Stdio::inherit());
        program.output().map_err(|e| Failure::new(1, format!("cannot run {command}: {e}")))
    };
    let first = plain("1")?;
    let code = ExitCode::from(u8::try_from(process::exit_code(first.status)).unwrap_or(1));
    let text = String::from_utf8_lossy(&first.stdout);
    let text = text.trim_end_matches('\n');
    if text.is_empty() {
        return Ok(code);
    }
    let (_, width) = view::dimensions();
    let backlog = ctx.root().ok().and_then(|root| std::fs::read_to_string(ctx.project_path(&root).join("backlog.json")).ok());
    let colours = Colours::for_output(out.is_terminal());
    let id = args.first().map_or("", String::as_str);
    match view::for_person(command, id, text, width, &colours, backlog.as_deref()) {
        Some(seen) => out.raw(seen),
        // The rows that only the view shows would be noise as they are.
        None if command == "roles" => out.raw(String::from_utf8_lossy(&plain("")?.stdout)),
        None => out.raw(format!("{text}\n")),
    }
    Ok(code)
}

/// `help` and `dash`: fitted to the terminal's width, as they are in a pipe or with LBO_PLAIN.
pub fn fitted(text: String, out: &Out) -> String {
    if !out.is_terminal() {
        return text;
    }
    let (_, width) = view::dimensions();
    view::terminal_text(&text, width, is_set("LBO_PLAIN"), &Colours::for_output(true))
}

/// A command on the state files, run in this process (`core` in lbo.sh). `options` are those of `lbo-core <command>`
/// without the folders, such as `("tiers", ...)`, `("owner", ...)`. What it says is added to `text`, and dropped again
/// when it fails unless the command may show it anyway. Read input from a file or "-" before any lock is taken.
pub fn internal(ctx: &Ctx, project: &Project, command: &str, options: &[(&str, &str)], words: &[String], text: &mut String) -> Result<ExitCode, Failure> {
    let mut named: BTreeMap<String, String> = options.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
    // What only a person can say yes to.
    if matches!(command, "decide" | "accept" | "backlog" | "finish" | "feature" | "map-set" | "next")
        && let Some(way_out) = owner::unattended(&project.state) {
        named.insert("unattended".to_string(), way_out);
    }
    let folders = Folders { home: ctx.home.clone(), project: project.state.clone(), lane: project.state.clone(), root: project.root.clone() };
    let before = text.len();
    let orphans = named.remove("orphans").unwrap_or_default();
    let result = crate::state_command(command, &folders, &Args::given(named, words.to_vec()), &orphans, text);
    if result.is_err() && !SHOWS_ANYWAY.contains(&command) {
        text.truncate(before);
    }
    result
}
