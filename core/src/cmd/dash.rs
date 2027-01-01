//! `lbo dash [seconds] [--once]`: a live view of the project: requirement, tasks, running checks, quota, questions
//! waiting. q quits.

use std::collections::BTreeMap;
use std::fs;
use std::io::IsTerminal;
use std::path::Path;
use std::process::{ExitCode, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::context::{Ctx, Project};
use crate::landing::Repo;
use crate::look::{Look, look};
use crate::out::Out;
use crate::time::Seconds;
use crate::view::{self, Colours};
use crate::{Failure, front, process, sys};

const SIGNALS: [i32; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

/// `waiting_checks | grep -c .`: the deferred checks that have not passed yet.
fn waiting_count(ctx: &Ctx, project: &Project) -> usize {
    Repo::new(ctx, project).map_or(0, |repo| repo.waiting_checks().len())
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let root = ctx.root()?;
    let project = Project { state: ctx.project_path(&root), root };
    let (mut once, mut every) = (false, 2u64);
    for arg in args {
        match arg.as_str() {
            "--once" => once = true,
            text if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => every = text.parse().unwrap_or(u64::MAX),
            _ => return Err(Failure::new(1, "usage: lbo dash [seconds] [--once]")),
        }
    }
    if every == 0 {
        return Err(Failure::new(1, "dash needs a refresh interval greater than zero"));
    }
    // Only refresh where there is a separate screen buffer and a keyboard. Never erase the main screen.
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let term = std::env::var("TERM").unwrap_or_default();
    let can_refresh = !once && std::io::stdin().is_terminal() && out.is_terminal() && !set("LBO_PLAIN") && !matches!(term.as_str(), "" | "dumb") && view::dimensions().0 > 3;
    let screen = can_refresh.then(Screen::new).flatten();
    let Some(screen) = screen else {
        let text = draw(ctx, &project, true)?;
        let text = front::fitted(format!("{}\n", text.trim_end_matches('\n')), out);
        out.raw(text);
        return Ok(ExitCode::SUCCESS);
    };
    let _catch = sys::catch(&SIGNALS);
    out.raw(&screen.enter);
    let ended = live(ctx, &project, &screen, Duration::from_secs(every), out);
    out.raw(&screen.leave);
    ended
}

fn live(ctx: &Ctx, project: &Project, screen: &Screen, every: Duration, out: &mut Out) -> Result<ExitCode, Failure> {
    let interrupted = || sys::caught().map(|signal| ExitCode::from(u8::try_from(128 + signal).unwrap_or(1)));
    loop {
        let (rows, width) = view::dimensions();
        let text = draw(ctx, project, false)?;
        let text = text.trim_end_matches('\n');
        if let Some(code) = interrupted() {
            return Ok(code);
        }
        out.raw(format!("{}{}", screen.home, screen.erase));
        let colours = Colours::for_output(true);
        match view::for_person("text", "", text, width, &colours, None).filter(|_| rows > 3) {
            Some(seen) => out.raw(cut(&seen, rows - 1)),
            None => out.raw(format!("{text}\n")),
        }
        let key = sys::read_key(every);
        if let Some(code) = interrupted() {
            return Ok(code);
        }
        if matches!(key, Some(b'q' | b'Q')) || out.broken() {
            return Ok(ExitCode::SUCCESS);
        }
    }
}

/// The first `max` lines; when there are more, the last of these says where to read them.
fn cut(text: &str, max: usize) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.len() > max {
        lines.truncate(max.saturating_sub(1));
        lines.push("More in lbo dash --once");
    }
    lines.iter().map(|line| format!("{line}\n")).collect()
}

/// The terminal's codes for a screen of its own.
struct Screen {
    enter: String,
    leave: String,
    home: String,
    erase: String,
}

impl Screen {
    fn new() -> Option<Screen> {
        let code = |words: &[&str]| {
            let mut tput = process::command("tput");
            tput.args(words).stderr(Stdio::null());
            let answer = tput.output().ok().filter(|answer| answer.status.success())?;
            let text = String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string();
            (!text.is_empty()).then_some(text)
        };
        Some(Screen { enter: code(&["smcup"])?, leave: code(&["rmcup"])?, home: code(&["cup", "0", "0"])?, erase: code(&["ed"])? })
    }
}

/// What another command says, without its errors.
fn asked(ctx: &Ctx, command: &str, args: &[&str]) -> String {
    let mut collected = Out::collect();
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    match crate::cmd::run(ctx, command, &args, &mut collected) {
        Ok(_) => collected.take().trim_end_matches('\n').to_string(),
        Err(_) => String::new(),
    }
}

/// A state command's answer, empty when it fails.
fn core(ctx: &Ctx, project: &Project, command: &str) -> String {
    let mut text = String::new();
    let _ = front::internal(ctx, project, command, &[], &[], &mut text);
    text.trim_end_matches('\n').to_string()
}

fn json(file: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

/// A value as jq puts it in a text.
fn shown(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
        None => "null".to_string(),
    }
}

/// jq's `a // b`.
fn given(value: Option<&Value>) -> Option<&Value> {
    value.filter(|value| !matches!(value, Value::Null | Value::Bool(false)))
}

fn text_of(value: Option<&Value>) -> String {
    given(value).map_or(String::new(), |value| shown(Some(value)))
}

fn pad(text: &str, n: usize) -> String {
    let spaces = n.saturating_sub(text.chars().count()).max(1);
    format!("{text}{}", " ".repeat(spaces))
}

fn clock(value: Option<&Value>) -> Option<String> {
    let at = sys::calendar(value?.as_f64()?.floor() as i64, None)?;
    Some(format!("{:02}:{:02}", at.hour, at.minute))
}

fn colour(status: &str, shown_as: &str, look: &Look) -> String {
    let code = match status {
        "DONE" | "RUN" => look.green,
        "IN_PROGRESS" | "WAIT" => look.yellow,
        "BLOCKED" | "FAILED" | "HALT" => look.red,
        _ => return shown_as.to_string(),
    };
    format!("{code}{shown_as}{}", look.off)
}

fn now_of_day() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
    sys::calendar(seconds, None).map_or(String::new(), |at| format!("{:02}:{:02}:{:02}", at.hour, at.minute, at.second))
}

fn draw(ctx: &Ctx, project: &Project, once: bool) -> Result<String, Failure> {
    let state = &project.state;
    let look = look();
    let Look { bold, dim, orange, red, yellow, off, .. } = look;
    let mut lines: Vec<String> = Vec::new();

    let runtime = core(ctx, project, "runtime");
    let account = runtime.lines().last().unwrap_or_default().to_string();
    let name = project.root.file_name().unwrap_or(project.root.as_os_str()).to_string_lossy().into_owned();
    let quits = if once { "" } else { "  ·  q quits" };
    lines.push(format!("{orange}{bold}lbo dash{off}  {bold}{name}{off}  {dim}{}{quits}{off}", now_of_day()));

    let file = project.board();
    let board = json(&file).ok_or_else(|| Failure::new(5, format!("cannot read {}", file.display())))?;
    board_lines(&board, Seconds::now().0, &look, &mut lines);

    for line in asked(ctx, "recover", &["--check"]).lines().filter(|line| line.starts_with("ORPHAN")) {
        lines.push(format!("{red}{line}{off}"));
    }
    let checks = asked(ctx, "watch", &[]);
    if !checks.is_empty() && checks != "no check running" {
        lines.push(format!("{bold}checks{off}"));
        for line in checks.lines() {
            let line = line.split_once("  log: ").map_or(line, |(before, _)| before);
            lines.push(format!("  {line}"));
        }
    }
    if let Some(ledger) = (!account.is_empty()).then(|| json(Path::new(&account))).flatten() {
        let used = core(ctx, project, "used");
        let mut used = used.split('\n').filter(|_| !used.is_empty());
        let percent = used.next().unwrap_or("?");
        let source = used.next().unwrap_or_default();
        let resumes = given(ledger.get("resume_at")).and_then(|at| clock(Some(at)));
        let resumes = resumes.map_or(String::new(), |at| format!("  {dim}resumes {at}{off}"));
        lines.push(format!("quota     {percent}% of the 5-hour window  {dim}{source}{off}{resumes}"));
    }
    if let Some(items) = json(&state.join("backlog.json")).as_ref().and_then(|backlog| backlog.get("items")).and_then(Value::as_array) {
        let count = |status: &str| items.iter().filter(|item| item.get("status").and_then(Value::as_str) == Some(status)).count();
        lines.push(format!("backlog   {} pending · {} done · {} partial · {} parked", count("PENDING"), count("DONE"), count("PARTIAL"), count("PARKED")));
    }
    let waiting = waiting_count(ctx, project);
    if waiting != 0 {
        lines.push(format!("{yellow}deferred: {waiting}{off}  checks have not passed yet  (lbo deferred)"));
    }
    decision_lines(&state.join("decisions.jsonl"), &look, &mut lines)?;
    Ok(lines.join("\n"))
}

fn board_lines(board: &Value, now: f64, look: &Look, lines: &mut Vec<String>) {
    let Look { dim, yellow, off, .. } = look;
    let field = |part: &str, name: &str| board.get(part).and_then(|part| part.get(name));
    let minutes = |started: Option<&Value>| ((now - started.and_then(Value::as_f64).unwrap_or(0.0)) / 60.0).floor();

    let status = shown(field("loop", "status"));
    let unattended = if field("loop", "autonomy").and_then(Value::as_str) == Some("decide") { " · unattended" } else { "" };
    lines.push(format!(
        "loop      {}  {}{unattended}  {dim}{}{off}",
        colour(&status, &status, look),
        shown(field("loop", "mode")),
        text_of(field("loop", "note"))
    ));
    let tasks = board.get("tasks").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let id = text_of(field("feature", "id"));
    let closed = field("feature", "gate").and_then(Value::as_str) == Some("CLOSED") && tasks.is_empty();
    lines.push(if id.is_empty() || closed {
        "now       no active requirement".to_string()
    } else {
        format!("now       {id}  gate {}  {}", shown(field("feature", "gate")), text_of(field("feature", "path")))
    });
    for task in tasks {
        let status = shown(task.get("status"));
        let since = given(task.get("started_at")).filter(|_| status == "IN_PROGRESS");
        let since = since.map_or(String::new(), |started| format!("{}m  ", minutes(Some(started))));
        lines.push(format!("  {}{}  {since}{}", pad(&text_of(task.get("id")), 8), colour(&status, &status, look), text_of(task.get("title"))));
    }
    for step in board.get("steps").and_then(Value::as_array).into_iter().flatten() {
        let label = format!("{}/{}", shown(step.get("id")), shown(step.get("role")));
        lines.push(format!("  {}{yellow}IN_PROGRESS{off} {}m", pad(&label, 20), minutes(step.get("started_at"))));
    }
}

/// The questions that wait for the person, and the last three decisions.
fn decision_lines(file: &Path, look: &Look, lines: &mut Vec<String>) -> Result<(), Failure> {
    let Look { dim, yellow, off, .. } = look;
    let text = fs::read(file).unwrap_or_default();
    if text.is_empty() {
        return Ok(());
    }
    let broken = || Failure::new(5, format!("cannot read {}", file.display()));
    let all = serde_json::Deserializer::from_slice(&text).into_iter::<Value>().collect::<Result<Vec<_>, _>>().map_err(|_| broken())?;
    let last: BTreeMap<String, &Value> = all.iter().map(|decision| (shown(decision.get("id")), decision)).collect();
    let mut open = Vec::new();
    for (id, decision) in &last {
        let said = decision.get("decision").and_then(Value::as_str).ok_or_else(broken)?;
        if said.starts_with("ASK") || said.starts_with("PARK") {
            open.push(id.as_str());
        }
    }
    if !open.is_empty() {
        lines.push(format!("{yellow}waiting for you: {}{off}  {}  (lbo decisions open)", open.len(), open.join(" ")));
    }
    lines.push("recent decisions".to_string());
    for decision in all.iter().skip(all.len().saturating_sub(3)) {
        let at = clock(decision.get("at")).ok_or_else(broken)?;
        lines.push(format!("  {dim}{at}{off} {}: {}", shown(decision.get("id")), shown(decision.get("decision"))));
    }
    Ok(())
}
