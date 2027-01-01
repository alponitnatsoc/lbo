//! What a person or agent calls: `lbo-core cli <path of lbo.sh> [command ...]` for lbo, and `drive <path of loop.sh>`
//! for lbo-loop. The launchers add the first two words; core/PORTING.md has the conventions.
#![allow(dead_code)] // until the port is complete

use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::args::Args;
use crate::context::{Ctx, Project};
use crate::folders::Folders;
use crate::out::Out;
use crate::{Failure, SHOWS_ANYWAY, as_typed, cmd, lock, owner, update};

#[derive(Clone, Copy)]
pub enum Program {
    Lbo,
    Loop,
}

pub fn main(program: Program, mut given: impl Iterator<Item = String>) -> ExitCode {
    let Some(script) = given.next() else { return complain(&Failure::new(2, "the launcher names itself first; run: lbo help")) };
    let ctx = Ctx::new(PathBuf::from(script));
    let words: Vec<String> = given.collect();
    let mut out = Out::stdout();
    let result = match program {
        Program::Lbo => lbo(&ctx, &words, &mut out),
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
        eprintln!("{message}");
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
    let first = args.first().map(String::as_str);
    let locks = match command {
        "land" | "park" | "rollback" | "next" | "wt" | "clean" => true,
        "deferred" => first == Some("drop"),
        "gate" => !args.is_empty(),
        "recover" => first != Some("--check"),
        _ => false,
    };
    if locks {
        lock::state(&ctx.home)?;
    }
    cmd::run(ctx, command, args, out)
}

/// A command on the state files, run in this process (`core` in lbo.sh). `options` are those of `lbo-core <command>`
/// without the folders, such as `("tiers", ...)`, `("owner", ...)`. What it says is added to `text`, and dropped again
/// when it fails unless the command may show it anyway. Read input from a file or "-" before any lock is taken.
pub fn internal(ctx: &Ctx, project: &Project, command: &str, options: &[(&str, &str)], words: &[String], text: &mut String) -> Result<ExitCode, Failure> {
    let mut named: BTreeMap<String, String> = options.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
    // What only a person can say yes to.
    if matches!(command, "decide" | "accept" | "backlog" | "finish" | "feature" | "map-set")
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
