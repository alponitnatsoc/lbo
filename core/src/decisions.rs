//! Decisions taken without the person, and their own answers, one line each in decisions.jsonl.

use std::fmt::Write;

use serde_json::{Map, Value, json};

use crate::cmd::LOW_RISK;
use crate::{Failure, looks};
use crate::args::{Args, file_text};
use crate::folders::Folders;
use crate::git::read as git;
use crate::model::{self, Backlog, Board, Decision, ItemStatus, number};
use crate::store::{Change, Store};
use crate::time::Seconds;

/// All records, the oldest first.
pub fn all(folders: &Folders) -> Result<Vec<Decision>, Failure> {
    if folders.decisions().is_file() { model::read_lines(&folders.decisions()) } else { Ok(Vec::new()) }
}

pub fn latest<'a>(decisions: &'a [Decision], id: &str) -> Option<&'a Decision> {
    decisions.iter().rev().find(|decision| decision.id.as_deref() == Some(id))
}

/// Questions about this requirement (`<id>` or `<id>-<point>`) that only the person can answer, and that are still open.
pub fn open_questions(decisions: &[Decision], requirement: &str) -> Vec<String> {
    let ids = decisions.iter().filter_map(|decision| decision.id.as_deref());
    let own = ids.filter(|id| id.strip_prefix(requirement).is_some_and(|rest| rest.is_empty() || rest.starts_with('-')));
    let mut open: Vec<String> = own.filter(|id| latest(decisions, id).is_some_and(Decision::waits_for_person)).map(String::from).collect();
    open.sort();
    open.dedup();
    open
}

/// Whether the last word on this id is the person's, and no yes.
pub fn is_declined(decisions: &[Decision], id: &str) -> bool {
    latest(decisions, id).is_some_and(|last| last.is_by_person() && !last.is_yes() && !last.waits_for_person())
}

/// The acceptance line that `<item>-line-<n>` names: a yes belongs to its text, because lines can move.
fn line_named(backlog: &Backlog, id: &str) -> Option<String> {
    backlog.items.iter().find_map(|item| {
        let at: usize = id.strip_prefix(item.id.as_str())?.strip_prefix("-line-")?.parse().ok()?;
        let missing = item.missing.iter().find(|missing| missing.id == id).map(|missing| missing.text.clone());
        missing.or_else(|| Some(item.accept_lines().get(at.checked_sub(1)?)?.text.clone()))
    })
}

/// What nobody may approve for their own work: a failed check, a changed test, a check that never failed on the old code, a
/// review that did not pass, and what cannot be taken back.
const NOT_FOR_ONESELF: [&str; 6] = ["-checks", "-testdiff", "-red", "-review", "-risk", "-fits"];
/// Where a Decider's yes does not count either.
const ONLY_THE_PERSON: [&str; 4] = ["-checks", "-red", "-risk", "-fits"];

/// A yes of somebody other than the one who did the work: the person, or a Decider or a second model that ran (their
/// answers come from their files). A typed `--by decider` is the orchestrator's own word.
pub fn is_separate(yes: &Decision) -> bool {
    yes.is_by_person() || (matches!(yes.by.as_deref(), Some("decider" | "judge")) && yes.file.is_some())
}

/// The review findings that a yes to `<id>-review` is said to: each open review with a checksum of its file. It covers
/// those and no finding that comes later.
pub fn seen_findings(board: &Board) -> Value {
    let reviews = board.feature.other.get("reviews").and_then(Value::as_object).cloned().unwrap_or_default();
    let seen: Map<String, Value> = reviews
        .iter()
        .filter(|(_, review)| review.get("verdict").and_then(Value::as_str) != Some("pass"))
        .filter_map(|(name, review)| {
            // What can't be read was not seen.
            let text = std::fs::read(review.get("file").and_then(Value::as_str).unwrap_or_default()).ok().filter(|text| !text.is_empty())?;
            Some((name.clone(), Value::from(crate::context::cksum(&text))))
        })
        .collect();
    Value::Object(seen)
}

/// In an unattended session nobody is there to say yes: what waits for the person is not answered in their place, and what
/// they have answered is not decided again.
fn refuse_in_their_place(folders: &Folders, args: &Args, entry: &Decision) -> Result<(), Failure> {
    if args.option("unattended").is_none() {
        return Ok(());
    }
    let id = entry.id.as_deref().unwrap_or_default();
    let by = entry.by.as_deref().unwrap_or_default();
    if !["orchestrator", "decider"].contains(&by) {
        return Err(Failure::new(1, format!(
            "this session is unattended, so it cannot record a yes as --by {by}. A decision you may take: without --by, with its reason. \
             What only the person can decide: lbo.sh decide {id} \"<question>\" \"ASK: <question>\" \"<why>\", set it aside and go on with other work{}", args.way_out()
        )));
    }
    let decisions = all(folders)?;
    if entry.is_yes() && let Some((fid, what)) = looks::judged(id) {
        if let Some(why) = looks::reserved(&folders.project, fid, what) {
            return Err(Failure::new(1, format!(
                "{id} is the person's own yes: {why}. lbo.sh decide {id} \"<question>\" \"ASK: <question>\" \"<why>\", then lbo.sh park \"waits for the person: {id}\", and go on with other work{}", args.way_out()
            )));
        }
        if looks::is_settled(&decisions, id) {
            return Err(Failure::new(1, format!("two models disagreed about {id} twice, so the safer option holds: no approval. Undo that part (one task), or lbo.sh park \"<reason>\"{}", args.way_out())));
        }
    }
    let Some(last) = latest(&decisions, id) else { return Ok(()) };
    if last.waits_for_person() && !entry.waits_for_person() {
        return Err(Failure::new(1, format!("{id} waits for the person's own answer (lbo.sh decisions open); an unattended session cannot give it{}", args.way_out())));
    }
    if last.is_by_person() && !entry.decision.starts_with("ASK") {
        return Err(Failure::new(1, format!(
            "the person has answered {id}: \"{}\". An unattended session goes by that; it can only ask again: lbo.sh decide {id} \"<question>\" \"ASK: <question>\" \"<why>\"{}",
            last.decision, args.way_out()
        )));
    }
    Ok(())
}

/// An unattended session does not approve its own work, whoever it names.
fn refuse_for_oneself(args: &Args, entry: &Decision) -> Result<(), Failure> {
    let id = entry.id.as_deref().unwrap_or_default();
    if args.option("unattended").is_none() || !entry.is_yes() || is_separate(entry) || !NOT_FOR_ONESELF.iter().any(|end| id.ends_with(end)) {
        return Ok(());
    }
    let way = if id.ends_with("-checks") {
        "Nobody but the person can approve a failed check: fix it (Diagnostician, then a fix task), or: lbo.sh park \"<reason>\"".to_string()
    } else if ONLY_THE_PERSON.iter().any(|end| id.ends_with(end)) {
        "Only the person's own yes counts here: lbo.sh park \"<reason>\", and go on with other work".to_string()
    } else if crate::desk::served().is_some() {
        format!("Ask the Decider: write findings/ask-{id}.md, then lbo.sh ask {id}. lbo-loop starts it, and records its answer")
    } else {
        format!("Ask the Decider: write findings/ask-{id}.md, then lbo.sh brief {id} decider, lbo.sh start {id} decider, dispatch, lbo.sh finish {id} decider DONE, which records its answer")
    };
    Err(Failure::new(1, format!("the session that did the work cannot approve {id} itself. {way}{}", args.way_out())))
}

pub fn decide(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let (id, question, decision, why, limit) = match words.as_slice() {
        [id, question, decision, why] => (id, question, decision, why, &"none"),
        [id, question, decision, why, limit] => (id, question, decision, why, limit),
        _ => return Err(Failure::new(1, "usage: lbo.sh decide [--by who] <id> \"<question>\" \"<decision, or ASK: question for the person>\" \"<why>\" [limit]")),
    };
    if [id, question, decision, why].iter().any(|word| word.is_empty()) {
        return Err(Failure::new(1, "decide: the id, the question, the decision and the reason cannot be empty"));
    }
    let store = Store::open(folders)?;
    let board = Board::read(folders)?;
    let mut entry = entry(folders, &board, id, Seconds::now());
    entry.by = Some(args.option("by").unwrap_or("orchestrator").to_string());
    entry.question = Some(question.to_string());
    entry.decision = decision.to_string();
    entry.why = Some(why.to_string());
    entry.limit = Some(if limit.is_empty() { "none" } else { limit }.to_string());
    if id.ends_with("-review") && entry.is_yes() {
        entry.other.insert("findings".to_string(), seen_findings(&board));
    }
    refuse_in_their_place(folders, args, &entry)?;
    refuse_for_oneself(args, &entry)?;
    if let Some(check) = args.option("check").filter(|_| entry.is_yes()) {
        entry.other.insert("check".to_string(), Value::String(check.to_string()));
    }
    let mut change = Change::default();
    let mut settled = String::new();
    let backlog = Backlog::read(folders)?;
    if let Some(line) = backlog.as_ref().and_then(|backlog| line_named(backlog, id)) {
        if entry.is_by_person() && entry.is_yes() {
            let _ = writeln!(settled, "  confirms: {line}");
        }
        entry.other.insert("line".to_string(), Value::String(line));
    }
    if let Some(line) = backlog.as_ref().and_then(|backlog| backlog.items.iter().find_map(|item| {
        let at: usize = id.strip_prefix(item.id.as_str())?.strip_prefix("-line-")?.parse().ok()?;
        item.accept_lines().into_iter().nth(at.checked_sub(1)?)
    })) {
        entry.other.insert("criterion".to_string(), json!(line));
    }
    let needs_a_yes = ["-accept", "-files", "-checks", "-testdiff", "-red", "-review", "-risk"].iter().any(|end| id.ends_with(end)) || entry.other.contains_key("line");
    if entry.is_by_person() && !entry.is_yes() && !entry.waits_for_person() && needs_a_yes {
        settled.push_str("  counts as a no: a yes begins with APPROVE\n");
    }
    if entry.is_by_person() && entry.is_yes() && let Some(mut backlog) = backlog {
        let waits = |item: &&mut model::Item| item.status == Some(ItemStatus::Partial) && item.missing.iter().any(|missing| missing.id == *id && missing.deferred.is_none());
        if let Some(item) = backlog.items.iter_mut().find(waits) {
            item.missing.retain(|missing| missing.id != *id);
            if item.missing.is_empty() {
                item.status = Some(ItemStatus::Done);
                let id = item.id.clone();
                let _ = writeln!(settled, "{id} is DONE: nothing is missing any more");
                if let Some(other) = backlog.complete_predecessor(&id) {
                    let _ = writeln!(settled, "{other} is DONE now: {id} completes it");
                }
            } else {
                let _ = writeln!(settled, "{} stays PARTIAL: {} more missing", item.id, item.missing.len());
            }
            change = change.json(folders.backlog(), &backlog)?;
        }
    }
    let delegated = entry.is_yes() && !entry.is_by_person();
    store.save(change.append(folders.decisions(), &[entry])?)?;
    let _ = writeln!(out, "decision {id}: {decision}{}", if delegated { "  (in the person's name, not their own yes)" } else { "" });
    out.push_str(&settled);
    Ok(())
}

/// The requirement that the id of a decision names, as `R08` in `R08-accept`: it may be set aside, or only be a request yet,
/// while another one is being built. None when it names none (`q1`, `T1-retry`).
fn requirement_in(folders: &Folders, id: &str) -> Option<String> {
    let backlog = Backlog::read(folders).ok().flatten().unwrap_or_default();
    let drafts = std::fs::read_dir(folders.draft("")).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
    let requests = drafts.filter_map(|name| name.strip_suffix(".request.md").or_else(|| name.strip_suffix(".json")).map(String::from));
    let known: Vec<String> = backlog.items.iter().map(|item| item.id.clone()).chain(requests).collect();
    let is_named = |name: &&String| !name.is_empty() && id.strip_prefix(name.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
    if let Some(longest) = known.iter().filter(is_named).max_by_key(|name| name.len()) {
        return Some(longest.clone());
    }
    // These are about nothing but a requirement, also one that lbo does not know yet.
    if let Some(name) = ["-accept", "-fits"].iter().find_map(|end| id.strip_suffix(end)).filter(|name| !name.is_empty()) {
        return Some(name.to_string());
    }
    // `R08-price`, in a project whose requirements are called R01, R02, ...
    let letters = |name: &str| {
        let letters = name.trim_end_matches(|c: char| c.is_ascii_digit());
        (!letters.is_empty() && letters.len() < name.len() && letters.chars().all(|c| c.is_ascii_alphabetic())).then(|| letters.to_string())
    };
    let first = id.split('-').next().unwrap_or_default();
    let named = letters(first)?;
    known.iter().any(|name| letters(name).as_ref() == Some(&named)).then(|| first.to_string())
}

pub fn entry(folders: &Folders, board: &Board, id: &str, now: Seconds) -> Decision {
    let own = requirement_in(folders, id);
    let req = own.as_deref().unwrap_or(board.active().unwrap_or_default());
    let branch = format!("lbo/{req}/integration");
    Decision {
        at: Some(number(now.0.floor())),
        id: Some(id.to_string()),
        req: Some(req.to_string()),
        tip: Some(git(&folders.root, &["rev-parse", "-q", "--verify", &branch]).unwrap_or_default()),
        other: Map::new(),
        ..Decision::default()
    }
}

/// The Decider's answer, from the file it wrote: its `Decision:` and `Limit:` lines and the first line of its reasons.
pub fn from_decider(folders: &Folders, args: &Args, board: &Board, id: &str, now: Seconds, out: &mut String) -> Result<Decision, Failure> {
    let path = folders.finding(&format!("decision-{id}.md"));
    let answer = file_text(&path);
    let after = |label: &str| {
        let found = answer.lines().find_map(|line| line.strip_prefix(label));
        found.map(|rest| rest.trim_start_matches(' ').to_string()).filter(|rest| !rest.is_empty())
    };
    let decision = after("Decision:")
        .ok_or_else(|| Failure::new(1, format!("{} must begin with a Decision: line", path.display())))?;
    let limit = after("Limit:").unwrap_or("none".to_string());
    let is_reason = |line: &&str| {
        !(line.starts_with("Decision:") || line.starts_with("Limit:") || line.starts_with("If wrong:") || line.starts_with('#'))
            && !line.trim().is_empty()
            && !line.trim_end().ends_with(':')
    };
    let why = answer.lines().find(is_reason).unwrap_or_default();
    let why = why.strip_prefix(['-', '*']).map_or(why, |rest| rest.trim_start_matches(' '));
    let asked = file_text(&folders.finding(&format!("ask-{id}.md")));
    let question = asked.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let crossed = if limit == "none" { String::new() } else { format!("  (limit: {limit})") };
    let _ = writeln!(out, "decision {id}: {decision}{crossed}");
    let mut entry = entry(folders, board, id, now);
    entry.by = Some("decider".to_string());
    entry.question = Some(question.trim_start_matches('#').trim_start_matches(' ').to_string());
    entry.decision = decision;
    entry.why = Some(why.to_string());
    entry.limit = Some(limit);
    entry.file = Some(path.display().to_string());
    if let Some(wrong) = after("If wrong:") {
        entry.other.insert("if_wrong".to_string(), Value::String(wrong));
    }
    if id.ends_with("-review") {
        entry.other.insert("findings".to_string(), seen_findings(board));
    }
    if args.option("unattended").is_some() {
        entry.other.insert("provider".to_string(), Value::String(looks::provider(board))); // it may become critical later
    }
    // Without the person lbo says how much is at stake. When it was not asked, that is not little.
    let unknown = args.option("unattended").map(|_| "how much is at stake was not looked at");
    let critical = args.option("critical").or(unknown).filter(|why| *why != LOW_RISK);
    if let Some(why) = critical {
        let about = [("level", "critical".to_string()), ("risk", why.to_string())];
        entry.other.extend(about.map(|(name, value)| (name.to_string(), Value::String(value))));
    }
    refuse_in_their_place(folders, args, &entry)?;
    if looks::waits_for_look(&entry) {
        let _ = writeln!(out, "  it is critical ({}), so it does not count yet: a top model looks at it when this session ends", critical.unwrap_or_default());
    }
    Ok(entry)
}
