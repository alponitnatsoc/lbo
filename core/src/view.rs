//! What a person looks at: the lines a pipe gets, laid out for a terminal, plus the colours, the banner and the
//! terminal's size. The layout reads nothing but its arguments.
//!
//! The command layer calls `for_person` for status, report, roles, impact, projects, doctor and decisions, and
//! `terminal_text` for help and dash.
#![allow(dead_code)] // called once the commands that show these texts are in this program

use std::collections::{BTreeSet, HashMap};
use std::io::IsTerminal;
use std::process::{Command, Stdio};

use serde_json::Value;

/// The escape codes in use; all empty when there is no colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colours {
    pub b: &'static str,
    pub d: &'static str,
    pub o: &'static str,
    pub g: &'static str,
    pub y: &'static str,
    pub r: &'static str,
    pub c: &'static str,
    pub z: &'static str,
}

impl Colours {
    pub const PLAIN: Colours = Colours { b: "", d: "", o: "", g: "", y: "", r: "", c: "", z: "" };
    pub const ANSI: Colours = Colours {
        b: "\x1b[1m",
        d: "\x1b[2m",
        o: "\x1b[38;5;208m",
        g: "\x1b[32m",
        y: "\x1b[33m",
        r: "\x1b[31m",
        c: "\x1b[36m",
        z: "\x1b[0m",
    };

    /// Colour only on a terminal, and never with `NO_COLOR` or `LBO_PLAIN` set or on a dumb terminal.
    pub fn for_output(terminal: bool) -> Colours {
        let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        let term = std::env::var_os("TERM").filter(|value| !value.is_empty());
        let dumb = term.is_none_or(|value| value == "dumb");
        if terminal && !set("LBO_PLAIN") && !set("NO_COLOR") && !dumb { Colours::ANSI } else { Colours::PLAIN }
    }
}

pub fn banner(colours: &Colours, version: &str) -> String {
    let Colours { o, b, d, z, .. } = *colours;
    let art = concat!(
        "    __    __\n",
        "   / /   / /_  ____\n",
        "  / /   / __ \\/ __ \\\n",
        " / /___/ /_/ / /_/ /\n",
        "/_____/_.___/\\____/\n",
    );
    format!("{o}{art}{z}{b}lbo{z} · loop-budgeted orchestration {d}v{version}{z}\n")
}

/// `(rows, columns)` of the terminal on stdout, `0` for what is not known.
pub fn dimensions() -> (usize, usize) {
    if !std::io::stdout().is_terminal() {
        return (0, 0);
    }
    // stty reads the size of its stdin; stdout can be a terminal even when stdin is redirected.
    let asked = Command::new("stty").arg("size").stdin(Stdio::from(std::io::stdout())).stderr(Stdio::null()).output();
    let size = asked.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
    let mut words = size.split_whitespace();
    let mut number = || words.next().and_then(|word| word.parse().ok()).unwrap_or(0);
    (number(), number())
}

/// A command's output as a person sees it. `out` is the plain output of `command`, `id` its first argument and
/// `backlog` the text of the project's backlog.json. `None`: it could not be laid out; show `out` as it is.
pub fn for_person(command: &str, id: &str, out: &str, width: usize, colours: &Colours, backlog: Option<&str>) -> Option<String> {
    let input = format!("{}\n", out.trim_end_matches('\n'));
    let seen = layout(command, id, &input, width, colours, backlog)?;
    Some(format!("{}\n", seen.trim_end_matches('\n')))
}

/// `help` and `dash`: fitted to the width on a terminal, unchanged otherwise or with `plain` (`LBO_PLAIN` set).
pub fn terminal_text(text: &str, width: usize, plain: bool, colours: &Colours) -> String {
    if width == 0 || plain {
        return text.to_string();
    }
    let out = text.trim_end_matches('\n');
    for_person("text", "", out, width, colours, None).unwrap_or_else(|| format!("{out}\n"))
}

/// The layout itself. `text` is read line by line; every line of the result ends with a newline.
pub fn layout(view: &str, id: &str, text: &str, width: usize, colours: &Colours, backlog: Option<&str>) -> Option<String> {
    let lines: Vec<&str> = if text.is_empty() { Vec::new() } else { text.strip_suffix('\n').unwrap_or(text).split('\n').collect() };
    let page = Page { width, colours: *colours, backlog: Backlog::read(backlog)? };
    let out = if lines.first().is_some_and(|line| line.starts_with("not initialized")) {
        lines.iter().map(|line| typed(line)).collect()
    } else {
        match view {
            "status" => page.status(&lines),
            "report" => page.report(&lines),
            "roles" => page.roles(&lines)?,
            "impact" => page.impact(&lines, id),
            "projects" => page.projects(&lines),
            "doctor" => page.doctor(&lines),
            "decisions" => page.decisions(&lines),
            _ => lines.iter().map(|line| line.to_string()).collect(),
        }
    };
    let mut seen = String::new();
    for piece in &out {
        if width == 0 {
            seen.push_str(piece);
            seen.push('\n');
        } else if !piece.is_empty() {
            // an empty piece has no lines, so a terminal of known width does not get it
            for line in piece.split('\n') {
                page.reflow(line, &mut seen);
            }
        }
    }
    Some(seen)
}

#[derive(Default)]
struct Backlog {
    titles: HashMap<String, String>,
    states: HashMap<String, String>,
    id_width: usize,
    pending: bool,
}

impl Backlog {
    /// `None` for a file that is not JSON or has an item without a text id: nothing is laid out then.
    fn read(text: Option<&str>) -> Option<Backlog> {
        let mut backlog = Backlog::default();
        let mut values = serde_json::Deserializer::from_str(text.unwrap_or_default()).into_iter::<Value>();
        let first = values.next().transpose().ok()?.unwrap_or(Value::Null);
        if values.any(|value| value.is_err()) || !(first.is_object() || first.is_null()) {
            return None;
        }
        let items: Vec<&Value> = match first.get("items") {
            None | Some(Value::Null | Value::Bool(false)) => Vec::new(),
            Some(Value::Array(items)) => items.iter().collect(),
            Some(Value::Object(items)) => items.values().collect(),
            Some(_) => return None,
        };
        for item in items {
            let id = item.get("id")?.as_str()?;
            backlog.id_width = backlog.id_width.max(length(id));
            let title = match item.get("title") {
                None | Some(Value::Null | Value::Bool(false)) => String::new(),
                Some(Value::String(title)) => title.clone(),
                Some(other) => other.to_string(),
            };
            backlog.titles.insert(id.to_string(), title);
            let status = item.get("status").and_then(Value::as_str);
            backlog.pending |= status == Some("PENDING");
            match status {
                Some(status) => backlog.states.insert(id.to_string(), status.to_string()),
                None => backlog.states.remove(id),
            };
        }
        Some(backlog)
    }

    fn title(&self, id: &str) -> &str {
        self.titles.get(id).map_or("", String::as_str)
    }
}

struct Page {
    width: usize,
    colours: Colours,
    backlog: Backlog,
}

impl Page {
    fn compact(&self, min: usize) -> bool {
        self.width > 0 && self.width < min
    }

    fn dim(&self, text: &str) -> String {
        format!("{}{text}{}", self.colours.d, self.colours.z)
    }

    fn title(&self, text: &str) -> String {
        format!("{}{text}{}", self.colours.b, self.colours.z)
    }

    /// A state word with its mark, as wide in every row.
    fn state(&self, status: &str) -> String {
        let word = match status {
            "DONE" | "implemented" => "done".to_string(),
            "ACTIVE" | "IN_PROGRESS" => "working".to_string(),
            "PENDING" | "planned" => "waiting".to_string(),
            "READY" => "ready".to_string(),
            "PARTIAL" => "partial".to_string(),
            "PAUSED" => "paused".to_string(),
            "PARKED" => "parked".to_string(),
            "NEEDS_UPDATE" => "update".to_string(),
            "ROLLED_BACK" => "undone".to_string(),
            other => other.to_ascii_lowercase(),
        };
        let Colours { g, y, r, d, z, .. } = self.colours;
        let (colour, mark) = match word.as_str() {
            "done" => (g, "✓"),
            "waiting" | "ready" => ("", "○"),
            "working" | "partial" | "paused" => (y, "◐"),
            "replaced" | "removed" => (d, "-"),
            _ => (r, "!"),
        };
        format!("{colour}{mark} {}{z}", pad(&word, 8))
    }

    fn loop_state(&self, status: &str) -> String {
        let colour = match status {
            "HALT" => self.colours.r,
            "WAIT" => self.colours.y,
            _ => self.colours.g,
        };
        format!("{colour}{status}{}", self.colours.z)
    }

    /// Wraps a line that is too wide, indented below where it started.
    fn reflow(&self, line: &str, out: &mut String) {
        let width = self.width;
        if visible(line) < width {
            out.push_str(line);
            out.push('\n');
            return;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let continuation = spaces((indent + 2).min(width / 4));
        let (mut row, mut gap, mut has_word) = (String::new(), "", false);
        let mut rest = line;
        while !rest.is_empty() {
            let blank = rest.starts_with(' ');
            let end = rest.find(|c| (c == ' ') != blank).unwrap_or(rest.len());
            let (token, after) = rest.split_at(end);
            rest = after;
            if blank {
                gap = token;
                continue;
            }
            if has_word && visible(&format!("{row}{gap}{token}")) >= width {
                out.push_str(&row);
                out.push('\n');
                row = format!("{continuation}{token}");
            } else {
                row.push_str(gap);
                row.push_str(token);
                has_word = true;
            }
            gap = "";
        }
        out.push_str(&row);
        out.push('\n');
    }

    fn status(&self, lines: &[&str]) -> Vec<String> {
        #[derive(PartialEq)]
        enum Part {
            Other,
            Task,
            Item,
        }
        let Colours { y, r, z, .. } = self.colours;
        let n = self.backlog.id_width;
        let mut part = Part::Other;
        let mut out = Vec::new();
        for &line in lines {
            let shown = if let Some((state, mode, runtime, note)) = loop_line(line) {
                let note = if note.is_empty() { String::new() } else { format!("\n          {note}") };
                format!("{}      {}  {}{note}", self.title("Loop"), self.loop_state(state), self.dim(&format!("{mode}, {runtime}")))
            } else if let Some((id, gate)) = line.strip_prefix("feature: ").and_then(|rest| rest.rsplit_once(" gate=")) {
                part = Part::Task;
                if none(id) || (gate == "CLOSED" && self.backlog.states.get(id).is_none_or(|state| state != "ACTIVE")) {
                    let hint = if self.backlog.pending {
                        format!("\n          {}", self.dim("Build the next item with /lbo next in Claude Code or $lbo next in Codex."))
                    } else {
                        String::new()
                    };
                    format!("{}       no requirement is being built{hint}", self.title("Now"))
                } else {
                    let step = self.dim(&format!("step {gate}"));
                    format!("{}       {}  {}\n          {step}", self.title("Now"), self.title(id), self.backlog.title(id))
                }
            } else if line.starts_with("NOT PASSED YET") {
                part = Part::Other;
                format!("\n{}  {}", self.title("Left for later, not passed yet"), self.dim("details: lbo deferred"))
            } else if let Some(rest) = line.strip_prefix("backlog: ") {
                part = Part::Item;
                format!("\n{}   {rest}", self.title("Backlog"))
            } else if line.starts_with("requests waiting for add") {
                part = Part::Other;
                let ids = line.split_once(':').map_or(line, |(_, ids)| ids.trim_start_matches(' '));
                let first = if ids.is_empty() { "null" } else { ids.split(' ').next().unwrap_or_default() };
                let hint = format!("Add to the backlog with /lbo add {first} in Claude Code or $lbo add {first} in Codex.");
                format!("\n{}  {ids}\n  {}", self.title("Saved requests"), self.dim(&hint))
            } else if part == Part::Task && task_like(line) {
                match task_row(line) {
                    None => line.to_string(),
                    Some((id, state, time, title)) => {
                        let time = time.map_or_else(String::new, |time| format!("{time}  "));
                        let title = if title == "(role step)" { "" } else { title };
                        format!("  {}  {}  {time}{title}", self.state(state), pad(id, n))
                    }
                }
            } else if let Some((id, state, title)) = (part == Part::Item).then(|| item_row(line)).flatten() {
                format!("  {}  {}  {title}", self.state(state), pad(id, n))
            } else if part == Part::Item && line.starts_with("    missing ") {
                let indent = if self.compact(65) { "    ".to_string() } else { spaces(16 + n) };
                format!("{indent}{y}{}{z}", typed(line.get(4..).unwrap_or_default()))
            } else if line.starts_with("ORPHAN") || line.starts_with("UNFINISHED") {
                format!("  {r}!{z} {}", typed(line))
            } else {
                typed(line)
            };
            out.push(shown);
        }
        out
    }

    fn report(&self, lines: &[&str]) -> Vec<String> {
        const HEADS: [&str; 7] = ["tasks", "retries", "blocked", "fixes", "stops", "sessions", "quota"];
        let Colours { b, y, z, .. } = self.colours;
        let n = self.backlog.id_width;
        let rows: Vec<[&str; 9]> = lines.iter().filter_map(|line| report_row(line)).collect();
        let mut out = Vec::new();
        if rows.is_empty() {
            out.push("no requirement is finished yet".to_string());
        } else {
            out.push(self.title("Finished requirements"));
            let percent = |quota: &str| if quota == "-" { quota.to_string() } else { format!("{quota}%") };
            if !self.compact(n + 72) {
                let heads: String = HEADS.iter().map(|head| left(head, length(head) + 2)).collect();
                out.push(self.dim(&format!("  {}  {heads}", pad("", n))));
            }
            for [id, _, quota, tasks, retries, blocked, fixes, stops, sessions] in rows {
                let title = self.backlog.title(id);
                if self.compact(n + 72) {
                    out.push(format!("  {}  {title}", self.title(id)));
                    out.push(format!("    {tasks} tasks · {retries} retries · {blocked} blocked · {fixes} fixes"));
                    out.push(format!("    {stops} stops · {sessions} sessions · quota {}", percent(quota)));
                } else {
                    let quota = percent(quota);
                    let values = [tasks, retries, blocked, fixes, stops, sessions, quota.as_str()];
                    let cells: String = values.iter().zip(HEADS).map(|(value, head)| left(value, length(head) + 2)).collect();
                    out.push(format!("  {}  {cells}   {title}", pad(id, n)));
                }
            }
            out.push(self.dim("  stops: times it waited for you;  quota: share of a 5-hour window;  -: not recorded"));
        }
        let mut rest = lines.iter().filter(|line| !(report_head(line) || report_row(line).is_some())).peekable();
        if rest.peek().is_some() {
            out.push(String::new());
        }
        for line in rest {
            let line = typed(line);
            let kind = ["partial", "parked", "rolled back", "delegated"]
                .into_iter()
                .find_map(|kind| Some((kind, line.strip_prefix(kind)?.strip_prefix(' ')?.trim_start_matches(' '))));
            out.push(if let Some((kind, text)) = kind {
                format!("{y}{}{z}{text}", pad(kind, 12))
            } else if line.starts_with("checkpoints") || line.starts_with("decisions") {
                let end = line.find(|c: char| !c.is_ascii_lowercase()).unwrap_or(line.len());
                let (word, after) = line.split_at(end);
                format!("{b}{word}{z}{after}")
            } else if line.starts_with("NOT PASSED YET") {
                format!("{y}{line}{z}")
            } else {
                line
            });
        }
        out
    }

    /// `None` with no input at all.
    fn roles(&self, lines: &[&str]) -> Option<Vec<String>> {
        let (head, rows) = lines.split_first()?;
        let Some((id, size, tags)) = roles_head(head) else { return Some(lines.iter().map(|line| line.to_string()).collect()) };
        let Colours { g, y, d, z, .. } = self.colours;
        let parsed = rows.iter().filter_map(|line| role_row(line));
        let claude = parsed.clone().map(|row| length(row.claude) + 2).fold(9, usize::max);
        let codex = parsed.map(|row| length(row.codex) + 2).fold(16, usize::max);
        let stacked = self.compact(66 + claude + codex);
        let mut out = vec![if id == "none" {
            self.title(&format!("Roles for a requirement of size {size}"))
        } else {
            let tags = if tags.is_empty() { "none" } else { tags };
            let about = self.dim(&format!("size {size}, tags: {tags}"));
            format!("{}  {}\n{about}", self.title(&format!("Roles for {id}")), self.backlog.title(id))
        }];
        out.push(String::new());
        if !stacked {
            let heads = format!("{}{}{}{}effort", spaces(33), pad("when", 25), pad("Claude", claude), pad("Codex", codex));
            out.push(self.dim(&heads));
        }
        for line in rows {
            let Some(row) = role_row(line) else {
                out.push(line.to_string());
                continue;
            };
            let tagged = format!("with the tag {}", row.role);
            let when = match row.rule {
                "always" => "for every requirement",
                "off" => "switched off",
                "medium" => "for size M and L",
                "large" => "only for size L",
                "tagged" => &tagged,
                "on_fail" => "when a check fails",
                "unattended" => "in unattended runs",
                other => other,
            };
            let on = match row.on {
                "yes" => format!("{g}✓ runs"),
                "no" => format!("{d}- skipped"),
                _ => format!("{y}◐ if needed"),
            };
            if stacked {
                out.push(format!("  {}  {on}{z}  {when}", self.title(row.role)));
                out.push(format!("    Claude {} · Codex {} · {} effort", row.claude, row.codex, row.effort));
            } else {
                let mark = format!("{on}{}{z}", spaces(12usize.saturating_sub(visible(&on))));
                let (role, when) = (pad(row.role, 15), pad(when, 25));
                let models = format!("{}{}", pad(row.claude, claude), pad(row.codex, codex));
                out.push(format!("  {mark}  {role}  {when}{models}{}", self.dim(row.effort)));
            }
        }
        out.push(String::new());
        out.push(self.dim("Set models and role defaults in config.json, then run lbo setup. See lbo help roles for per-project and per-requirement settings."));
        Some(out)
    }

    fn impact(&self, lines: &[&str], id: &str) -> Vec<String> {
        #[derive(PartialEq)]
        enum Part {
            Other,
            Requirement,
            Feature,
            Rule,
        }
        let Colours { b, z, .. } = self.colours;
        let n = self.backlog.id_width;
        let mut part = Part::Other;
        let mut out = Vec::new();
        for &line in lines {
            if line == "requirements sharing files:" {
                part = Part::Requirement;
                out.push(self.title("Requirements that change the same files"));
            } else if line == "features on those files:" {
                part = Part::Feature;
                out.push(format!("\n{}", self.title("Features in those files")));
            } else if line.starts_with("rules in force") {
                part = Part::Rule;
                out.push(format!("\n{}", self.title("Rules that every requirement must respect")));
            } else if let Some((found, state, text)) = (part == Part::Requirement).then(|| requirement_row(line)).flatten() {
                if found == id {
                    continue;
                }
                let title = self.backlog.title(found);
                let after = (!title.is_empty()).then(|| text.strip_prefix(title)?.strip_prefix(": ")).flatten();
                let (name, files) = after.map_or((text, ""), |files| (title, files));
                let mut shown = format!("  {}  {}  {name}", self.state(state), pad(found, n));
                if !files.is_empty() {
                    let all: Vec<&str> = files.split(", ").collect();
                    let names: BTreeSet<Option<&str>> =
                        all.iter().map(|file| (!file.is_empty()).then(|| file.rsplit('/').next().unwrap_or_default())).collect();
                    let names: Vec<&str> = names.into_iter().map(Option::unwrap_or_default).collect();
                    let indent = if self.compact(65) { "    ".to_string() } else { spaces(16 + n) };
                    let plural = if all.len() == 1 { "" } else { "s" };
                    let count = format!("{} file{plural}: {}", all.len(), names.join(", "));
                    shown.push_str(&format!("\n{indent}{}", self.dim(&count)));
                }
                out.push(shown);
            } else if let Some((found, title, state, requirements)) = (part == Part::Feature).then(|| feature_row(line)).flatten() {
                let listed = (!requirements.is_empty()).then(|| requirements.split(','));
                let mut states = listed.into_iter().flatten().filter_map(|one| self.backlog.states.get(one)).peekable();
                let done = states.peek().is_some() && states.all(|state| state == "DONE");
                let state = self.state(if done { "DONE" } else { state });
                out.push(format!("  {state}  {}  {title}", pad(found, if self.compact(65) { 0 } else { 20 })));
            } else if let Some((found, kind, text)) = (part == Part::Rule).then(|| rule_row(line)).flatten() {
                out.push(format!("  {}{b}{kind}{z}\n       {text}", pad(found, 5)));
            } else {
                out.push(line.to_string());
            }
        }
        out.push(String::new());
        out.push(self.dim("For full paths, pipe lbo impact to cat."));
        out
    }

    fn projects(&self, lines: &[&str]) -> Vec<String> {
        if lines.is_empty() {
            return vec!["no project yet; in a repository: lbo init".to_string()];
        }
        let shown = |line: &&str| {
            if !line.starts_with("  loop=") {
                let name = line.rsplit('/').next().unwrap_or_default();
                return Some(format!("{}  {}", self.title(name), self.dim(line)));
            }
            let (state, feature, gate, tasks, backlog) = project_row(line)?;
            let now = if none(feature) || (gate == "CLOSED" && tasks == "0") {
                "no requirement is being built".to_string()
            } else {
                let plural = if tasks == "1" { "" } else { "s" };
                format!("building {feature} (step {gate}, {tasks} task{plural})")
            };
            let backlog = backlog.map_or_else(|| self.dim("no backlog yet"), |backlog| format!("backlog: {backlog}"));
            Some(format!("  loop {}, {now}\n  {backlog}\n", self.loop_state(state)))
        };
        lines.iter().filter_map(shown).collect()
    }

    fn doctor(&self, lines: &[&str]) -> Vec<String> {
        let Colours { g, y, r, z, .. } = self.colours;
        let shown = |line: &&str| {
            if let Some((feature, state, gate)) = doctor_row(line) {
                let now = if none(feature) { "no requirement is being built".to_string() } else { format!("building {feature}, step {gate}") };
                format!("loop: {}   {now}", self.loop_state(state))
            } else if line.starts_with("ready: yes") {
                format!("{g}✓ {line}{z}")
            } else if line.starts_with("ready: no") {
                format!("{r}! {line}{z}")
            } else if line.starts_with("cannot start yet") || line.starts_with("would close PARTIAL") {
                format!("{y}{}{z}", typed(line))
            } else {
                typed(line)
            }
        };
        lines.iter().map(shown).collect()
    }

    fn decisions(&self, lines: &[&str]) -> Vec<String> {
        let shown = |line: &&str| {
            if decision_head(line) || line.starts_with("WAITING FOR YOU") {
                self.title(&typed(line))
            } else if line.starts_with("    why: ") || line.starts_with("    detail: ") {
                self.dim(&typed(line))
            } else {
                typed(line)
            }
        };
        lines.iter().map(shown).collect()
    }
}

// ---- text ------------------------------------------------------------------------------------------------------

fn length(text: &str) -> usize {
    text.chars().count()
}

fn spaces(n: usize) -> String {
    " ".repeat(n)
}

fn pad(text: &str, n: usize) -> String {
    format!("{text}{}", spaces(n.saturating_sub(length(text))))
}

fn left(text: &str, n: usize) -> String {
    format!("{}{text}", spaces(n.saturating_sub(length(text))))
}

/// The characters on screen: colour codes (`ESC [ digits and ; m`) take no room.
fn visible(text: &str) -> usize {
    let mut parts = text.split("\x1b[");
    let mut count = parts.next().map_or(0, length);
    for part in parts {
        let after = part.trim_start_matches(|c: char| c.is_ascii_digit() || c == ';').strip_prefix('m');
        count += after.map_or_else(|| 2 + length(part), length);
    }
    count
}

/// People type `lbo`; agents call the script by its path, which stays as it is.
fn typed(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut copied = 0;
    for (at, found) in line.match_indices("lbo.sh") {
        let (Some(before), Some(after)) = (line.get(..at), line.get(at + found.len()..)) else { continue };
        let in_path = before.ends_with(|c: char| c.is_alphanumeric() || "/_.-".contains(c));
        if !in_path && (after.is_empty() || after.starts_with([' ', ')', '`'])) {
            out.push_str(line.get(copied..at).unwrap_or_default());
            out.push_str("lbo");
            copied = at + found.len();
        }
    }
    out.push_str(line.get(copied..).unwrap_or_default());
    out
}

fn none(value: &str) -> bool {
    matches!(value, "" | "null" | "none")
}

// ---- the lines the views know ------------------------------------------------------------------------------------

/// The run of non-blank characters at the start, and what follows it.
fn word(text: &str) -> (&str, &str) {
    text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()))
}

/// `word` that must not be empty.
fn some_word(text: &str) -> Option<(&str, &str)> {
    Some(word(text)).filter(|(found, _)| !found.is_empty())
}

/// `loop: <state> mode=<mode> runtime=<runtime> <note>`
fn loop_line(line: &str) -> Option<(&str, &str, &str, &str)> {
    let (state, rest) = word(line.strip_prefix("loop: ")?);
    let (mode, rest) = word(rest.strip_prefix(" mode=")?);
    let (runtime, note) = word(rest.strip_prefix(" runtime=")?);
    Some((state, mode, runtime, note.trim_start_matches(' ')))
}

/// Two blanks, a word, two blanks, a word.
fn task_like(line: &str) -> bool {
    let first = line.strip_prefix("  ").and_then(some_word);
    first.and_then(|(_, rest)| rest.strip_prefix("  ")).and_then(some_word).is_some()
}

/// `  <id>  <state>[ <n>m]  est <estimate>  <title>`
fn task_row(line: &str) -> Option<(&str, &str, Option<&str>, &str)> {
    let (id, rest) = some_word(line.strip_prefix("  ")?)?;
    let (state, rest) = some_word(rest.strip_prefix("  ")?)?;
    let timed = rest.strip_prefix(' ').map(word).filter(|(time, _)| {
        time.strip_suffix('m').is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()))
    });
    let (time, rest) = timed.map_or((None, rest), |(time, rest)| (Some(time), rest));
    let (_, rest) = word(rest.strip_prefix("  est ")?);
    Some((id, state, time, rest.strip_prefix("  ")?))
}

/// `  <id>  <STATE>  <title>`
fn item_row(line: &str) -> Option<(&str, &str, &str)> {
    let (id, rest) = some_word(line.strip_prefix("  ")?)?;
    let (state, rest) = some_word(rest.strip_prefix("  ")?)?;
    let capitals = state.bytes().all(|c| c.is_ascii_uppercase() || c == b'_');
    let title = rest.strip_prefix("  ")?;
    capitals.then_some((id, state, title))
}

/// `<id> <method>` and seven numbers, apart by blanks.
fn report_row(line: &str) -> Option<[&str; 9]> {
    if line.starts_with(' ') || line.ends_with(' ') {
        return None;
    }
    let fields: Vec<&str> = line.split(' ').filter(|field| !field.is_empty()).collect();
    let fields: [&str; 9] = fields.try_into().ok()?;
    let [id, method, numbers @ ..] = fields;
    let known = !id.contains(char::is_whitespace)
        && method.bytes().all(|c| c.is_ascii_lowercase())
        && numbers.iter().all(|number| number.bytes().all(|c| c.is_ascii_digit() || c == b'-' || c == b'.'));
    known.then_some(fields)
}

/// `id  method  ...`, the heading of those rows in a pipe.
fn report_head(line: &str) -> bool {
    let rest = line.strip_prefix("id ").map(|rest| rest.trim_start_matches(' '));
    rest.is_some_and(|rest| rest.starts_with("method "))
}

/// `item: <id>  size: <size>  tags: <tags>`
fn roles_head(line: &str) -> Option<(&str, &str, &str)> {
    let (rest, tags) = line.strip_prefix("item: ")?.rsplit_once("  tags: ")?;
    let (id, size) = rest.rsplit_once("  size: ")?;
    Some((id, size, tags))
}

#[derive(Clone, Copy)]
struct Role<'a> {
    role: &'a str,
    on: &'a str,
    effort: &'a str,
    rule: &'a str,
    claude: &'a str,
    codex: &'a str,
}

/// `<role> <on> <tier>/<effort> (rule: <rule>)  claude=<model> codex=<model>`
fn role_row(line: &str) -> Option<Role<'_>> {
    let blanks = |text: &'_ str| text.len() - text.trim_start_matches(' ').len();
    let after_blanks = |text| Some(blanks(text)).filter(|&n| n > 0).and_then(|n| text.get(n..));
    let (role, rest) = some_word(line)?;
    let rest = after_blanks(rest)?;
    let (on, rest) =
        ["yes", "no", "on failure", "unattended"].into_iter().find_map(|on| Some((on, after_blanks(rest.strip_prefix(on)?)?)))?;
    let (tier, rest) = rest.split_once('/')?;
    if tier.is_empty() || tier.contains(' ') {
        return None;
    }
    let (effort, rest) = some_word(rest)?;
    let rest = after_blanks(rest)?.strip_prefix("(rule: ")?;
    let (rest, codex) = rest.rsplit_once(" codex=")?;
    let (rule, claude) = rest.rsplit_once(")  claude=")?;
    Some(Role { role, on, effort, rule, claude, codex })
}

/// `  <id> (<state>) <text>`
fn requirement_row(line: &str) -> Option<(&str, &str, &str)> {
    let (id, rest) = some_word(line.strip_prefix("  ")?)?;
    let (state, text) = rest.strip_prefix(" (")?.split_once(')')?;
    Some((id, state, text.strip_prefix(' ')?))
}

/// `  <id> <title> (<state>) reqs: <ids>`
fn feature_row(line: &str) -> Option<(&str, &str, &str, &str)> {
    let (id, rest) = some_word(line.strip_prefix("  ")?)?;
    let rest = rest.strip_prefix(' ')?;
    // the title may hold brackets of its own: the state is in the last pair that "reqs:" follows
    rest.rmatch_indices(" (").find_map(|(at, mark)| {
        let (state, after) = rest.get(at + mark.len()..)?.split_once(')')?;
        Some((id, rest.get(..at)?, state, after.strip_prefix(" reqs: ")?))
    })
}

/// `  <id> <kind>: <text>[ [<reference>]]`; the reference is not shown.
fn rule_row(line: &str) -> Option<(&str, &str, &str)> {
    let (id, rest) = some_word(line.strip_prefix("  ")?)?;
    let (kind, text) = rest.strip_prefix(' ')?.split_once(':')?;
    let text = text.strip_prefix(' ')?;
    let reference = |at: usize| {
        let inside = text.get(at..).and_then(|end| end.strip_prefix(" [")?.strip_suffix(']'));
        inside.is_some_and(|inside| !inside.contains(']'))
    };
    let end = text.match_indices(" [").map(|(at, _)| at).find(|&at| reference(at));
    Some((id, kind, end.and_then(|end| text.get(..end)).unwrap_or(text)))
}

/// `  loop=<state> feature=<id> gate=<gate> active-tasks=<n>[  backlog: <counts>]`
fn project_row(line: &str) -> Option<(&str, &str, &str, &str, Option<&str>)> {
    let (state, rest) = word(line.strip_prefix("  loop=")?);
    let rest = rest.strip_prefix(" feature=")?;
    rest.rmatch_indices(" gate=").find_map(|(at, mark)| {
        let (gate, after) = word(rest.get(at + mark.len()..)?);
        let after = after.strip_prefix(" active-tasks=")?;
        let end = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
        let (tasks, after) = after.split_at(end);
        let backlog = if after.is_empty() { None } else { Some(after.strip_prefix("  backlog: ")?) };
        (!tasks.is_empty()).then_some((state, rest.get(..at)?, gate, tasks, backlog))
    })
}

/// `feature: <id> loop=<state> gate=<gate>`
fn doctor_row(line: &str) -> Option<(&str, &str, &str)> {
    let (rest, gate) = line.strip_prefix("feature: ")?.rsplit_once(" gate=")?;
    let (feature, state) = rest.rsplit_once(" loop=")?;
    let plain = !state.contains(char::is_whitespace) && !gate.contains(char::is_whitespace);
    plain.then_some((feature, state, gate))
}

/// A line that starts a decision: text at the margin, two blanks, then the state of what it is about.
fn decision_head(line: &str) -> bool {
    const STATES: [&str; 9] =
        ["DONE", "ACTIVE", "PENDING", "PARTIAL", "PARKED", "ROLLED_BACK", "REPLACED", "REMOVED", "NEEDS_UPDATE"];
    let Some(first) = line.chars().next().filter(|c| !c.is_whitespace()) else { return false };
    let rest = line.get(first.len_utf8()..).unwrap_or_default();
    rest.match_indices(' ').any(|(at, _)| {
        let Some(after) = rest.get(at..).and_then(|end| end.strip_prefix("  ")) else { return false };
        STATES.iter().any(|state| {
            let end = after.strip_prefix(state);
            end.is_some_and(|end| !end.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{Colours, banner, layout, terminal_text, typed, visible};

    const BACKLOG: &str = r#"{"items":[{"id":"R01","title":"Login","status":"DONE"},{"id":"R02","title":"Sync","status":"PENDING"}]}"#;

    fn plain(view: &str, text: &str, width: usize) -> String {
        layout(view, "", text, width, &Colours::PLAIN, Some(BACKLOG)).unwrap_or_default()
    }

    #[test]
    fn status_rows_are_laid_out() {
        let seen = plain("status", "loop: RUN mode=auto runtime=claude\nfeature: none gate=CLOSED\nbacklog: 1 pending\n  R02  PENDING  Sync\n", 0);
        assert!(seen.starts_with("Loop      RUN  auto, claude\nNow       no requirement is being built\n          Build the next"));
        assert!(seen.ends_with("\nBacklog   1 pending\n  ○ waiting   R02  Sync\n"), "{seen}");
    }

    #[test]
    fn a_wide_line_wraps_and_a_known_width_drops_blank_pieces() {
        assert_eq!(plain("text", "  one two three\n\nx\n", 10), "  one two\n  three\nx\n");
        assert_eq!(plain("text", "a\n\nb\n", 0), "a\n\nb\n");
        assert_eq!(terminal_text("as it is\n\n", 0, false, &Colours::PLAIN), "as it is\n\n");
    }

    #[test]
    fn roles_without_input_or_a_broken_backlog_are_not_laid_out() {
        assert_eq!(layout("roles", "", "", 0, &Colours::PLAIN, None), None);
        assert_eq!(layout("text", "", "a\n", 0, &Colours::PLAIN, Some("{")), None);
    }

    #[test]
    fn colours_take_no_room_and_paths_keep_their_name() {
        assert_eq!(visible("\x1b[38;5;208mab\x1b[0m"), 2);
        assert_eq!(typed("run lbo.sh next, /x/lbo.sh (lbo.sh)"), "run lbo next, /x/lbo.sh (lbo)");
        assert!(banner(&Colours::PLAIN, "1.2.3").ends_with("\nlbo · loop-budgeted orchestration v1.2.3\n"));
    }
}
