//! `lbo ask <id> [role]`: in a session of an unattended loop, lbo-loop itself starts the Decider, or the reviewer that the
//! requirement needs, and records the answer. The session only brings the question; what it writes itself is no answer.

use std::fs;
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::context::Ctx;
use crate::folders::{Folders, is_plain_name};
use crate::landing::{Repo, field, strings};
use crate::model::Board;
use crate::out::Out;
use crate::store::{Change, Store};
use crate::trust::review_of;
use crate::{Failure, desk, front, looks};

const USAGE: &str = "usage: lbo.sh ask <id> [decider | security | performance | architect]";

/// The roles whose word decides something. In an unattended loop lbo-loop starts them.
pub fn is_judge(role: &str, id: &str, requirement: &str) -> bool {
    role == "decider" || review_of(role, id, requirement).is_some()
}

/// Refuses what would make a session its own judge.
pub fn refuse_own(ctx: &Ctx, args: &[String]) -> Result<(), Failure> {
    let [id, role, ..] = args else { return Ok(()) };
    if desk::served().is_none() {
        return Ok(());
    }
    let repo = Repo::new(ctx, &ctx.project()?)?;
    if !is_judge(role, id, &repo.fid) {
        return Ok(());
    }
    let first = if role == "decider" { format!("write the question and its evidence to findings/ask-{id}.md, then: ") } else { String::new() };
    Err(Failure::new(1, format!("in an unattended loop lbo-loop starts the {role} itself, so that no session answers its own question: {first}lbo.sh ask {id} {role}")))
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let (id, role) = match args {
        [id] => (id.as_str(), "decider"),
        [id, role] => (id.as_str(), role.as_str()),
        _ => return Err(Failure::new(1, USAGE)),
    };
    if desk::served().is_none() {
        return Err(Failure::new(1, format!("only a session of lbo-loop --unattended asks this way. Here: lbo.sh brief {id} {role}, lbo.sh start {id} {role}, dispatch, lbo.sh finish {id} {role} DONE")));
    }
    let project = ctx.project()?;
    let repo = Repo::new(ctx, &project)?;
    if !is_plain_name(id) || !is_judge(role, id, &repo.fid) {
        return Err(Failure::new(1, format!("{USAGE}; a review is of the active requirement ({})", if repo.fid.is_empty() { "none" } else { &repo.fid })));
    }
    let folders = Folders { home: ctx.home.clone(), ..looks::folders_of(&project.state, &project.root) };
    let question = fs::read_to_string(folders.finding(&format!("ask-{id}.md"))).unwrap_or_default();
    if role == "decider" && question.trim().is_empty() {
        return Err(Failure::new(1, format!("write the question, its options and the evidence to {} first", folders.finding(&format!("ask-{id}.md")).display())));
    }
    let tip = repo.rev(&format!("refs/heads/{}^{{commit}}", repo.integration())).unwrap_or_default();
    let checks = repo.board().get("feature").map(|feature| strings(feature, "checks")).unwrap_or_default();
    let answer = desk::ask(&project.state, "ask", &json!({"id": id, "role": role, "req": repo.fid, "tip": tip, "question": question, "checks": checks}))?;
    if answer.code != 0 {
        return Err(Failure::new(1, answer.said));
    }
    keep(&folders, &answer.more)?;
    out.say(answer.said);
    Ok(ExitCode::SUCCESS)
}

/// The same answer in the session's own records, for the steps that read it there. It proves nothing: lbo-loop has its own.
pub fn keep(folders: &Folders, more: &Value) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let mut change = Change::default();
    let file = Some(field(more, "file")).filter(|file| is_plain_name(file)).map(|file| folders.finding(file));
    if let Some(file) = &file {
        change = change.text(file.clone(), field(more, "text").to_string());
    }
    let entries = more.get("decisions").and_then(Value::as_array).cloned().unwrap_or_default();
    if !entries.is_empty() {
        change = change.append(folders.decisions(), &entries)?;
    }
    if let (Some(review), Some(file)) = (Some(field(more, "review")).filter(|review| !review.is_empty()), &file) {
        let mut board = Board::read(folders)?;
        let mut reviews = board.feature.other.get("reviews").and_then(Value::as_object).cloned().unwrap_or_default();
        reviews.insert(review.to_string(), json!({"verdict": field(more, "verdict"), "tip": field(more, "tip"), "file": file.display().to_string()}));
        board.feature.other.insert("reviews".to_string(), Value::Object(reviews));
        change = change.json(folders.board(), &board)?;
    }
    store.save(change)
}

/// `accept <id> --delegated "<why>"` in an unattended loop: lbo-loop asks the Decider about the draft and accepts it in its
/// own backlog first. Without that the requirement could never land.
pub fn accept_first(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<(), Failure> {
    let ([id, flag, why], Some(_)) = (args, desk::served()) else { return Ok(()) };
    if flag != "--delegated" || !is_plain_name(id) {
        return Ok(());
    }
    let project = ctx.project()?;
    let folders = Folders { home: ctx.home.clone(), ..looks::folders_of(&project.state, &project.root) };
    let draft = fs::read_to_string(folders.draft(&format!("{id}.json"))).map_err(|_| Failure::new(1, format!("draft {} is missing", folders.draft(&format!("{id}.json")).display())))?;
    let text = fs::read_to_string(folders.requirement(id)).unwrap_or_default();
    let answer = desk::ask(&project.state, "accept", &json!({"id": id, "why": why, "draft": draft, "text": text}))?;
    if answer.code != 0 {
        return Err(Failure::new(1, answer.said));
    }
    keep(&folders, &answer.more)?;
    out.say(answer.said);
    Ok(())
}

/// Sets the active requirement aside when lbo-loop said so, and gives its reason as the refusal.
pub fn set_aside(ctx: &Ctx, answer: &desk::Answer, out: &mut Out) -> Result<(), Failure> {
    if let Some(reason) = answer.more.get("park").and_then(Value::as_str) {
        let _ = front::call(ctx, "park", &[reason], out)?;
    }
    Ok(())
}
