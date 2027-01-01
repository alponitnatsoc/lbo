//! The rules of each step reach a loop session without it asking: with its first prompt (`for_new_session`), and with
//! the command that begins a step (`after`). Each comes once in a session. In a session, commands are also printed with
//! the full path of lbo.sh, since permission rules match a command as it is typed.

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::sync::OnceLock;

use serde_json::Value;

use crate::config::lock_file;
use crate::context::{Ctx, glob};
use crate::landing::{array, field};
use crate::out::Out;

/// Is this a session that lbo-loop started?
pub fn in_session() -> bool {
    std::env::var_os("LBO_LOOP_SESSION").is_some_and(|value| !value.is_empty())
}

// ---- the command as a session has to type it -----------------------------------------------------

/// How this session calls lbo; not set outside one.
static CALLED: OnceLock<String> = OnceLock::new();

pub fn call_it(ctx: &Ctx) {
    if in_session() {
        let _ = CALLED.set(ctx.lbo());
    }
}

/// What a session reads: every lbo command with its full path.
pub fn for_session(text: &str) -> String {
    CALLED.get().map_or_else(|| text.to_string(), |path| as_called(text, path))
}

/// A command of `core/text/commands.txt`.
fn is_command(word: &str) -> bool {
    let list = include_str!("../text/commands.txt").lines();
    list.filter_map(|line| line.strip_prefix("#   lbo.sh ")).any(|line| line.split([' ', '\t']).next() == Some(word))
}

/// `lbo.sh` without a folder, and `lbo` before the name of a command, become `path`. The check that an `exec` command
/// names in quotes stays as it is: its exact text is what the proof goes by.
fn as_called(text: &str, path: &str) -> String {
    let mut called = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(" exec ") {
        let line = after.split('\n').next().unwrap_or_default();
        let is_call = ["lbo.sh", "lbo.sh'", "lbo"].iter().any(|name| before.ends_with(name));
        let check = line.find(['\'', '"']).filter(|_| is_call).and_then(|at| Some((at, after.get(at..)?)));
        let (at, check) = check.map_or((0, 0), |(at, quoted)| (at, quoted_word(quoted)));
        match before.strip_suffix("lbo").filter(|front| !front.ends_with(|c: char| c.is_alphanumeric() || "/_.-$".contains(c))) {
            Some(front) => {
                rewrite(front, path, &mut called);
                called.push_str(path);
            }
            None => rewrite(before, path, &mut called),
        }
        called.push_str(" exec ");
        let (options, more) = after.split_at_checked(at).unwrap_or(("", after));
        let (check, more) = more.split_at_checked(check).unwrap_or(("", more));
        called.push_str(options);
        called.push_str(check);
        rest = more;
    }
    rewrite(rest, path, &mut called);
    called
}

/// The length of the shell word in quotes that the text begins with: `'it'\\''s'` is one.
fn quoted_word(text: &str) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes.first().copied().unwrap_or(b'\'');
    let mut at = 1;
    while let Some(byte) = bytes.get(at) {
        if *byte == b'\\' && quote == b'"' {
            at += 1;
        } else if *byte == quote {
            if quote == b'\'' && bytes.get(at..at + 4) == Some(b"'\\''") {
                at += 3;
            } else {
                return at + 1;
            }
        }
        at += 1;
    }
    text.len()
}

fn rewrite(text: &str, path: &str, called: &mut String) {
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("lbo") {
        called.push_str(before);
        let own_word = !called.ends_with(|c: char| c.is_alphanumeric() || "/_.-$".contains(c));
        let (end, whole) = match after.strip_prefix(".sh") {
            Some(end) => (end, end.is_empty() || end.starts_with([' ', '\n', ')', '`'])),
            None => (after, after.strip_prefix(' ').is_some_and(|next| is_command(next.split(|c: char| !c.is_ascii_lowercase() && c != '-').next().unwrap_or_default()))),
        };
        if own_word && whole {
            called.push_str(path);
            rest = end;
        } else {
            called.push_str("lbo");
            rest = after;
        }
    }
    called.push_str(rest);
}

// ---- which rules ---------------------------------------------------------------------------------

/// Is there no requirement in work, so that the next one comes first?
fn is_idle(board: &Value) -> bool {
    let feature = board.get("feature").unwrap_or(&Value::Null);
    field(feature, "id").is_empty() || (field(feature, "gate") == "CLOSED" && array(board, "tasks").is_empty())
}

/// The rules of the stage that the work is in, if it has any.
fn stage(board: &Value) -> Option<&'static str> {
    if is_idle(board) {
        return None;
    }
    let tasks = array(board, "tasks");
    let gate = board.get("feature").map_or("", |feature| field(feature, "gate"));
    if !matches!(gate, "" | "WORK" | "OPEN") || (!tasks.is_empty() && tasks.iter().all(|task| field(task, "status") == "DONE")) {
        return Some("closing");
    }
    tasks.is_empty().then_some("starting")
}

fn read_board(state: &Path) -> Value {
    fs::read(state.join("board.json")).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or(Value::Null)
}

/// The names of the rules that this session has had, one on a line. The driver runs one session at a time.
fn told(state: &Path) -> std::path::PathBuf {
    state.join("logs/told")
}

fn rules(ctx: &Ctx, name: &str) -> Option<String> {
    let text = fs::read_to_string(ctx.skill_dir.join("references").join(format!("{name}.md"))).ok()?;
    Some(format!("\n{}\n", text.trim_end()))
}

/// What a new session gets with its prompt.
pub fn for_new_session(ctx: &Ctx, state: &Path, is_unattended: bool, start: Option<&Path>) -> String {
    let lbo = ctx.lbo();
    let mut names = if is_unattended { vec!["unattended"] } else { Vec::new() };
    let board = read_board(state);
    names.extend(if is_idle(&board) { Some("starting") } else { stage(&board) });
    if !is_idle(&board) && board.get("feature").is_some_and(|feature| field(feature, "path") == "parallel") {
        names.push("team");
    }
    let mut text = include_str!("../text/session.txt").replace("{lbo}", &lbo);
    let root = ctx.root().unwrap_or_default();
    if let Some(start) = start {
        text.push_str(&include_str!("../text/one-worktree.txt").replace("{start}", &start.display().to_string()).replace("{root}", &root.display().to_string()));
    }
    if let Some(files) = of_project(&root) {
        text.push_str(&format!("{files}{}\n", if start.is_some() { format!(" (in {})", root.display()) } else { String::new() }));
    }
    let mut had = String::new();
    for name in names {
        if let Some(rules) = rules(ctx, name) {
            text.push_str(&rules);
            had.push_str(&format!("{name}\n"));
        }
    }
    let _ = fs::write(told(state), had);
    as_called(&text, &lbo)
}

/// The files with instructions that this repository has. A loop session of Claude Code loads nothing of the repository's
/// own (`--setting-sources user`), so it is told to read them.
pub fn of_project(root: &Path) -> Option<String> {
    let mut files: Vec<String> = ["AGENTS.md", "CLAUDE.md", ".claude/CLAUDE.md"].iter().filter(|file| root.join(file).is_file()).map(ToString::to_string).collect();
    let rules = glob(&root.join(".claude/rules")).into_iter().filter(|file| file.extension().is_some_and(|end| end == "md"));
    files.extend(rules.filter_map(|file| Some(format!(".claude/rules/{}", file.file_name()?.to_str()?))));
    (!files.is_empty()).then(|| format!("This repository's own instructions may not be loaded. Read them before you begin, if you do not have them yet: {}", files.join(", ")))
}

/// What Claude Code shows of a command that succeeded is 30,000 characters; of more, only the beginning.
const SHOWN: usize = 28_000;

/// After a command of a session that succeeded: the rules of the step that begins with it. Not after one that failed,
/// since an agent's shell may cut what a failed command says to a third of what it shows otherwise.
pub fn after(ctx: &Ctx, command: &str, args: &[String], out: &mut Out) {
    if !in_session() {
        return;
    }
    let Ok(root) = ctx.root() else { return };
    let state = ctx.project_path(&root);
    let word = |at: usize| args.get(at).map_or("", String::as_str);
    let name = match command {
        "ref" => word(0),
        "next" | "flow" | "finish" | "gate" | "verify" | "land" => stage(&read_board(&state)).unwrap_or_default(),
        "brief" => match word(1) {
            "analyst" => "requirements",
            "architect" | "merger" => "team",
            _ => "",
        },
        "feature" if (word(0), word(1)) == ("path", "parallel") => "team",
        _ => "",
    };
    if name.is_empty() {
        return;
    }
    // Held to the end: of two briefs made at the same time, one brings the rules.
    let held = lock_file(&told(&state)).and_then(|file| file.lock().map(|()| file));
    let had = fs::read_to_string(told(&state)).unwrap_or_default();
    if had.lines().any(|line| line == name) {
        return;
    }
    if command != "ref" {
        let Some(rules) = rules(ctx, name) else { return };
        if out.written() + rules.len() > SHOWN {
            out.say(format!("Before you go on, read the rules for what comes now: lbo.sh ref {name}"));
            return;
        }
        out.text(format!("\nThe rules for what comes now. They come once in a session; to read them again: lbo.sh ref {name}\n{rules}"));
    }
    if let Ok(mut file) = held {
        let _ = writeln!(file, "{name}");
    }
}

#[cfg(test)]
mod tests {
    use super::{as_called, stage};
    use serde_json::json;

    #[test]
    fn commands_get_the_path() {
        let called = |text: &str| as_called(text, "/s/lbo.sh");
        assert_eq!(called("run: lbo.sh next; `lbo.sh gate` (lbo decisions open)\n"), "run: /s/lbo.sh next; `/s/lbo.sh gate` (/s/lbo.sh decisions open)\n");
        assert_eq!(called("  lbo.sh exec a 'grep '\\''lbo.sh next'\\'' x' (lbo.sh gate)\n"), "  /s/lbo.sh exec a 'grep '\\''lbo.sh next'\\'' x' (/s/lbo.sh gate)\n");
        assert_eq!(called("lbo exec a \"lbo.sh next \\\" lbo.sh next\"; lbo.sh gate"), "/s/lbo.sh exec a \"lbo.sh next \\\" lbo.sh next\"; /s/lbo.sh gate");
        assert_eq!(called("lbo.sh exec <name> <command>\nlbo.sh gate"), "/s/lbo.sh exec <name> <command>\n/s/lbo.sh gate");
        for same in ["/opt/lbo.sh exec x", "'/a b/lbo.sh' exec x", "/lbo audit", "$lbo resume", "branch lbo/R01/T1", "lbo works", "lbo-loop", "lbo.sh.bak", "~/.claude/skills/lbo next", "naïve"] {
            assert_eq!(called(same), same);
        }
    }

    #[test]
    fn stages() {
        assert_eq!(stage(&json!({})), None);
        assert_eq!(stage(&json!({"feature": {"id": "R1", "gate": "CLOSED"}, "tasks": []})), None);
        assert_eq!(stage(&json!({"feature": {"id": "R1"}, "tasks": []})), Some("starting"));
        assert_eq!(stage(&json!({"feature": {"id": "R1"}, "tasks": [{"status": "DONE"}, {"status": "READY"}]})), None);
        assert_eq!(stage(&json!({"feature": {"id": "R1"}, "tasks": [{"status": "DONE"}]})), Some("closing"));
        assert_eq!(stage(&json!({"feature": {"id": "R1", "gate": "VERIFY"}, "tasks": [{"status": "READY"}]})), Some("closing"));
    }
}
