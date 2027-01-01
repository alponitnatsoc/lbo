//! What must be known of the listed checks: one line for each listed check, with the command that `exec` records for it. The
//! arguments of a listed "lbo.sh exec ..." are read without running a shell.

use serde::Serialize;
use serde_json::Value;

use crate::context::in_shell;
use crate::landing::{array, strings};

#[derive(Serialize, Clone)]
pub struct Check {
    /// As listed.
    pub check: String,
    /// It waits for the full run of a batch: that stops no landing, and is no pass either.
    pub deferred: bool,
    /// It protects data: it never waits.
    pub data: bool,
    pub repeat: u64,
    pub name: String,
    pub max: Option<u64>,
    pub quiet: Option<u64>,
    pub wrapped: bool,
    /// The command to give an agent.
    pub run: String,
    /// What `exec` then records; None when no run can prove it.
    pub cmd: Option<String>,
}

impl Check {
    fn unreadable() -> Check {
        Check {
            check: "cannot read checks".to_string(),
            deferred: false,
            data: true,
            repeat: 1,
            name: String::new(),
            max: None,
            quiet: None,
            wrapped: false,
            run: "Repair the check list or reinstall LBO.".to_string(),
            cmd: None,
        }
    }
}

const BLANK: [char; 2] = [' ', '\t'];

/// `board` is a board, or anything with feature.checks, feature.deferred and feature.data. `skill` and `home` are the
/// skill folder and HOME.
pub fn check_lines(board: &Value, skill: &str, home: &str) -> Vec<Check> {
    let feature = board.get("feature").unwrap_or(&Value::Null);
    let (later, data) = (strings(feature, "deferred"), strings(feature, "data"));
    let mut lines = Vec::new();
    for (at, check) in array(feature, "checks").iter().enumerate() {
        let Some(check) = check.as_str() else {
            lines.push(Check::unreadable());
            return lines;
        };
        let mut line = Check {
            check: check.to_string(),
            deferred: later.iter().any(|listed| listed == check),
            data: data.iter().any(|listed| listed == check),
            repeat: 1,
            name: format!("check-{}", at + 1),
            max: None,
            quiet: None,
            wrapped: false,
            run: String::new(),
            cmd: None,
        };
        if diffcheck(check) == Some(Diffcheck::Listed) {
            // with `&& make test` behind it, it is a command to run
            if line.data {
                line.deferred = false;
                line.run = "Use a data check that tests behavior. diffcheck only checks file paths.".to_string();
                lines.push(line);
            }
            continue;
        }
        if is_exec(check) {
            line.wrapped = true;
            line.run = check.to_string();
            let read = (!check.contains(['\r', '\n'])).then(|| wrapper(check, home)).flatten();
            match read {
                Some(read) => {
                    line.name = read.name;
                    line.cmd = Some(read.cmd);
                    line.repeat = read.repeat.unwrap_or(line.repeat);
                    line.max = read.max;
                    line.quiet = read.quiet;
                }
                None => {
                    line.deferred = false;
                    line.run = "Unsupported exec wrapper. List the command directly or single-quote it after the log name.".to_string();
                }
            }
        } else {
            let quoted = check.replace('\'', "'\\''");
            line.run = format!("{} exec {} '{quoted}'", in_shell(&format!("{skill}/scripts/lbo.sh")), line.name);
            line.cmd = Some(check.to_string());
        }
        lines.push(line);
    }
    lines
}

/// What a listed line that begins with `diffcheck`, or `<path>lbo.sh diffcheck`, is.
#[derive(PartialEq, Eq, Debug)]
pub enum Diffcheck {
    /// `diffcheck R01`, `diffcheck R01: only src, no tests`: no check of its own, since landing looks at the files itself.
    Listed,
    /// `lbo.sh diffcheck R01 && make test`: a command with more behind it.
    Command,
    /// A text with characters that a shell acts on, which is no command that works: no shell may get it.
    Unclear,
}

/// A text about a diffcheck in which a shell would act on something: fine in a list, never as a command.
pub fn is_only_described(line: &str) -> bool {
    match diffcheck(line) {
        Some(Diffcheck::Listed) => line.contains([';', '&', '|', '<', '>', '`', '\n', '$', '(']),
        found => found == Some(Diffcheck::Unclear),
    }
}

/// None for a line that is about something else.
pub fn diffcheck(line: &str) -> Option<Diffcheck> {
    let text = line.trim_start_matches(BLANK);
    let (is_called, text) = match text.split_once(BLANK) {
        Some((first, rest)) if first.ends_with("lbo.sh") && !first.contains('\n') => (true, rest.trim_start_matches(BLANK)),
        _ => (false, text),
    };
    let rest = text.strip_prefix("diffcheck")?;
    if rest.starts_with(|c: char| c.is_alphanumeric() || "_-./=".contains(c)) {
        return None; // another program
    }
    if !rest.contains([';', '&', '|', '<', '>', '`', '\n']) && !rest.contains("$(") {
        return Some(Diffcheck::Listed);
    }
    let rest = rest.trim_start_matches(BLANK);
    let after = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || "_-./".contains(c));
    Some(if after.starts_with(':') && !after.contains('\n') {
        Diffcheck::Listed
    } else if is_called && after.trim_start_matches(BLANK).starts_with([';', '&', '|', '<', '>', '\n']) {
        Diffcheck::Command
    } else {
        Diffcheck::Unclear
    })
}

/// What follows `lbo exec` or `<path>/lbo.sh exec`, when the text starts with it.
fn after_exec(check: &str, plain_path: bool) -> Option<&str> {
    let text = check.trim_start_matches(BLANK);
    let end = text.find(char::is_whitespace)?;
    let (program, rest) = text.split_at(end);
    let (folder, name) = program.rsplit_once('/').map_or(("", program), |(folder, name)| (folder, name));
    if !matches!(name, "lbo" | "lbo.sh") || (plain_path && !folder.chars().all(|c| c.is_ascii_alphanumeric() || "._/+-".contains(c))) {
        return None;
    }
    let after = rest.strip_prefix(BLANK)?.trim_start_matches(BLANK).strip_prefix("exec")?;
    (after.is_empty() || after.starts_with(BLANK)).then_some(after)
}

fn is_exec(check: &str) -> bool {
    after_exec(check, false).is_some()
}

struct Wrapper {
    name: String,
    cmd: String,
    repeat: Option<u64>,
    max: Option<u64>,
    quiet: Option<u64>,
}

/// The next word, and what follows the blanks after it; None when no blank ends it.
fn word(text: &str) -> Option<(&str, &str)> {
    let (first, rest) = text.split_once(BLANK)?;
    Some((first, rest.trim_start_matches(BLANK)))
}

fn wrapper(check: &str, home: &str) -> Option<Wrapper> {
    let mut rest = after_exec(check, true)?.trim_start_matches(BLANK);
    let mut read = Wrapper { name: String::new(), cmd: String::new(), repeat: None, max: None, quiet: None };
    loop {
        let (first, after) = word(rest)?;
        if !matches!(first, "-n" | "--max" | "--quiet") {
            let named = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
            if first.is_empty() || first.starts_with('-') || !first.chars().all(named) {
                return None;
            }
            read.name = first.to_string();
            rest = after;
            break;
        }
        let (number, after) = word(after)?;
        if number.len() > 9 || number.starts_with('0') || !number.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let number = number.parse().ok()?;
        match first {
            "-n" => read.repeat = Some(number),
            "--max" => read.max = Some(number),
            _ => read.quiet = Some(number),
        }
        rest = after;
    }
    read.cmd = arguments(rest, home)?;
    (!read.cmd.trim().is_empty()).then_some(read)
}

/// Adjacent fragments make one word, including '\'' for an apostrophe. exec joins its arguments with one space.
/// Whitespace inside quotes stays. None for what a shell would expand, or an unfinished quote.
fn arguments(text: &str, home: &str) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let after = rest.get(first.len_utf8()..).unwrap_or_default();
        if BLANK.contains(&first) {
            words.extend(current.take());
            rest = rest.trim_start_matches(BLANK);
            continue;
        }
        let mut piece = String::new();
        rest = match first {
            '\'' => {
                let (inside, after) = after.split_once('\'')?;
                piece.push_str(inside);
                after
            }
            '"' => {
                let end = closing_quote(after)?;
                piece = quoted(after.get(..end)?, home)?;
                after.get(end + 1..)?
            }
            '\\' => {
                let next = after.chars().next()?;
                piece.push(next);
                after.get(next.len_utf8()..)?
            }
            c if c.is_ascii_alphanumeric() || "._/+=:@%,-".contains(c) => {
                piece.push(c);
                after
            }
            _ => return None,
        };
        current.get_or_insert_default().push_str(&piece);
    }
    words.extend(current);
    Some(words.join(" "))
}

/// Where the double quote that closes the text is.
fn closing_quote(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Some(at),
            '\\' => {
                chars.next()?;
            }
            _ => {}
        }
    }
    None
}

/// Inside double quotes: HOME and literal characters. Other expansions cannot be verified after the fact.
fn quoted(inside: &str, home: &str) -> Option<String> {
    let mut text = String::new();
    let mut rest = inside;
    while let Some(c) = rest.chars().next() {
        let after = rest.get(c.len_utf8()..).unwrap_or_default();
        rest = match c {
            '\\' => {
                let next = after.chars().next()?;
                if !"\\\"$`".contains(next) {
                    text.push('\\');
                }
                text.push(next);
                after.get(next.len_utf8()..)?
            }
            '$' => {
                let plain = after.strip_prefix("HOME").filter(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
                let rest = after.strip_prefix("{HOME}").or(plain)?;
                text.push_str(home);
                rest
            }
            '`' => return None,
            c => {
                text.push(c);
                after
            }
        };
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Diffcheck, check_lines, diffcheck};

    fn line(check: &str) -> Option<(String, Option<String>, u64)> {
        let board = json!({"feature": {"checks": [check]}});
        check_lines(&board, "/s", "/h").pop().map(|line| (line.name, line.cmd, line.repeat))
    }

    #[test]
    fn reads_what_exec_would_record() {
        let read = |name: &str, cmd: &str, repeat| Some((name.to_string(), Some(cmd.to_string()), repeat));
        assert_eq!(line("make test"), read("check-1", "make test", 1));
        assert_eq!(line("lbo.sh exec -n 3 --max 5 unit 'a && b'"), read("unit", "a && b", 3));
        assert_eq!(line("/x/lbo.sh exec unit make \"$HOME/a b\" 'it'\\''s'"), read("unit", "make /h/a b it's", 1));
        assert_eq!(line("lbo exec unit make $X"), Some(("check-1".to_string(), None, 1)));
        assert_eq!(line("lbo.sh diffcheck _int"), None);
        for text in ["diffcheck R01: only `src/**`; no tests & no docs", "/x/lbo.sh diffcheck R01: $(only) src", "diffcheck: src | docs"] {
            assert_eq!(line(text), None, "{text}");
        }
        assert_eq!(diffcheck("/x/lbo.sh diffcheck _int && make"), Some(Diffcheck::Command));
        assert_eq!(diffcheck("/x/lbo.sh diffcheck; make"), Some(Diffcheck::Command));
        for text in ["diffcheck R01 && make", "diffcheck only `src`", "lbo.sh diffcheck only `src` && make", "diffcheck R01: a\nmake", "diffcheck `x`"] {
            assert_eq!(diffcheck(text), Some(Diffcheck::Unclear), "{text}");
        }
        for text in ["diffcheck.sh; x", "diffcheck-all `x`", "make diffcheck; x"] {
            assert_eq!(diffcheck(text), None, "{text}");
        }
        assert_eq!(line("diffcheck _int && make"), read("check-1", "diffcheck _int && make", 1));
    }

    #[test]
    fn a_direct_check_is_quoted_for_the_shell() {
        let lines = check_lines(&json!({"feature": {"checks": ["echo 'a'"], "deferred": ["echo 'a'"]}}), "/s", "/h");
        assert_eq!(lines.first().map(|line| (line.run.as_str(), line.deferred)), Some(("/s/scripts/lbo.sh exec check-1 'echo '\\''a'\\'''", true)));
    }
}
