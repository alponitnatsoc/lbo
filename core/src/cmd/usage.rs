//! `lbo usage` and `lbo statusline`: the usage readings that a person or Claude Code reports, or that Codex logs.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::context::{Ctx, Project};
use crate::out::Out;
use crate::{Failure, args, front, sys};

const USAGE: &str = "usage: lbo.sh usage codex  |  lbo.sh usage <percent> [reset, in seconds since 1970] [runtime]";

/// Claude Code's figures come on standard input. `rate_limits` is absent on some plans (Team, API key) and before the
/// first reply: the last real reading is kept then.
pub fn statusline(ctx: &Ctx, _args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let [used, resets, context] = figures(&args::read_stdin().unwrap_or_default());
    if !ctx.home.join("accounts").is_dir() {
        let shown = |figure: &str| if figure.is_empty() { "unknown".to_string() } else { figure.to_string() };
        out.say(format!("5h {}  ctx {}", shown(&used), shown(&context)));
        return Ok(ExitCode::SUCCESS);
    }
    let project = Project { root: ctx.home.clone(), state: ctx.home.clone() };
    let options = [("runtime", "claude"), ("used", used.as_str()), ("resets", resets.as_str()), ("ctx", context.as_str()), ("keep", "yes")];
    let mut text = String::new();
    // A status line shows no errors.
    let _ = front::internal(ctx, &project, "reading", &options, &[], &mut text);
    out.raw(text);
    Ok(ExitCode::SUCCESS)
}

/// The three figures as text, empty for one that is absent; all empty when the input is not what Claude Code sends.
fn figures(input: &str) -> [String; 3] {
    let first = serde_json::Deserializer::from_str(input).into_iter::<Value>().next().and_then(Result::ok);
    let find = |path: &[&str]| -> Option<String> {
        let mut value = first.as_ref()?;
        for name in path {
            value = match value {
                Value::Null => return Some(String::new()),
                Value::Object(fields) => fields.get(*name).unwrap_or(&Value::Null),
                _ => return None,
            };
        }
        Some(match value {
            Value::Null => String::new(),
            value => plain(value),
        })
    };
    let read = || {
        Some([
            find(&["rate_limits", "five_hour", "used_percentage"])?,
            find(&["rate_limits", "five_hour", "resets_at"])?,
            find(&["context_window", "used_percentage"])?,
        ])
    };
    read().unwrap_or_default()
}

/// A value as `jq -r` writes it.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub fn usage(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let word = |at: usize| args.get(at).map_or("", String::as_str);
    if word(0) == "codex" {
        return codex(ctx, &project, out);
    }
    let percent = word(0);
    if percent.is_empty() {
        return Err(Failure::new(1, USAGE));
    }
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let (reset, at) = if is_number(word(1)) { (word(1), 2) } else { ("", 1) };
    let mut runtime = word(at).to_string();
    // `[ $# -le 2 ]` after the reset was shifted away.
    if args.len() > at + 1 {
        return Err(Failure::new(1, USAGE));
    }
    if runtime.is_empty() {
        let mut text = String::new();
        let _ = front::internal(ctx, &project, "runtime", &[], &[], &mut text)?;
        runtime = text.lines().next().unwrap_or_default().to_string();
    }
    if !is_number(percent) {
        return Err(Failure::new(1, USAGE));
    }
    let options = [("runtime", runtime.as_str()), ("used", percent), ("resets", reset), ("source", "user")];
    let _ = front::internal(ctx, &project, "reading", &options, &[], &mut String::new())?;
    let mut text = String::new();
    let until = match front::internal(ctx, &project, "used", &[("runtime", runtime.as_str())], &[], &mut text) {
        Ok(_) => text.split('\n').nth(2).and_then(clock),
        Err(failure) => {
            let _ = front::complain(&failure);
            None
        }
    };
    let until = until.map_or(String::new(), |until| format!(", counts until {until}"));
    out.say(format!("recorded for {runtime}: {percent}% used{until}"));
    if reset.is_empty() {
        out.say(format!("if the window resets earlier, give that time too: lbo.sh usage {percent} <reset, in seconds since 1970>"));
    }
    Ok(ExitCode::SUCCESS)
}

/// `HH:MM` here, of a time in seconds since 1970.
fn clock(seconds: &str) -> Option<String> {
    let seconds: f64 = seconds.trim().parse().ok()?;
    let at = sys::calendar(seconds.floor() as i64, None)?;
    Some(format!("{:02}:{:02}", at.hour, at.minute))
}

/// Codex writes its measured rate limits and token counts to each session log. Usage is account-wide, so the newest log
/// gives it; context comes from the newest session started in this repository (the orchestrator's own).
fn codex(ctx: &Ctx, project: &Project, out: &mut Out) -> Result<ExitCode, Failure> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let home = set("CODEX_HOME").unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".codex"));
    let sessions = home.join("sessions");
    let root = project.root.to_string_lossy();
    let (mut used, mut context) = (None::<(String, String)>, String::new());
    for (file, modified) in logs(&sessions).into_iter().take(40) {
        // `find -mmin -10`: BSD rounds the age up to whole minutes.
        let recent = if cfg!(target_os = "macos") { 541 } else { 600 };
        if SystemTime::now().duration_since(modified).is_ok_and(|age| age >= Duration::from_secs(recent)) {
            continue;
        }
        let Ok(bytes) = fs::read(&file) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let Some(row) = text.lines().rfind(|line| line.contains("\"token_count\"")) else { continue };
        let Ok(row) = serde_json::from_str::<Value>(row) else { continue };
        if used.is_none() {
            used = row.pointer("/payload/rate_limits/primary").and_then(|primary| {
                let pct = primary.get("used_percent").filter(|value| !value.is_null())?;
                Some((plain(pct), plain(primary.get("resets_at").unwrap_or(&Value::Null))))
            });
        }
        let first = text.lines().next().and_then(|line| serde_json::from_str::<Value>(line).ok());
        if context.is_empty() && first.as_ref().and_then(|first| first.pointer("/payload/cwd")).and_then(Value::as_str) == Some(&root) {
            context = context_of(&row).unwrap_or_default();
        }
        if used.is_some() && !context.is_empty() {
            break;
        }
    }
    let Some((pct, resets)) = used else {
        return Err(Failure::new(1, format!("no Codex usage in a session log from the last 10 minutes under {}; give the figure from /status: lbo.sh usage <percent> codex", sessions.display())));
    };
    let options = [("runtime", "codex"), ("used", pct.as_str()), ("resets", resets.as_str()), ("ctx", context.as_str()), ("source", "codex-session")];
    let mut text = String::new();
    let result = front::internal(ctx, project, "reading", &options, &[], &mut text);
    out.text(text);
    result
}

/// The part of the context window that the last turn filled, in whole percent.
fn context_of(row: &Value) -> Option<String> {
    let window = row.pointer("/payload/info/model_context_window")?.as_f64().filter(|window| *window != 0.0)?;
    let tokens = row.pointer("/payload/info/last_token_usage/input_tokens")?.as_f64()?;
    Some(format!("{}", (tokens * 100.0 / window).floor()))
}

/// `ls -t $sessions/*/*/*/rollout-*.jsonl`: the newest first.
fn logs(sessions: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut folders = vec![sessions.to_path_buf()];
    for _ in 0..3 {
        folders = folders.iter().flat_map(|folder| entries(folder)).collect();
    }
    let files = folders.iter().flat_map(|folder| entries(folder)).filter(|file| {
        let name = file.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        name.starts_with("rollout-") && name.ends_with(".jsonl")
    });
    let mut dated: Vec<_> = files.filter_map(|file| fs::symlink_metadata(&file).and_then(|about| about.modified()).ok().map(|at| (file, at))).collect();
    dated.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    dated
}

/// What a `*` matches: everything but hidden names.
fn entries(folder: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    all.filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b".")).map(|entry| entry.path()).collect()
}
