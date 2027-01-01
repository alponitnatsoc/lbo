//! `lbo deferred [drop <n> "<why>"]`: checks that landings left for the full run of the batch. They are listed here, in
//! status and in report until one run of each has passed on content that has those landings and is in the project's own
//! branch.

use std::process::ExitCode;

use serde_json::Value;

use crate::context::Ctx;
use crate::landing::{Repo, field};
use crate::out::Out;
use crate::proof::Waiting;
use crate::{Failure, front, owner};

const USAGE: &str = "usage: lbo.sh deferred [drop <n> \"<why>\"]";
const DROP_USAGE: &str = "usage: lbo.sh deferred drop <n> \"<why>\"";

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let repo = Repo::new(ctx, &project)?;
    let waiting = repo.waiting_checks();
    let given = |at: usize| args.get(at).map(String::as_str).filter(|word| !word.is_empty());
    match given(0) {
        None => {}
        Some("drop") => {
            let Some(n) = given(1) else { return die(DROP_USAGE) };
            let Some(why) = given(2) else { return die(DROP_USAGE) };
            if let Some(way_out) = owner::unattended(&project.state) {
                return die(format!("only the person can drop a check, and this session is unattended: it stays listed. {way_out}"));
            }
            let number = Some(n).filter(|n| !n.starts_with('0') && n.bytes().all(|byte| byte.is_ascii_digit()));
            let at = number.and_then(|n| n.parse::<usize>().ok()).and_then(|n| n.checked_sub(1));
            let Some(check) = at.and_then(|at| waiting.get(at)).map(|w| w.check.check.clone()) else {
                return die(format!("no deferred check {n}; see: lbo.sh deferred"));
            };
            let question = format!("Leave out the deferred check {}?", Value::from(check.as_str()));
            let words = ["full-drop", &question, "APPROVE", why].map(String::from);
            let mut text = String::new();
            let _ = front::internal(ctx, &project, "decide", &[("by", "person")], &words, &mut text)?;
            out.text(&text);
            repo.no_longer_deferred(|record| field(record, "check") == check, &format!("dropped by the person: {why}"))?;
            let mut text = String::new();
            let code = front::internal(ctx, &project, "backlog", &[], &["release-check".to_string(), check], &mut text)?;
            out.text(&text);
            return Ok(code);
        }
        Some(_) => return die(USAGE),
    }
    if waiting.is_empty() {
        out.say("nothing is deferred: every check that a landing left for later has passed");
        return Ok(ExitCode::SUCCESS);
    }
    list(&waiting, out);
    Ok(ExitCode::SUCCESS)
}

fn list(waiting: &[Waiting], out: &mut Out) {
    out.say("deferred to the full run, not passed yet:");
    for (at, w) in waiting.iter().enumerate() {
        let state = match w.state {
            "failed" => format!("FAILED on what is there now, log: {}", w.log),
            "away" => "passed on what is there now".to_string(),
            _ => "has not run on what is there now".to_string(),
        };
        let away = if w.away.is_empty() { String::new() } else { format!("\n     its landing is not on this branch: {}", w.away.join(" ")) };
        out.raw(format!("  {}  {}\n     landed with {}; {state}{away}\n", at + 1, w.check.check, w.reqs.join(" ")));
    }
    if waiting.iter().any(|w| !w.away.is_empty()) {
        out.say("A landing that is not on this branch: check out the branch that has it, and run the check there. When it was taken back by hand, the person records that: lbo.sh rollback <id> --done");
    }
    if waiting.iter().any(|w| w.state == "not run") {
        out.say("Run them once for all of these, when enough has piled up, when something could really be broken, or when nothing else is left to start:
  lbo.sh batch
or with an agent that reads the results:
  lbo.sh brief full verifier; lbo.sh start full verifier; dispatch lbo-verifier; lbo.sh finish full verifier <status>");
    }
    if waiting.iter().any(|w| w.state == "failed") {
        out.say("One that FAILED is a fault to fix: lbo.sh request \"<the failing tests, and the log>\", then add <id> (a bug that came up in testing), with this check among its checks");
    }
}
