//! `lbo help [command]`, `lbo ref <name>` and `lbo version`. The command texts are those of lbo.sh's header.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::context::Ctx;
use crate::look::{Look, banner, look};
use crate::out::Out;
use crate::{Failure, front, git, process};

const COMMANDS: &str = include_str!("../../text/commands.txt");

const GROUPS: [(&str, &str); 5] = [
    ("Get started", "setup check init doctor version help"),
    ("See where things stand", "status dash watch report coverage map roles decisions review deferred impact projects stale usage"),
    ("Change something yourself", "request decide backlog approved-checks batch try rollback park loop clean"),
    ("The code graph (optional)", "graph g graph-int"),
    ("Orchestration commands used by the skill", "next accept map-seed map-set tasks feature flow start ask finish handoff recover wt brief ref path exec commit diffcheck testdiff diff examples verify gate land set-aside close statusline"),
];

/// The header lines of one command and their continuation lines, with lbo.sh shown as lbo (`header_of`).
fn header_of(command: &str) -> Vec<String> {
    let mut on = false;
    let mut lines = Vec::new();
    for line in COMMANDS.lines() {
        let first = line.starts_with("#   lbo.sh ");
        if first {
            on = line.split_whitespace().nth(2) == Some(command);
        }
        let continued = line.strip_prefix("#      ").is_some_and(|rest| !rest.trim_start_matches(' ').is_empty());
        if !first && !continued {
            on = false;
        } else if on {
            let line = line.strip_prefix("#   ").unwrap_or(line);
            let line = match line.strip_prefix('#') {
                Some(rest) => rest.trim_start_matches(' '),
                None => line,
            };
            lines.push(match line.strip_prefix("lbo.sh ") {
                Some(rest) => format!("lbo {rest}"),
                None => line.to_string(),
            });
        }
    }
    lines
}

/// What the list says of a command: what follows its arguments, or else its second line.
fn summary(header: &[String]) -> &str {
    let first = header.first().and_then(|line| line.strip_prefix("lbo "));
    let after = first.and_then(|rest| rest.split_once("  ")).filter(|(words, _)| !words.is_empty() && !words.starts_with(' '));
    if let Some((_, after)) = after {
        return after.trim_start_matches(' ');
    }
    let second = header.get(1).filter(|line| line.starts_with(' '));
    second.map_or("", |line| line.trim_start_matches(' '))
}

fn help_text(ctx: &Ctx) -> String {
    let Look { bold, green, cyan, off, .. } = look();
    let mut text = banner(&ctx.version());
    text.push('\n');
    text.push_str(&format!("{bold}In the agent session{off}\n  Claude Code  {cyan}/lbo add <request>{off}\n  Codex        {cyan}$lbo add <request>{off}\n"));
    text.push_str("  Use next to build a requirement and resume to continue it.\n  Use audit to map an existing codebase or map to record product goals.\n  Use plan for an existing list or run for one role.\n");
    text.push_str(&format!("\n{bold}In your terminal{off}\n  Run {green}lbo <command>{off} to inspect or manage the project without a model call.\n"));
    for (group, commands) in GROUPS {
        text.push_str(&format!("\n{bold}{group}{off}\n"));
        for command in commands.split(' ') {
            let header = header_of(command);
            text.push_str(&format!("  {green}{command:<11}{off} {}\n", summary(&header)));
        }
    }
    text.push_str(&format!("\n{bold}Start agent sessions from your terminal{off}\n  {green}lbo-loop claude{off}    Run with Claude Code.\n  {green}lbo-loop codex{off}     Run with Codex.\n  {green}lbo-loop claude codex --unattended{off}    Switch accounts at quota limits.\n"));
    text.push_str(&format!("\n{cyan}lbo help <command>{off} shows arguments and examples.\nhttps://github.com/alponitnatsoc/lbo\n"));
    text
}

/// `[text](target)` becomes `text`, one link after another.
fn without_links(mut line: String) -> String {
    let mut from = 0;
    while let Some(open) = line.get(from..).and_then(|rest| rest.find('[')).map(|at| at + from) {
        let found = line.get(open + 1..).and_then(|rest| {
            let close = rest.find([']', '['])?;
            let target = rest.get(close..)?.strip_prefix("](")?;
            let end = target.find(')')?;
            (close > 0).then(|| (close, open + 1 + close + 2 + end + 1))
        });
        match found {
            Some((length, end)) => {
                let text = line.get(open + 1..open + 1 + length).unwrap_or_default().to_string();
                line.replace_range(open..end, &text);
                from = 0;
            }
            None => from = open + 1,
        }
    }
    line
}

/// `**bold**` in the terminal's bold.
fn with_bold(mut line: String, bold: &str, off: &str) -> String {
    let mut from = 0;
    while let Some(open) = line.get(from..).and_then(|rest| rest.find("**")).map(|at| at + from) {
        let inner = line.get(open + 2..).and_then(|rest| {
            let end = rest.find('*')?;
            (end > 0 && rest.get(end..)?.starts_with("**")).then(|| rest.get(..end).unwrap_or_default().to_string())
        });
        match inner {
            Some(inner) => {
                let end = open + 4 + inner.len();
                let new = format!("{bold}{inner}{off}");
                from = open + new.len();
                line.replace_range(open..end, &new);
            }
            None => from = open + 1,
        }
    }
    line
}

/// The command's section of the guide, so the two never differ: bold, code, links and code blocks become plain text
/// with colours.
fn guide_section(guide: &str, command: &str) -> String {
    let Look { bold, cyan, off, .. } = look();
    let heading = format!("### `{command}`");
    let (mut on, mut code, mut skip) = (false, false, false);
    let mut lines: Vec<String> = Vec::new();
    for line in guide.lines() {
        if line.starts_with("##") {
            on = line == heading;
            continue;
        }
        if !on {
            continue;
        }
        if line.starts_with("```") {
            code = !code;
            if code && line.contains("mermaid") {
                skip = true;
            } else if !code {
                skip = false;
            }
            continue;
        }
        if skip {
            continue;
        }
        if code {
            lines.push(format!("    {cyan}{line}{off}"));
            continue;
        }
        if line.starts_with("|-") || line == "| Form | What it does |" {
            continue;
        }
        let mut line = line.to_string();
        if let Some(row) = line.strip_prefix("| ") {
            let row = row.strip_suffix(" |").unwrap_or(row);
            line = match row.split_once(" | ") {
                Some((form, does)) => format!("  {form}\n      {does}"),
                None => format!("  \n      {}", row.chars().skip(1).collect::<String>()),
            };
        }
        let line = without_links(line).replace('`', "");
        lines.push(with_bold(line, bold, off));
    }
    // `cat -s`
    let mut text = String::new();
    let mut empty_before = false;
    for line in lines.iter().flat_map(|line| line.split('\n')) {
        if !(line.is_empty() && empty_before) {
            text.push_str(line);
            text.push('\n');
        }
        empty_before = line.is_empty();
    }
    text
}

pub fn help(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let Some(command) = args.first().filter(|command| !command.is_empty()) else {
        let text = front::fitted(help_text(ctx), out);
        out.raw(text);
        return Ok(ExitCode::SUCCESS);
    };
    if matches!(command.as_str(), "add" | "audit" | "resume" | "plan" | "run") {
        out.raw(format!("Claude Code   /lbo {command}\nCodex         $lbo {command}\n\nRun this in the agent session for the project.\n"));
        return Ok(ExitCode::SUCCESS);
    }
    let header = header_of(command);
    if header.is_empty() {
        return Err(Failure::new(1, format!("no command '{command}'; lbo help lists them")));
    }
    let Look { green, off, .. } = look();
    let guide = fs::read_to_string(ctx.skill_dir.join("docs/commands.md")).unwrap_or_default();
    let text = front::fitted(format!("{green}{}{off}\n{}", header.join("\n"), guide_section(&guide, command)), out);
    out.raw(text);
    Ok(ExitCode::SUCCESS)
}

/// The names `lbo ref` takes after "draft", each followed by a space.
fn references(folder: &Path) -> String {
    let mut names: Vec<String> = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.retain(|name| !name.starts_with('.'));
    names.sort();
    names.iter().map(|name| format!("{} ", name.strip_suffix(".md").unwrap_or(name))).collect()
}

/// Sessions may run lbo.sh but not always read the skill's folder, so the skill prints its own files.
pub fn reference(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let folder = ctx.skill_dir.join("references");
    let name = args.first().map_or("", String::as_str);
    let file: PathBuf = match name {
        "draft" => ctx.template("draft.json"),
        _ if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') => {
            return Err(Failure::new(1, format!("usage: lbo.sh ref <name>: draft {}", references(&folder))));
        }
        _ => {
            let file = folder.join(format!("{name}.md"));
            if !file.is_file() {
                return Err(Failure::new(1, format!("no reference '{name}': draft {}", references(&folder))));
            }
            file
        }
    };
    let text = fs::read_to_string(&file).map_err(|e| Failure::new(1, format!("cannot read {}: {e}", file.display())))?;
    out.raw(text);
    Ok(ExitCode::SUCCESS)
}

/// What another copy says its version is; before 0.10.1 only its help did.
fn version_of(copy: &Path) -> String {
    let ask = |word: &str| {
        let answer = process::command(copy).env_remove("LBO_SKILL_DIR").arg(word)
            .stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
        answer.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned()).unwrap_or_default()
    };
    let short = ask("--version").lines().next().unwrap_or_default().to_string();
    if short.starts_with("lbo ") {
        return short;
    }
    let help = ask("help");
    let old: Vec<String> = help.lines().filter_map(|line| line.rsplit_once("orchestration v").map(|(_, v)| format!("lbo {v}"))).collect();
    if old.is_empty() { "version unknown".to_string() } else { old.join("\n") }
}

/// Needs no repository, and creates nothing.
pub fn version(ctx: &Ctx, _args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    out.say(format!("lbo {}", ctx.version()));
    let at = fs::canonicalize(&ctx.skill_dir).map_err(|e| Failure::new(1, format!("cannot find {}: {e}", ctx.skill_dir.display())))?;
    let how = if at.to_string_lossy().contains("/Cellar/") {
        "Homebrew".to_string()
    } else {
        git::read(&at, &["describe", "--tags", "--always", "--dirty"]).map_or("a copy".to_string(), |tag| format!("a clone at {tag}"))
    };
    out.say(format!("  runs from: {}  ({how})", at.display()));
    match std::env::current_exe() {
        Ok(program) => out.say(format!("  Rust program: {}", program.display())),
        Err(_) => out.say("  Rust program: missing or older than its source; run: lbo setup"),
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut copies: Vec<PathBuf> = Vec::new();
    for folder in std::env::split_paths(&path) {
        let folder = if folder.as_os_str().is_empty() { PathBuf::from(".") } else { folder };
        let copy = folder.join("lbo");
        let runs = fs::metadata(&copy).is_ok_and(|about| about.is_file() && std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o111 != 0);
        if runs && !copies.contains(&copy) {
            copies.push(copy);
        }
    }
    if !copies.is_empty() {
        out.say("  on the PATH, the first one is used:");
    }
    for copy in copies {
        out.say(format!("    {}  ({})", copy.display(), version_of(&copy)));
    }
    Ok(ExitCode::SUCCESS)
}
