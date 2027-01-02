//! What a person reads about the map and the decisions (`map`, `coverage`, `impact`, `decisions` of lbo.sh).

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::context::{Ctx, Project};
use crate::model::{self, text};
use crate::out::Out;
use crate::{Failure, front, look, paths, sys, view};

/// jq's `//`.
fn given<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get(name).filter(|value| !matches!(value, Value::Null | Value::Bool(false)))
}

/// A field as jq prints it inside text.
fn field(value: &Value, name: &str) -> String {
    value.get(name).map_or_else(|| "null".to_string(), text)
}

fn or_empty(value: &Value, name: &str) -> String {
    given(value, name).map(text).unwrap_or_default()
}

fn rows<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn strings(value: &Value, name: &str) -> Vec<String> {
    rows(value, name).iter().map(text).collect()
}

fn width() -> usize {
    view::dimensions().1
}

const DECISIONS_NONE: &str = "no decisions recorded";

/// Open questions first, then each requirement's decisions with where to undo it.
pub fn decisions(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let file = project.state.join("decisions.jsonl");
    let want = args.first().map_or("", String::as_str);
    let backlog = project.state.join("backlog.json");
    let backlog: Value = if backlog.exists() { model::read(&backlog)? } else { json!({ "items": [] }) };
    let has_decisions = file.metadata().is_ok_and(|about| about.len() > 0);
    if !has_decisions && !rows(&backlog, "items").iter().any(|item| field(item, "status") == "PARKED") {
        out.say(DECISIONS_NONE);
        return Ok(ExitCode::SUCCESS);
    }
    let all: Vec<Value> = if has_decisions { model::read_lines(&file)? } else { Vec::new() };
    for line in decision_lines(&all, rows(&backlog, "items"), want) {
        out.raw(format!("{line}\n"));
    }
    Ok(ExitCode::SUCCESS)
}

fn when(record: &Value) -> String {
    let at = record.get("at").and_then(Value::as_f64).unwrap_or(0.0);
    let time = sys::calendar(at.floor() as i64, None);
    time.map_or(String::new(), |t| format!("{:02}-{:02} {:02}:{:02}", t.month, t.day, t.hour, t.minute))
}

/// jq's `group_by`: groups in the order of the key, null first, each in the order of the file.
fn grouped<'a>(all: impl Iterator<Item = &'a Value>, key: &str) -> Vec<Vec<&'a Value>> {
    let mut groups: BTreeMap<Option<String>, Vec<&Value>> = BTreeMap::new();
    for record in all {
        groups.entry(record.get(key).filter(|v| !v.is_null()).map(text)).or_default().push(record);
    }
    groups.into_values().collect()
}

fn decision_lines(all: &[Value], items: &[Value], want: &str) -> Vec<String> {
    let limit = |d: &Value| {
        let limit = field(d, "limit");
        if limit == "none" { String::new() } else { format!("  [limit: {limit}]") }
    };
    let detail = |d: &Value| given(d, "file").map_or(String::new(), |file| format!("\n    detail: {}", text(file)));
    let waits = |d: &&Value| ["ASK", "PARK"].iter().any(|start| field(d, "decision").starts_with(start));
    let open: Vec<&Value> = grouped(all.iter(), "id").iter().filter_map(|group| group.last().copied()).filter(waits).collect();
    let mut lines = Vec::new();
    let parked: Vec<&Value> = items.iter().filter(|item| field(item, "status") == "PARKED").collect();
    let is_shown = want.is_empty() || want == "open";
    if is_shown && !(open.is_empty() && parked.is_empty()) {
        lines.push("WAITING FOR YOU".to_string());
    }
    if is_shown && !open.is_empty() {
        for d in &open {
            lines.push(format!(
                "  {}  ({})  {}\n    {}\n    -> {}{}\n    why: {}{}",
                field(d, "id"), field(d, "req"), when(d), field(d, "question"), field(d, "decision"), limit(d), field(d, "why"), detail(d)
            ));
        }
        lines.push("  answer one with: lbo.sh decide --by person <id> \"<question>\" \"<answer>\" \"<why>\"".to_string());
    }
    if is_shown && !parked.is_empty() {
        // Also one for which the session recorded no question: nothing that waits for the person is missing here.
        for item in &parked {
            let (id, reason) = (field(item, "id"), item.pointer("/parked/reason").map_or_else(String::new, text));
            let reason = if reason.trim().is_empty() { "no reason was recorded".to_string() } else { reason };
            lines.push(format!("  {id}  (parked)  {}\n    why: {}", or_empty(item, "title"), reason.replace('\n', "\n    ")));
        }
        lines.push("  take one up again, once what it waited for is there: lbo.sh backlog requeue <id>".to_string());
    }
    if want != "open" {
        let wanted = all.iter().filter(|d| want.is_empty() || d.get("req").and_then(Value::as_str) == Some(want));
        for group in grouped(wanted, "req") {
            let req = group.first().and_then(|d| d.get("req"));
            let item = items.iter().find(|item| item.get("id") == req && req.is_some());
            let req = req.map_or_else(|| "null".to_string(), text);
            let shown = if req.is_empty() { "(no requirement)" } else { &req };
            let (title, status) = item.map_or_else(Default::default, |item| (or_empty(item, "title"), or_empty(item, "status")));
            let checkpoint = if item.and_then(|item| given(item, "checkpoint")).is_some() {
                format!("  checkpoint lbo/{req}, undo: lbo.sh rollback {req}")
            } else {
                String::new()
            };
            lines.push(String::new());
            lines.push(format!("{shown}  {title}  {status}{checkpoint}"));
            for d in group {
                let by = field(d, "by");
                let mut who = if by == "person" { "person".to_string() } else { format!("in your name, by {by}") };
                if let Some(judge) = given(d, "judge").filter(|_| by == "judge") {
                    who = format!("{who} ({})", text(judge));
                }
                lines.push(format!(
                    "  {}  {who}  {}\n    Q: {}\n    -> {}{}\n    why: {}{}",
                    when(d), field(d, "id"), field(d, "question"), field(d, "decision"), limit(d), field(d, "why"), detail(d)
                ));
            }
        }
    }
    if lines.is_empty() {
        lines.push(match want {
            "open" => "no decisions wait for you".to_string(),
            "" => DECISIONS_NONE.to_string(),
            id => format!("no decisions recorded for {id}"),
        });
    }
    lines
}

/// What a set of files, or a draft, touches: requirements sharing files, features on them, rules in force.
pub fn impact(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let die = |message: &str| Failure::new(1, message);
    let files: Vec<String> = if args.first().is_some_and(|word| word == "--files") {
        let given = args.get(1..).unwrap_or_default();
        if given.join(" ").is_empty() {
            return Err(die("usage: lbo.sh impact --files <file>..."));
        }
        given.iter().flat_map(|word| word.split('\n')).map(String::from).collect()
    } else {
        let id = args.first().filter(|id| !id.is_empty()).ok_or_else(|| die("usage: lbo.sh impact <draft-id>  |  lbo.sh impact --files <file>..."))?;
        let draft = project.state.join("drafts").join(format!("{id}.json"));
        if !draft.is_file() {
            return Err(die(&format!("no draft {}", draft.display())));
        }
        let draft: Value = model::read(&draft)?;
        draft.get("item").map_or_else(Vec::new, |item| strings(item, "writes"))
    };
    let shared = |sets: Vec<Vec<String>>| paths::pairs(&files, &sets);
    let backlog: Value = model::read(&ctx.backlog_file(&project.state))?;
    let items = rows(&backlog, "items");
    let hit = shared(items.iter().map(|item| strings(item, "writes")).collect());
    out.say("requirements sharing files:");
    for (item, pairs) in items.iter().zip(hit) {
        let names: BTreeSet<String> = pairs.iter().map(|[theirs, ours]| if theirs == ours { theirs.clone() } else { format!("{theirs} ~ {ours}") }).collect();
        if !names.is_empty() {
            let names: Vec<String> = names.into_iter().collect();
            out.raw(format!("  {} ({}) {}: {}\n", field(item, "id"), field(item, "status"), field(item, "title"), names.join(", ")));
        }
    }
    let map = project.state.join("map.json");
    if map.is_file() {
        let map: Value = model::read(&map)?;
        let features = rows(&map, "features");
        let hit = shared(features.iter().map(|feature| strings(feature, "modules")).collect());
        out.say("features on those files:");
        for (feature, _) in features.iter().zip(hit).filter(|(_, pairs)| !pairs.is_empty()) {
            out.raw(format!(
                "  {} {} ({}) reqs: {}\n",
                field(feature, "id"), field(feature, "name"), field(feature, "status"), strings(feature, "reqs").join(",")
            ));
        }
        out.say("rules in force (every requirement must respect these):");
        for rule in rows(&map, "nfr") {
            out.raw(format!("  {} {}: {} [{}]\n", field(rule, "id"), field(rule, "kind"), field(rule, "rule"), strings(rule, "reqs").join(",")));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The checkout's state folder, without making it.
fn looked_at(ctx: &Ctx) -> Result<Project, Failure> {
    let root = ctx.root()?;
    let state = ctx.project_path(&root);
    Ok(Project { root, state })
}

/// Breaks text at blanks to fit the terminal, indented by `indent` from the second line on.
fn wrap(text: &str, width: usize, indent: usize) -> String {
    if width == 0 || width.saturating_sub(indent) < 30 {
        return text.to_string();
    }
    // As jq splits at runs of blanks: a blank at either end leaves an empty word there.
    let pieces: Vec<&str> = text.split(char::is_whitespace).collect();
    let end = pieces.len() - 1;
    let words = pieces.iter().enumerate().filter(|(at, word)| !word.is_empty() || *at == 0 || *at == end);
    let mut lines: Vec<String> = vec![String::new()];
    for (_, word) in words {
        let Some(last) = lines.last_mut() else { break };
        if last.is_empty() {
            *last = word.to_string();
        } else if last.chars().count() + 1 + word.chars().count() <= width - indent {
            last.push(' ');
            last.push_str(word);
        } else {
            lines.push(word.to_string());
        }
    }
    lines.join(&format!("\n{}", " ".repeat(indent)))
}

pub fn map(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = looked_at(ctx)?;
    let usage = || Failure::new(1, "usage: lbo.sh map [refresh]");
    let first = args.first().map_or("", String::as_str);
    if !matches!(first, "" | "refresh") || args.len() > 1 {
        return Err(usage());
    }
    if !project.state.join("map.json").is_file() {
        return Err(Failure::new(1, "no map yet. In the agent: /lbo audit. In the terminal: lbo.sh map-seed"));
    }
    let mut said = String::new();
    if first == "refresh" {
        let result = front::internal(ctx, &project, "map-refresh", &[], &[], &mut said);
        out.text(&said);
        return result;
    }
    let width = width();
    let _ = front::internal(ctx, &project, "map-preview", &[], &[], &mut said)?;
    let preview: Value = model::parse(said.as_bytes(), "the map")?;
    let look::Look { bold: b, dim: d, yellow: y, green: g, off: z, .. } = look::look();
    let map = preview.get("map").cloned().unwrap_or_default();
    let rules = rows(&map, "nfr");
    let mut lines = vec![format!(
        "{b}Map{z}    {} objectives, {} features, {} rules",
        rows(&map, "objectives").len(), rows(&map, "features").len(), rules.len()
    )];
    let goal = or_empty(&map, "goal");
    let goal = if goal.is_empty() { format!("{d}not written yet{z}") } else { wrap(&goal, width, 7) };
    lines.push(format!("{b}Goal{z}   {goal}"));
    lines.push(String::new());
    if !rules.is_empty() {
        lines.push(format!("{b}Rules that always hold{z}"));
        for rule in rules {
            lines.push(format!("  {}  {d}{}{z}  {}", field(rule, "id"), or_empty(rule, "kind"), wrap(&field(rule, "rule"), width, 7)));
        }
        lines.push(String::new());
    }
    let (differences, warnings) = (strings(&preview, "said"), strings(&preview, "warnings"));
    if differences.is_empty() && warnings.is_empty() {
        lines.push(format!("{g}It agrees with the backlog.{z}"));
    } else {
        lines.push(format!("{y}Review the map against the backlog:{z}"));
        lines.extend(differences.iter().chain(&warnings).map(|line| format!("  {line}")));
        if !differences.is_empty() {
            lines.push("  settle automatic differences: lbo.sh map refresh".to_string());
        }
    }
    for line in lines {
        out.text(format!("{line}\n"));
    }
    let draft = project.state.join("drafts/map.json");
    if draft.is_file() {
        out.say(format!("A draft waits for your yes: {}   (install it: lbo.sh map-set)", draft.display()));
    }
    out.say("");
    out.say("objectives and what serves them: lbo.sh coverage");
    out.say("other objectives, or a new map from a document: in the agent, /lbo map <objectives or file>");
    Ok(ExitCode::SUCCESS)
}

/// Each top-level objective with the features and requirements that serve it.
pub fn coverage(ctx: &Ctx, out: &mut Out) -> Result<ExitCode, Failure> {
    let project = looked_at(ctx)?;
    let map = project.state.join("map.json");
    if !map.is_file() {
        return Err(Failure::new(1, "no map yet; run: lbo.sh map-seed"));
    }
    let width = width();
    let map: Value = model::read(&map)?;
    let backlog: Value = model::read(&ctx.backlog_file(&project.state))?;
    for line in coverage_lines(&map, rows(&backlog, "items"), width, &look::look()) {
        out.raw(format!("{line}\n"));
    }
    Ok(ExitCode::SUCCESS)
}

/// A requirement or a feature: one row.
struct Served {
    id: String,
    name: String,
    state: String,
}

struct Feature {
    own: Served,
    requirements: Vec<Served>,
    objectives: Vec<String>,
}

fn word(status: &str) -> String {
    let known = match status {
        "DONE" => "done",
        "ACTIVE" => "working",
        "PENDING" => "waiting",
        "PARTIAL" => "partial",
        "PARKED" => "parked",
        "NEEDS_UPDATE" => "update",
        "ROLLED_BACK" => "undone",
        "REPLACED" => "replaced",
        "REMOVED" => "removed",
        other => return other.to_ascii_lowercase(),
    };
    known.to_string()
}

fn gone(state: &str) -> bool {
    matches!(state, "replaced" | "removed")
}

fn served(feature: &Value, items: &BTreeMap<String, &Value>) -> Feature {
    let own = given(feature, "status").map_or_else(|| "planned".to_string(), text);
    let requirements: Vec<Served> = strings(feature, "reqs").into_iter().map(|id| {
        let item = items.get(&id);
        let name = item.and_then(|item| given(item, "title")).map_or_else(|| "(not in the backlog)".to_string(), text);
        let state = item.map_or_else(|| "missing".to_string(), |item| word(&given(item, "status").map_or_else(|| "PENDING".to_string(), text)));
        Served { id, name, state }
    }).collect();
    let live: Vec<&str> = requirements.iter().map(|r| r.state.as_str()).filter(|state| !gone(state)).collect();
    let state = if gone(&own) {
        own
    } else if live.is_empty() {
        if own == "implemented" { "done" } else { "no req" }.to_string()
    } else if live.iter().all(|state| Some(state) == live.first()) {
        live.first().copied().unwrap_or_default().to_string()
    } else if live.contains(&"done") {
        "partial".to_string()
    } else {
        live.iter().find(|state| **state != "waiting").copied().unwrap_or_default().to_string()
    };
    let own = Served { id: field(feature, "id"), name: or_empty(feature, "name"), state };
    Feature { own, requirements, objectives: strings(feature, "objectives") }
}

fn coverage_lines(map: &Value, items: &[Value], width: usize, look: &look::Look) -> Vec<String> {
    let look::Look { bold: b, dim: d, green: g, yellow: y, red: r, off: z, .. } = *look;
    let items: BTreeMap<String, &Value> = items.iter().map(|item| (field(item, "id"), item)).collect();
    let features: Vec<Feature> = rows(map, "features").iter().map(|feature| served(feature, &items)).collect();
    let longest = features.iter().flat_map(|f| std::iter::once(&f.own).chain(&f.requirements)).map(|row| row.id.chars().count()).max().unwrap_or(0);
    let pad = |text: &str, to: usize| format!("{text}{}", " ".repeat(to.saturating_sub(text.chars().count())));
    let fit = |text: &str, taken: usize| {
        if width > 0 && width > taken + 10 && text.chars().count() > width - taken {
            format!("{}…", text.chars().take(width - taken - 1).collect::<String>())
        } else {
            text.to_string()
        }
    };
    let row = |indent: &str, id: &str, served: &Served| {
        let (colour, mark) = match served.state.as_str() {
            "done" => (g, "✓"),
            state if gone(state) => (d, "-"),
            "waiting" => ("", "○"),
            "working" | "partial" => (y, "◐"),
            _ => (r, "!"),
        };
        let id = pad(id, longest + 4 - indent.len());
        format!("{indent}{colour}{mark} {}{z}  {id}  {}", pad(&served.state, 8), fit(&served.name, longest + 18))
    };
    let rows_of = |feature: &Feature, lines: &mut Vec<String>| match feature.requirements.as_slice() {
        [one] => lines.push(row("    ", &one.id, &feature.own)),
        many => {
            lines.push(row("    ", &feature.own.id, &feature.own));
            lines.extend(many.iter().map(|requirement| row("      ", &requirement.id, requirement)));
        }
    };
    let mut lines = Vec::new();
    let objectives = rows(map, "objectives");
    if objectives.is_empty() {
        lines.push("no objectives in the map yet; record them in the agent: /lbo map <objectives>   (Codex: $lbo map ...)".to_string());
    } else {
        let (mut finished, mut left, mut without) = (0, 0, 0);
        for objective in objectives {
            let id = field(objective, "id");
            let mine: Vec<&Feature> = features.iter().filter(|f| f.objectives.contains(&id)).collect();
            let total = mine.iter().filter(|f| !gone(&f.own.state)).count();
            let done = mine.iter().filter(|f| f.own.state == "done").count();
            finished += usize::from(total > 0 && done == total);
            left += usize::from(total > 0 && done < total);
            without += usize::from(total == 0);
            let status = given(objective, "status").map_or_else(|| "active".to_string(), text);
            let retired = if status == "active" || status.is_empty() { String::new() } else { format!("  ({status})") };
            lines.push(format!("{b}{id}  {}{z}{retired}", fit(&or_empty(objective, "name"), id.chars().count() + 2)));
            if mine.is_empty() {
                lines.push(format!("    {r}! no feature serves this objective yet{z}"));
            } else {
                let filled = (done * 10).checked_div(total).unwrap_or(0);
                let bar = format!("{g}{}{z}{d}{}{z}", "█".repeat(filled), "░".repeat(10usize.saturating_sub(filled)));
                lines.push(format!("    {bar}  {done} of {total} done"));
                for feature in mine {
                    rows_of(feature, &mut lines);
                }
            }
            lines.push(String::new());
        }
        lines.push(format!("{b}Objectives{z}  {finished} of {} done, {left} with work left, {without} with no feature", objectives.len()));
    }
    let loose: Vec<&Feature> = features.iter().filter(|f| f.objectives.is_empty()).collect();
    if !loose.is_empty() {
        lines.push(String::new());
        lines.push(format!("{b}Features that serve no objective{z}"));
        for feature in loose {
            rows_of(feature, &mut lines);
        }
    }
    if features.iter().any(|f| f.own.state == "no req") {
        lines.push(String::new());
        lines.push("no req: planned, and no requirement builds it yet".to_string());
    }
    if features.iter().any(|f| f.requirements.iter().any(|req| req.state == "missing")) {
        lines.push("missing: the map names a requirement that is not in the backlog".to_string());
    }
    lines
}
