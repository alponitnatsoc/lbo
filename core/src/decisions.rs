//! Decisions taken without the person, and their own answers, one line each in decisions.jsonl.

use std::fmt::Write;

use serde_json::Map;

use crate::Failure;
use crate::args::{Args, file_text};
use crate::folders::{Folders, git};
use crate::model::{Board, Decision, number};
use crate::store::{Change, Store};
use crate::time::Seconds;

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
    store.save(Change::default().append(folders.decisions(), &[entry])?)?;
    let _ = writeln!(out, "decision {id}: {decision}");
    Ok(())
}

fn entry(folders: &Folders, board: &Board, id: &str, now: Seconds) -> Decision {
    let req = board.active().unwrap_or_default();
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
pub fn from_decider(folders: &Folders, board: &Board, id: &str, now: Seconds, out: &mut String) -> Result<Decision, Failure> {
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
        !(line.starts_with("Decision:") || line.starts_with("Limit:") || line.starts_with('#'))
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
    Ok(entry)
}
