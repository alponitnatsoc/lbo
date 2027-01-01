//! `lbo gate [next | skip <step>]` and `lbo close`: the closing steps of the active requirement. Which ones are on comes
//! from `roles`; the order is fixed. The state changes are `requirement::gate` and `requirement::close`.

use std::process::ExitCode;

use serde_json::Value;

use crate::args::read_stdin;
use crate::context::{Ctx, Project};
use crate::landing::{LandingState, Repo, array, branch_in, field, plain, strings};
use crate::out::Out;
use crate::roles::{given, raw};
use crate::{Failure, cmd, front, git, lock, model, owner, trust};

const STEPS: [&str; 6] = ["TESTS", "VERIFY", "REVIEW", "DOCS", "LAND", "CLOSED"];

fn die<T>(message: impl std::fmt::Display) -> Result<T, Failure> {
    Err(Failure::new(1, message))
}

/// A state command, and what it says.
fn record(ctx: &Ctx, project: &Project, command: &str, options: &[(&str, &str)], words: &[String], out: &mut Out) -> Result<(), Failure> {
    let mut text = String::new();
    let _ = front::internal(ctx, project, command, options, words, &mut text)?;
    out.text(&text);
    Ok(())
}

/// What the gate knows of the requirement as it is.
struct Gate<'a> {
    repo: Repo<'a>,
    fid: String,
    board: Value,
    reviewers: Vec<&'static str>,
}

impl Gate<'_> {
    fn land_mode(&self) -> String {
        given(self.board.get("feature").and_then(|feature| feature.get("land"))).map_or("manual".to_string(), raw)
    }

    /// What to do in a closing step, so the order and the commands do not have to be remembered.
    fn recipe(&self, step: &str, out: &mut Out) -> Result<(), Failure> {
        let fid = self.fid.as_str();
        let with_id = |text: &str| text.replace("{fid}", fid);
        match step {
            "TESTS" => out.text(with_id(include_str!("../text/gate/tests.txt"))),
            "VERIFY" => {
                out.say("  do: lbo.sh verify");
                if self.repo.needed_checks().len() >= 2 {
                    out.text(include_str!("../text/gate/verify-slow.txt"));
                }
                out.say("      a failing check: Diagnostician first, then a fix task (\"fix\": n) whose check is the command that failed (references/closing.md)");
            }
            "REVIEW" => {
                let steps = if crate::desk::served().is_some() { include_str!("../text/gate/review-ask.txt") } else { include_str!("../text/gate/review.txt") };
                out.text(with_id(&steps.replace("{reviewers}", &self.reviewers.join(" "))));
            }
            "DOCS" => out.say("  do: one Docs task in the _int worktree, limited to the project's doc paths (references/closing.md)"),
            "LAND" => {
                out.text(with_id(&include_str!("../text/gate/land.txt").replace("{land}", &self.land_mode())));
                if self.repo.must_prove() {
                    let tip = self.repo.landing_tip()?;
                    if let Some(missing) = self.repo.unproven(Some(&tip))? {
                        let missing = missing.trim_end_matches('\n');
                        if !missing.is_empty() {
                            out.raw(format!("  missing before it can land:\n{missing}\n"));
                        }
                    }
                }
            }
            "CLOSED" => {
                if array(&self.board, "tasks").is_empty() {
                    out.say("  closed: nothing left to do here; lbo.sh status shows what is next");
                    return Ok(());
                }
                out.text(include_str!("../text/gate/closed.txt"));
                let lines = self.unproved_lines();
                if !lines.is_empty() {
                    out.say(format!("{}{lines}", with_id(include_str!("../text/gate/accept.txt"))));
                }
            }
            _ => out.say("  do: finish the tasks on the board; when all are DONE run lbo.sh gate next"),
        }
        Ok(())
    }

    /// The acceptance lines that only the person can confirm.
    fn unproved_lines(&self) -> String {
        let backlog = self.repo.backlog().unwrap_or(Value::Null);
        let mut lines = Vec::new();
        for item in array(&backlog, "items").iter().filter(|item| field(item, "id") == self.fid) {
            for (at, line) in array(item, "accept").iter().enumerate() {
                let of_person = line.as_object().is_none_or(|line| given(line.get("proof")).is_none_or(|proof| proof.as_str() == Some("person")));
                if of_person {
                    let text = if line.is_object() { plain(line.get("text").unwrap_or(&Value::Null)) } else { plain(line) };
                    lines.push(format!("        {}-line-{}: {text}", self.fid, at + 1));
                }
            }
        }
        lines.join("\n").trim_end_matches('\n').to_string()
    }
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let repo = Repo::new(ctx, &project)?;
    let fid = repo.fid.clone();
    if fid.is_empty() {
        return die("no active feature");
    }
    let board: Value = model::read(&project.board())?;
    let feature = board.get("feature");
    let current = given(feature.and_then(|f| f.get("gate"))).map_or("WORK".to_string(), raw);
    let mut table = Out::collect();
    let _ = cmd::run(ctx, "roles", std::slice::from_ref(&fid), &mut table)?;
    let table = table.take();
    let on = |role: &str| {
        table.lines().any(|line| {
            line.strip_prefix(role).is_some_and(|rest| rest.starts_with(' ') && rest.trim_start_matches(' ').starts_with("yes "))
        })
    };
    let skipped: Vec<String> = feature.map_or_else(Vec::new, |f| strings(f, "skipped"));
    let skip = |step: &str| skipped.iter().any(|s| s == step);
    let reviewers = trust::reviewers(&repo)?;
    let mut steps = Vec::new();
    if on("validator") && !skip("TESTS") {
        steps.push("TESTS");
    }
    steps.push("VERIFY");
    if !reviewers.is_empty() && !skip("REVIEW") {
        steps.push("REVIEW");
    }
    if on("docs") && !skip("DOCS") {
        steps.push("DOCS");
    }
    steps.extend(["LAND", "CLOSED"]);
    let mut after = !STEPS.contains(&current.as_str());
    let mut next = "";
    for step in STEPS {
        if after && steps.contains(&step) {
            next = step;
            break;
        }
        after |= step == current;
    }
    let gate = Gate { repo, fid, board, reviewers };
    let fid = gate.fid.as_str();

    match args.first().map_or("", String::as_str) {
        "" => {
            let shown = if next.is_empty() { "none" } else { next };
            let reviewers = if gate.reviewers.is_empty() { String::new() } else { format!("   reviewers: {}", gate.reviewers.join(" ")) };
            let skipped = if skipped.is_empty() { String::new() } else { format!("   skipped by the person: {}", skipped.join(" ")) };
            out.say(format!("gate: {current}   next: {shown}   steps on: {}{reviewers}{skipped}", steps.join(" ")));
            gate.recipe(&current, out)?;
            if !next.is_empty() {
                out.say(format!("  when {current} is done: lbo.sh gate next   (moves to {next})"));
            }
        }
        "next" => {
            if next.is_empty() {
                return die("the requirement is already CLOSED");
            }
            let mut at = String::new();
            gate.repo.trace_built()?;
            if current == "REVIEW" {
                let tip = gate.repo.rev(&format!("refs/heads/{}^{{commit}}", gate.repo.integration())).unwrap_or_else(|| "HEAD".to_string());
                if let Some(missing) = gate.repo.reviews_missing(&tip)? {
                    return die(format!("{fid} cannot leave REVIEW yet. Missing:\n{missing}"));
                }
            }
            if current == "LAND" {
                let repo = &gate.repo;
                repo.finish_landing_first(fid, out)?;
                at = repo.landing_tip()?;
                if repo.must_prove() {
                    repo.prove(&format!("{fid} cannot leave LAND"), Some(&at))?;
                    let integration = repo.integration();
                    if gate.land_mode() != "manual" && repo.rev(&format!("refs/heads/{integration}^{{commit}}")).is_some() {
                        let landing = repo.landing(fid);
                        if landing.state == LandingState::CannotTell {
                            // something was committed since that landing was interrupted: has it all of this one?
                            if !repo.landed_by_halves(&integration, "HEAD") {
                                return die(format!("{fid} has not landed: not all of {integration} is in {}. Merge it by hand, then: lbo.sh land", branch_in(&repo.root)));
                            }
                        } else if at != git::run(&repo.root, &["rev-parse", "HEAD"])? && !repo.brought_in(&integration, "HEAD") {
                            let mode = plain(gate.board.get("feature").and_then(|f| f.get("land")).unwrap_or(&Value::Null));
                            return die(format!(
                                "{fid} has not landed: {integration} is not in {}. Land it first: lbo.sh land {mode}   (squash needs a message)",
                                branch_in(&repo.root)
                            ));
                        }
                    }
                    if let Some(waits) = repo.not_merged().filter(|_| gate.land_mode() == "manual") {
                        return die(waits);
                    }
                    repo.record_deferred(&at)?;
                    if repo.rev(&format!("refs/heads/{integration}")).is_some() {
                        repo.proof_note(&at, out);
                    }
                }
            }
            record(ctx, &project, "gate", &[("proved", &at)], &["to".to_string(), next.to_string()], out)?;
            gate.recipe(next, out)?;
        }
        "skip" => {
            if let Some(way_out) = owner::unattended(&project.state) {
                return die(format!("only the person can skip a step, and this session is unattended; do the step, or: lbo.sh park \"<reason>\". {way_out}"));
            }
            let step = args.get(1).map_or("", String::as_str);
            if !["TESTS", "REVIEW", "DOCS"].contains(&step) {
                return die("usage: lbo.sh gate skip <TESTS|REVIEW|DOCS>   (only when the person said to skip it)");
            }
            record(ctx, &project, "gate", &[], &["skip".to_string(), step.to_string()], out)?;
        }
        _ => return die("usage: lbo.sh gate [next | skip <TESTS|REVIEW|DOCS>]"),
    }
    Ok(ExitCode::SUCCESS)
}

/// `lbo close [result file | JSON | -]`
pub fn close(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    // before the lock: this input may take long, or never end
    let words = if args.first().is_some_and(|word| word == "-") {
        vec![read_stdin()?.trim_end_matches('\n').to_string()]
    } else {
        args.to_vec()
    };
    lock::state(&ctx.home)?;
    let project = ctx.project()?;
    let repo = Repo::new(ctx, &project)?;
    let fid = repo.fid.clone();
    repo.finish_landing_first(&fid, out)?;
    if let Some(waits) = repo.not_merged().filter(|_| repo.must_prove()) {
        return die(waits);
    }
    let backlog = repo.backlog().unwrap_or(Value::Null);
    let item = array(&backlog, "items").iter().find(|item| field(item, "id") == fid);
    let mut at = given(item.and_then(|item| item.get("checkpoint")).and_then(|c| c.get("after"))).map_or(String::new(), raw);
    if at.is_empty() {
        // landed by hand: `gate next` noted what it proved
        at = given(repo.board().get("feature").and_then(|f| f.get("proved"))).map_or(String::new(), raw);
    }
    if at.is_empty() {
        at = repo.rev(&format!("refs/heads/lbo/{fid}/integration^{{commit}}")).unwrap_or_else(|| "HEAD".to_string());
    }
    let at = match repo.rev(&format!("{at}^{{commit}}")) {
        Some(commit) => commit,
        None => git::run(&repo.root, &["rev-parse", "HEAD"])?,
    };
    let waiting = repo.left_checks();
    let met = repo.met_lines(&at);
    let deferred = serde_json::to_string(&repo.deferred_at(&fid, &at)).unwrap_or_default();
    let tree = repo.tree_of(&at);
    let failing: Vec<String> = repo
        .needed_checks()
        .into_iter()
        .filter_map(|check| {
            let passed = repo.passed(&check, &tree, None);
            (!passed.ok && repo.baseline_approved(&check, &at, &passed)).then(|| check.check.clone())
        })
        .collect();
    let failing = serde_json::to_string(&failing).unwrap_or_default();
    let mut options = vec![("met", met.as_str()), ("deferred", deferred.as_str()), ("landing", at.as_str()), ("already-failing", failing.as_str())];
    if let Some((not_passed, not_run)) = &waiting {
        options.extend([("not-passed", not_passed.as_str()), ("not-run", not_run.as_str())]);
    }
    record(ctx, &project, "close", &options, &words, out)?;
    repo.show_waiting(out);
    Ok(ExitCode::SUCCESS)
}
