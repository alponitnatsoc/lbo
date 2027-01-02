//! The user-facing commands: one module each (or per group), one arm here.

pub mod ask;
pub mod graph;
mod dash;
mod help;
mod doctor;
mod drive;
mod init;
mod path;
mod roles;
pub mod setup;
mod exec;
mod watch;
mod usage;
mod land;
pub mod park;
mod rollback;
mod next;
pub mod worktrees;
mod projects;
mod deferred;
pub mod changes;
mod recover;
pub mod review;
mod show;
mod state;
pub mod testdiff;
mod controller;
mod brief;
mod gate;

use std::process::ExitCode;

/// lbo-loop (scripts/loop.sh).
pub use drive::guard::{CREDENTIALS, expand, is_env_file};
pub use drive::run as drive;
pub use state::LOW_RISK;

use crate::Failure;
use crate::context::Ctx;
use crate::out::Out;
use crate::rules::for_session;

/// `args` are the words after the command.
pub fn run(ctx: &Ctx, command: &str, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    match command {
        "" | "help" | "-h" | "--help" => help::help(ctx, args, out),
        "ref" => help::reference(ctx, args, out),
        "version" => help::version(ctx, args, out),
        "setup" => setup::setup(ctx, args, out),
        "check" => setup::check(ctx, args, out),
        "_refresh-agents" => setup::refresh(ctx),
        "roles" => roles::run(ctx, args, out),
        "path" => path::run(ctx, args, out),
        "graph" => graph::run(ctx, args, out),
        "g" => graph::lookup(ctx, args, out),
        "graph-int" => graph::integration(ctx, args, out),
        "dash" => dash::run(ctx, args, out),
        "usage" => usage::usage(ctx, args, out),
        "statusline" => usage::statusline(ctx, args, out),
        "init" => init::run(ctx, args, out),
        "doctor" => doctor::run(ctx, args, out),
        "exec" => exec::run(ctx, args, out),
        "watch" => watch::run(ctx, args, out),
        "land" => land::run(ctx, args, out),
        "park" => crate::desk::passing_on(ctx, &ctx.project()?, || park::run(ctx, args, out)),
        "rollback" => crate::desk::passing_on(ctx, &ctx.project()?, || rollback::run(ctx, args, out)),
        "next" => next::run(ctx, args, out),
        "wt" => worktrees::wt(ctx, args, out),
        "set-aside" => worktrees::set_aside(ctx, args, out),
        "clean" => worktrees::clean(ctx, args, out),
        "try" => worktrees::try_version(ctx, args, out),
        "projects" => projects::run(ctx, args, out),
        "deferred" => deferred::run(ctx, args, out),
        "status" => state::status(ctx, out),
        "report" => state::report(ctx, out),
        "request" => crate::desk::passing_on(ctx, &ctx.project()?, || state::request(ctx, args, out)),
        "map-seed" | "map-set" | "accept" => crate::desk::passing_on(ctx, &ctx.project()?, || state::plain(ctx, command, args, out)),
        "ask" => ask::run(ctx, args, out),
        "approved-checks" => crate::outside::run(ctx, args, out),
        "start" => state::start(ctx, args, out),
        "finish" => state::finish(ctx, args, out),
        "tasks" => state::tasks(ctx, args, out),
        "handoff" | "feature" => state::change(ctx, command, args, out),
        "backlog" => crate::desk::passing_on(ctx, &ctx.project()?, || state::change(ctx, command, args, out)),
        "loop" => state::run_loop(ctx, args, out),
        "stale" => state::stale(ctx, args, out),
        "decide" => crate::desk::passing_on(ctx, &ctx.project()?, || state::decide(ctx, args, out)),
        "recover" => recover::run(ctx, args, out),
        "decisions" => show::decisions(ctx, args, out),
        "review" => crate::desk::passing_on(ctx, &ctx.project()?, || review::run(ctx, args, out)),
        "impact" => show::impact(ctx, args, out),
        "map" => show::map(ctx, args, out),
        "coverage" => show::coverage(ctx, out),
        "diff" => changes::diff(ctx, out),
        "diffcheck" => changes::diffcheck(ctx, args, out),
        "commit" => changes::commit(ctx, args, out),
        "testdiff" => testdiff::run(ctx, args, out),
        "flow" | "verify" | "batch" | "examples" => controller::run(ctx, command, args, out),
        "gate" => gate::run(ctx, args, out),
        "close" => gate::close(ctx, args, out),
        "brief" => brief::run(ctx, args, out),
        "add" | "audit" | "resume" | "plan" | "run" => Err(Failure::new(1, format!(
            "'{command}' is for the agent, which does the work: type /lbo {command} in Claude Code, or $lbo {command} in Codex, inside this repository. In the terminal: lbo help"
        ))),
        _ => {
            eprintln!("lbo: unknown command '{command}'");
            eprintln!("{}", for_session("run lbo help for the list, or lbo help <command> for one"));
            Ok(ExitCode::from(2))
        }
    }
}
