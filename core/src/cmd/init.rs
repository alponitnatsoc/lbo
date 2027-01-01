//! `lbo init`: the state of this repository, and the person's two choices about adopting it.

use std::io::{BufRead, IsTerminal};
use std::path::Path;
use std::process::ExitCode;

use serde_json::Value;

use crate::context::Ctx;
use crate::out::Out;
use crate::survey::{self, Inventory};
use crate::{Failure, front, git, owner};

const USAGE: &str = "usage: lbo init [--audit | --incremental] [--keep-agent-files | --review-agent-files]";

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    if git::read(Path::new("."), &["rev-parse", "--is-inside-work-tree"]).as_deref() != Some("true") {
        return Err(Failure::new(1, "open a Git working tree first. For a new project: git init, then lbo init"));
    }
    project(ctx, args, out)?;
    // `"$0" doctor || true`: what it finds is shown, and does not fail `init`.
    if let Err(failure) = front::show(ctx, "doctor", &[], out) {
        let _ = front::complain(&failure);
    }
    Ok(ExitCode::SUCCESS)
}

/// A line the person types; empty at the end of the input.
fn ask(question: &str, out: &mut Out) -> String {
    out.raw(question);
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    match line.strip_suffix('\n') {
        Some(answer) if read.is_ok() => answer.trim_matches([' ', '\t']).to_string(),
        _ => String::new(),
    }
}

/// `jq -er`: a value that must be there.
fn required(value: Option<&Value>) -> Result<String, Failure> {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => Err(Failure::silent(1)),
        value => Ok(survey::raw(value)),
    }
}

/// `init_project`.
fn project(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<(), Failure> {
    let (mut chosen_survey, mut chosen_instructions) = (None, None);
    for choice in args {
        let (slot, value, twice) = match choice.as_str() {
            "--audit" => (&mut chosen_survey, "audit", "choose either --audit or --incremental"),
            "--incremental" => (&mut chosen_survey, "incremental", "choose either --audit or --incremental"),
            "--keep-agent-files" => (&mut chosen_instructions, "keep", "choose either --keep-agent-files or --review-agent-files"),
            "--review-agent-files" => (&mut chosen_instructions, "review", "choose either --keep-agent-files or --review-agent-files"),
            _ => return Err(Failure::new(1, USAGE)),
        };
        if slot.replace(value.to_string()).is_some() {
            return Err(Failure::new(1, twice));
        }
    }
    let root = ctx.root()?;
    let state = ctx.project_path(&root);
    let unattended = owner::unattended(&state).is_some();
    if unattended && (chosen_survey.is_some() || chosen_instructions.is_some()) {
        return Err(Failure::new(1, "choose project onboarding and instruction policy in a person's terminal"));
    }
    let info: Inventory = survey::inspect(&root)?;
    let (mut previous_survey, mut previous_instructions) = ("pending".to_string(), "pending".to_string());
    let file = state.join("onboarding.json");
    if file.is_file() {
        let recorded = survey::read_json(&file)?;
        previous_survey = required(recorded.get("survey"))?;
        let pending = Value::from("pending");
        previous_instructions = required(Some(survey::recorded_instructions(&recorded, &info.instruction_paths).unwrap_or(&pending)))?;
    }
    let may_ask = |out: &Out| std::io::stdin().is_terminal() && out.is_terminal() && owner::unattended(&state).is_none();
    let survey_choice = match chosen_survey {
        Some(choice) => choice,
        None if state.join("map.json").is_file() => "existing-state".to_string(),
        None if matches!(previous_survey.as_str(), "audit" | "incremental") => previous_survey,
        None if !info.code => "new".to_string(),
        None => {
            let mut answer = String::new();
            if may_ask(out) {
                answer = ask("Existing code found. Map it in an agent session [a], discover as you add work [i], or decide later [Enter]? ", out);
            }
            match answer.as_str() {
                "a" | "A" => "audit",
                "i" | "I" => "incremental",
                _ => "pending",
            }
            .to_string()
        }
    };
    let instructions = match chosen_instructions {
        Some(choice) => choice,
        None if info.instruction_paths.is_empty() => "keep".to_string(),
        None if previous_instructions == "pending" && may_ask(out) => {
            out.raw(survey::listed(&info.instruction_paths));
            let answer = ask("Keep these project instructions [Enter], or review possible replacements with the agent [r]? ", out);
            if matches!(answer.as_str(), "r" | "R") { "review" } else { "keep" }.to_string()
        }
        None => previous_instructions,
    };
    let project = ctx.project()?;
    let choice = serde_json::json!({"survey": survey_choice, "instructions": instructions, "instruction_paths": info.instruction_paths});
    let file = project.state.join("onboarding.json");
    let recorded = file.is_file().then(|| survey::read_json(&file).ok()).flatten();
    if recorded.as_ref() != Some(&choice) {
        let mut text = String::new();
        let result = front::internal(ctx, &project, "onboard", &[], &[choice.to_string()], &mut text);
        out.text(&text);
        let _ = result?;
    }
    Ok(())
}
