//! The commands that check a little and then run a state command (`core` in lbo.sh).

use std::io::IsTerminal;
use std::process::ExitCode;

use serde_json::Value;

use crate::context::{Ctx, Project};
use crate::landing::Repo;
use crate::model::{self, text};
use crate::out::Out;
use crate::{Failure, front, lock, orphans, owner, roles};

/// Runs a state command and shows what it says.
fn core(ctx: &Ctx, project: &Project, command: &str, options: &[(&str, &str)], words: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let mut said = String::new();
    let result = front::internal(ctx, project, command, options, words, &mut said);
    out.text(&said);
    result
}

/// The lines of `show_waiting`: the deferred checks that have not passed yet.
fn waiting(ctx: &Ctx, project: &Project) -> Result<String, Failure> {
    let mut said = Out::collect();
    Repo::new(ctx, project)?.show_waiting(&mut said);
    Ok(said.take())
}

/// A field of the board as text; empty when it is missing (`jq -r '... // empty'`).
fn board_field(project: &Project, pointer: &str) -> Result<String, Failure> {
    let board: Value = model::read(&project.board())?;
    Ok(board.pointer(pointer).filter(|value| !matches!(value, Value::Null | Value::Bool(false))).map(text).unwrap_or_default())
}

fn in_loop_session() -> bool {
    std::env::var_os("LBO_LOOP_SESSION").is_some_and(|value| !value.is_empty())
}

/// The checkout and its state folder, without making anything: `status` and `report` only look.
fn looked_at(ctx: &Ctx) -> Result<Project, Failure> {
    let root = ctx.root()?;
    let state = ctx.project_path(&root);
    Ok(Project { root, state })
}

pub fn status(ctx: &Ctx, out: &mut Out) -> Result<ExitCode, Failure> {
    let project = looked_at(ctx)?;
    let id = board_field(&project, "/feature/id")?;
    // The lines of `recover --check`; what stops it is said, and `status` goes on.
    let mut lines = match ctx.project().and_then(|project| orphans::lines(ctx, &project)) {
        Ok(lines) => lines,
        Err(failure) => {
            let _ = front::complain(&failure);
            String::new()
        }
    };
    if !lock::busy(&ctx.home)
        && let Some(note) = Repo::new(ctx, &project)?.landed_note(&id)
    {
        lines.push_str(&format!("{note}\n"));
    }
    lines.push_str(&waiting(ctx, &project)?);
    core(ctx, &project, "status", &[("orphans", &lines)], &[], out)
}

pub fn report(ctx: &Ctx, out: &mut Out) -> Result<ExitCode, Failure> {
    let project = looked_at(ctx)?;
    // As in the shell, what cannot be read about deferred checks does not stop the report.
    out.raw(waiting(ctx, &project).unwrap_or_default());
    core(ctx, &project, "report", &[], &[], out)
}

pub fn request(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    if args.is_empty() && std::io::stdin().is_terminal() {
        return Err(Failure::new(1, "usage: lbo.sh request \"<what you want, in your words>\""));
    }
    core(ctx, &ctx.project()?, "request", &[], args, out)
}

/// `map-seed`, `map-set`, `accept`: nothing to do first.
pub fn plain(ctx: &Ctx, command: &str, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let words = if command == "map-seed" { &[] } else { args };
    if command == "accept" {
        super::ask::accept_first(ctx, args, out)?;
    }
    core(ctx, &ctx.project()?, command, &[], words, out)
}

pub fn start(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let config = ctx.config()?;
    let project = ctx.project()?;
    owner::not_halted(&project.state, "nothing new starts")?;
    super::ask::refuse_own(ctx, args)?;
    if let [task] = args {
        crate::examples::refuse_before(&Repo::new(ctx, &project)?, task)?;
    }
    let tiers = roles::tiers(&config)?;
    let owner = owner::owner_proc().unwrap_or_default();
    core(ctx, &project, "start", &[("tiers", &tiers), ("owner", &owner)], args, out)
}

/// What `finish` is told when lbo looked and little is at stake.
pub const LOW_RISK: &str = "no";

pub fn finish(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let config = ctx.config()?;
    let project = ctx.project()?;
    super::ask::refuse_own(ctx, args)?;
    // The older full verifier entry point can settle exactly the checks it proved.
    let word = |n: usize| args.get(n).map(String::as_str);
    let full = args.join(" ") == "full verifier DONE" || (word(0), word(1), word(2)) == (Some("full"), Some("verifier"), Some("DONE"));
    if full {
        lock::state(&ctx.home)?;
    }
    let tiers = roles::tiers(&config)?;
    // In a session without the person the code says how much an answer of the Decider's puts at stake, not the Decider.
    let alone = args.iter().any(|arg| arg == "decider") && owner::unattended(&project.state).is_some();
    let step = args.iter().find(|arg| !arg.starts_with('-')).map_or("", String::as_str);
    let stake = if alone { Repo::new(ctx, &project)?.why_critical_of(step)?.unwrap_or_else(|| LOW_RISK.to_string()) } else { String::new() };
    let mut options = vec![("tiers", tiers.as_str())];
    options.extend(alone.then_some(("critical", stake.as_str())));
    let code = core(ctx, &project, "finish", &options, args, out)?;
    if full {
        Repo::new(ctx, &project)?.reconcile_checks(out);
    }
    Ok(code)
}

pub fn tasks(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let config = ctx.config()?;
    let project = ctx.project()?;
    let tiers = roles::tiers(&config)?;
    core(ctx, &project, "tasks", &[("tiers", &tiers)], args, out)
}

/// `handoff`, `feature`, `backlog`.
pub fn change(ctx: &Ctx, command: &str, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let id = board_field(&project, "/feature/id")?;
    let first = args.first().map_or("", String::as_str);
    let failed = if (command, first) == ("feature", "defer") && !id.is_empty() {
        serde_json::to_string(&Repo::new(ctx, &project)?.failed_now()).unwrap_or_default()
    } else {
        String::new()
    };
    if (command, first) == ("backlog", "record-batch") {
        return Err(Failure::new(1, "run lbo.sh batch to verify deferred checks"));
    }
    if (command, first) == ("backlog", "release-check") {
        return Err(Failure::new(1, "only the person leaves a deferred check out: lbo.sh deferred drop <n> \"<why>\""));
    }
    let options: &[(&str, &str)] = if failed.is_empty() { &[] } else { &[("failed", &failed)] };
    core(ctx, &project, command, options, args, out)
}

pub fn run_loop(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    if args.join(" ") == "runtime" {
        let mut said = String::new();
        let _ = front::internal(ctx, &project, "runtime", &[], &[], &mut said)?;
        out.say(said.lines().next().unwrap_or_default());
        return Ok(ExitCode::SUCCESS);
    }
    let first = args.first().map_or("", String::as_str);
    let mut options = match first {
        "done" | "begin" => match Repo::new(ctx, &project)?.left_checks() {
            Some((not_passed, not_run)) => vec![("not-passed", not_passed), ("not-run", not_run)],
            None => Vec::new(),
        },
        "mode" if owner::unattended(&project.state).is_none() => vec![("attended", "yes".to_string())],
        _ => Vec::new(),
    };
    if in_loop_session() {
        options.push(("session", "yes".to_string()));
    }
    let options: Vec<(&str, &str)> = options.iter().map(|(name, value)| (*name, value.as_str())).collect();
    let code = core(ctx, &project, "loop", &options, args, out)?;
    if first == "done" {
        out.raw(waiting(ctx, &project)?);
    }
    Ok(code)
}

pub fn stale(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let words: Vec<String> = args.first().filter(|minutes| !minutes.is_empty()).cloned().into_iter().collect();
    core(ctx, &ctx.project()?, "stale", &[], &words, out)
}

/// `^([a-z][.):] *)?APPROVED?([[:space:][:punct:]]|$)`, any case, on any line.
fn approves(answer: &str) -> bool {
    answer.split('\n').any(|line| {
        let line = line.to_ascii_lowercase();
        let after_approve = |text: &str| {
            let end = |rest: &str| rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_whitespace() || c.is_ascii_punctuation() || c == '\u{b}');
            text.strip_prefix("approve").is_some_and(|rest| end(rest) || rest.strip_prefix('d').is_some_and(end))
        };
        let mut letters = line.chars();
        let option = letters.next().is_some_and(|c| c.is_ascii_lowercase()) && letters.next().is_some_and(|c| ".):".contains(c));
        after_approve(&line) || (option && after_approve(line.get(2..).unwrap_or_default().trim_start_matches(' ')))
    })
}

/// A decision taken without the person, or with `--by person` their answer.
pub fn decide(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let mut words = args;
    let mut by = "orchestrator";
    if words.first().is_some_and(|word| word == "--by") {
        by = words.get(1).filter(|who| !who.is_empty()).ok_or_else(|| {
            Failure::new(1, "usage: lbo.sh decide --by <who> <id> \"<question>\" \"<decision>\" \"<why>\"")
        })?;
        words = words.get(2..).unwrap_or_default();
    }
    let mut check = String::new();
    if words.first().is_some_and(|word| word == "--check") {
        check = words.get(1).filter(|check| !check.is_empty()).ok_or_else(|| Failure::new(1, "expected a listed check"))?.clone();
        words = words.get(2..).unwrap_or_default();
    }
    lock::state(&ctx.home)?;
    let project = ctx.project()?;
    let id = board_field(&project, "/feature/id")?;
    if words.first().is_some_and(|word| *word == format!("{id}-checks")) && approves(words.get(2).map_or("", String::as_str)) {
        let failed = Repo::new(ctx, &project)?.failed_now();
        if check.is_empty() && let [only] = failed.as_slice() {
            check = only.clone();
        }
        if check.is_empty() || !failed.contains(&check) {
            return Err(Failure::new(1, "name one failing listed check: lbo.sh decide --by person --check \"<command>\" <id>-checks \"<question>\" APPROVE \"<baseline evidence>\""));
        }
    }
    core(ctx, &project, "decide", &[("by", by), ("check", &check)], words, out)
}

#[cfg(test)]
mod tests {
    use super::approves;

    #[test]
    fn a_yes_begins_with_approve() {
        for yes in ["APPROVE", "approved.", "a. APPROVE these", "b) approve", "no\nAPPROVE"] {
            assert!(approves(yes), "{yes}");
        }
        for no in ["APPROVAL", "approvex", "do not APPROVE", "a APPROVE"] {
            assert!(!approves(no), "{no}");
        }
    }
}
