//! `lbo review`: what was decided in the person's name, in plain words, for them to keep or to change.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, IsTerminal};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};

use crate::args::Args;
use crate::context::Ctx;
use crate::folders::Folders;
use crate::model::{self, Backlog, Decision, Item, amount, number};
use crate::out::Out;
use crate::store::{Change, Store};
use crate::time::Seconds;
use crate::{Failure, decisions, git, intake, lock, looks, owner, paths, sys};

const USAGE: &str = "usage: lbo.sh review   |  review keep <id>|all   |  review change <id> \"<your answer>\"   |  review check";

/// Decisions in the person's name that they have not seen: the last word on each id, the riskiest first.
fn unconfirmed(folders: &Folders) -> Result<Vec<Decision>, Failure> {
    let all = decisions::all(folders)?;
    let backlog = Backlog::read(folders)?.unwrap_or_default();
    let mut last: BTreeMap<&str, &Decision> = BTreeMap::new();
    for one in &all {
        let id = one.id.as_deref().unwrap_or_default();
        // A yes that let something land stays open until the person speaks: what a model asks or says later settles nothing.
        let landed = item_of(&backlog, one).filter(|item| item.has_landed()).and_then(landed_at);
        let is_later = landed.is_some_and(|landed| amount(&one.at).is_some_and(|at| at > landed));
        if is_later && !one.is_by_person() && last.get(id).is_some_and(|old| old.is_yes() && !old.is_by_person()) {
            continue;
        }
        last.insert(id, one);
    }
    let active = model::Board::read(folders).ok().and_then(|board| board.active().map(String::from)).unwrap_or_default();
    let is_open = |one: &&Decision| {
        let id = one.id.as_deref().unwrap_or_default();
        let goes_on = looks::is_by_judge(one) && !one.is_yes() && !looks::is_settled(&all, id) && one.req.as_deref() == Some(&active);
        !one.is_by_person() && !one.waits_for_person() && !looks::waits_for_look(one) && !goes_on
    };
    let mut open: Vec<Decision> = last.into_values().filter(is_open).cloned().collect();
    open.sort_by_key(|one| (rank(one), std::cmp::Reverse(amount(&one.at).unwrap_or(0.0) as i64)));
    Ok(open)
}

fn said<'a>(one: &'a Decision, name: &str) -> &'a str {
    one.other.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn rank(one: &Decision) -> u8 {
    match (looks::is_critical(one), said(one, "risk").contains("lose data")) {
        (true, true) => 0,
        (true, false) => 1,
        _ => 2,
    }
}

/// The critical ones among them: nothing is published while there are any.
pub fn critical(state: &Path, root: &Path) -> Result<Vec<String>, Failure> {
    Ok(unconfirmed(&looks::folders_of(state, root))?.into_iter().filter(looks::is_critical).filter_map(|one| one.id).collect())
}

fn item_of<'a>(backlog: &'a Backlog, one: &Decision) -> Option<&'a Item> {
    backlog.items.iter().find(|item| Some(&item.id) == one.req.as_ref())
}

fn if_wrong(one: &Decision, item: Option<&Item>) -> String {
    let id = one.id.as_deref().unwrap_or_default();
    let what = match said(one, "if_wrong") {
        "" if looks::is_by_judge(one) && !one.is_yes() => "the change was held back although it was fine.",
        "" if id.ends_with("-testdiff") => "a test no longer guards what it did, so a mistake there could go unnoticed.",
        "" if id.ends_with("-files") => "files were changed that the requirement should have left alone.",
        "" if id.ends_with("-review") => "a problem that a reviewer found is still in the code.",
        "" if id.ends_with("-accept") => "something was built that you do not want.",
        "" => "the work that follows it has to be done again.",
        said => said,
    };
    let undo = item.filter(|item| item.has_landed() && item.checkpoint.is_some()).map_or(String::new(), |item| format!(" It can be undone: lbo.sh rollback {}", item.id));
    format!("{}.{undo}", what.trim_end_matches('.'))
}

fn landed_at(item: &Item) -> Option<f64> {
    item.checkpoint.as_ref().and_then(|point| point.get("at")).and_then(Value::as_f64)
}

/// The files that landing it changed; none when its checkpoint does not say.
fn landed_files(root: &Path, item: &Item) -> BTreeSet<String> {
    let part = |name: &str| item.checkpoint.as_ref().and_then(|point| point.get(name)).and_then(Value::as_str).unwrap_or_default();
    let changed = git::read(root, &["-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", part("before"), part("after"), "--"]);
    changed.unwrap_or_default().lines().map(String::from).collect()
}

/// Requirements that landed after this one and depend on it, or changed the same files.
fn built_on(root: &Path, backlog: &Backlog, item: &Item) -> Vec<String> {
    let at = landed_at;
    let Some(landed) = at(item) else { return Vec::new() };
    let files = landed_files(root, item);
    let mut found: Vec<String> = Vec::new();
    loop {
        let on = |other: &&Item| {
            let shares = paths::pairs(&item.writes, std::slice::from_ref(&other.writes)).iter().any(|pairs| !pairs.is_empty()) || !files.is_disjoint(&landed_files(root, other));
            other.id != item.id && !found.contains(&other.id) && other.has_landed() && at(other).is_some_and(|at| at >= landed) && (shares || other.deps.iter().any(|dep| *dep == item.id || found.contains(dep)))
        };
        let Some(next) = backlog.items.iter().find(on) else { return found };
        found.push(next.id.clone());
    }
}

/// One critical decision, with what the person needs to judge it.
fn in_full(root: &Path, one: &Decision, backlog: &Backlog) -> String {
    let id = one.id.as_deref().unwrap_or_default();
    let item = item_of(backlog, one);
    let title = item.and_then(|item| item.title.as_deref()).unwrap_or_default();
    let of = one.req.as_deref().filter(|req| !req.is_empty()).map_or(String::new(), |req| format!("   {req} {title}"));
    let mut text = format!("{id}{of}\n  Critical:  {}\n  Question:  {}\n  Chosen:    {}\n  Why:       {}\n  If wrong:  {}\n", said(one, "risk"), one.question.as_deref().unwrap_or("-"), one.decision, one.why.as_deref().unwrap_or("-"), if_wrong(one, item));
    if !said(one, "judge").is_empty() {
        let same = one.other.get("same_provider") == Some(&Value::Bool(true));
        text.push_str(&format!("  Looked at by {}{}\n", said(one, "judge"), if same { ", of the same provider, as no other could work then" } else { "" }));
    }
    let later = item.map_or(Vec::new(), |item| built_on(root, backlog, item));
    if !later.is_empty() {
        text.push_str(&format!("  Built on it since: {}\n", later.join(", ")));
    }
    text
}

fn in_short(one: &Decision) -> String {
    format!("  {}: {}  ({})\n", one.id.as_deref().unwrap_or_default(), one.decision, one.why.as_deref().unwrap_or("-"))
}

/// The person keeps it: the same decision, for the same content, in their name.
fn keep(folders: &Folders, chosen: &[Decision]) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let now = number(Seconds::now().0.floor());
    let kept: Vec<Decision> = chosen.iter().map(|one| {
        let mut kept = one.clone();
        kept.other.insert("confirms".to_string(), json!({"at": one.at, "by": one.by}));
        kept.at = Some(now.clone());
        kept.by = Some("person".to_string());
        kept.why = Some("accepted the suggestion".to_string());
        kept
    }).collect();
    store.save(Change::default().append(folders.decisions(), &kept)?)
}

/// The person wants something else. Nothing is undone: their answer is a request like any other, and says what to test again.
fn change(folders: &Folders, one: &Decision, backlog: &Backlog, answer: &str) -> Result<String, Failure> {
    let root = &folders.root;
    let id = one.id.as_deref().unwrap_or_default();
    let item = item_of(backlog, one);
    let later = item.map_or(Vec::new(), |item| built_on(root, backlog, item));
    let landed = item.is_some_and(|item| item.has_landed() && item.checkpoint.is_some());
    let mut request = format!("{answer}\n\nThis answers {id}: \"{}\". Until now: {} ({}).\n", one.question.as_deref().unwrap_or_default(), one.decision, one.why.as_deref().unwrap_or("-"));
    if landed {
        request.push_str("The present version stays until the new one is proven.\n");
    }
    if !later.is_empty() {
        request.push_str(&format!("Built on it since, to test again (effect \"reverify\"): {}\n", later.join(", ")));
    }
    let mut number_of = String::new();
    intake::request(folders, &Args::given(BTreeMap::new(), vec![request]), &mut number_of)?;
    let request = number_of.trim().to_string();
    let store = Store::open(folders)?;
    let mut entry = one.clone();
    entry.at = Some(number(Seconds::now().0.floor()));
    entry.by = Some("person".to_string());
    entry.decision = format!("CHANGE: {answer}");
    entry.why = Some(format!("request {request}"));
    store.save(Change::default().append(folders.decisions(), &[entry])?)?;
    let mut text = format!("{request}: your answer waits as a request; it is checked like any other, with questions if something is unclear.");
    if !later.is_empty() {
        text.push_str(&format!(" It names what was built on the old choice, to test again: {}.", later.join(", ")));
    }
    if landed {
        text.push_str(" What has landed stays until then.");
        if rank(one) < 2 && let Some(item) = item {
            text.push_str(&format!("\n  If it does harm now ({}), take it back first: lbo.sh rollback {}", said(one, "risk"), item.id));
        }
    }
    Ok(text)
}

/// A line that the person types; None when none comes in time, or there is no more input.
fn typed(limit: Option<Duration>) -> Option<String> {
    let mut input = std::io::stdin().lock();
    if let Some(limit) = limit && !sys::input_within(limit) {
        return None;
    }
    let mut line = String::new();
    (input.read_line(&mut line).ok()? > 0).then(|| line.trim().to_string())
}

/// Asks about each in the terminal. Without an answer within `limit` the rest waits for later.
pub fn ask(folders: &Folders, limit: Option<Duration>, out: &mut Out) -> Result<(), Failure> {
    let open = unconfirmed(folders)?;
    let backlog = Backlog::read(folders)?.unwrap_or_default();
    let (serious, low): (Vec<Decision>, Vec<Decision>) = open.into_iter().partition(looks::is_critical);
    let later = |out: &mut Out| out.say("\nlater: lbo review shows them again");
    for (at, one) in serious.iter().enumerate() {
        out.raw(format!("\n{} of {}  {}Enter keeps it. Or type another answer; s = later: ", at + 1, serious.len(), in_full(&folders.root, one, &backlog)));
        let Some(answer) = typed(limit) else {
            later(out);
            return Ok(());
        };
        let held = lock::count();
        let done = match answer.as_str() {
            "" | "k" | "keep" => keep(folders, std::slice::from_ref(one)).map(|()| "kept".to_string()),
            "s" | "later" => Ok("later".to_string()),
            other => change(folders, one, &backlog, other),
        };
        lock::release_since(held);
        out.say(done?);
    }
    if !low.is_empty() {
        out.raw(format!("\nLow risk:\n{}Enter keeps them all; s = later: ", low.iter().map(in_short).collect::<String>()));
        match typed(limit).as_deref() {
            Some("" | "k" | "keep" | "all") => {
                let held = lock::count();
                let kept = keep(folders, &low);
                lock::release_since(held);
                kept?;
                out.say("kept");
            }
            Some(_) => out.say("later. Another answer for one of them: lbo review change <id> \"<your answer>\""),
            None => later(out),
        }
    }
    Ok(())
}

/// For lbo-loop, before it starts work: with somebody at the terminal, it asks.
pub fn before_the_loop(folders: &Folders, out: &mut Out) -> Result<(), Failure> {
    let open = unconfirmed(folders)?;
    if open.is_empty() {
        return Ok(());
    }
    let serious = open.iter().filter(|one| looks::is_critical(one)).count();
    out.say(format!("loop: decided in your name and not confirmed yet: {}, {serious} of them critical (lbo review)", open.len()));
    if !std::io::stdin().is_terminal() || !out.is_terminal() {
        return Ok(());
    }
    let seconds = std::env::var("LBO_ASK_S").ok().and_then(|text| text.parse().ok()).unwrap_or(60);
    ask(folders, Some(Duration::from_secs(seconds)), out)
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let folders = Folders { home: ctx.home.clone(), ..looks::folders_of(&project.state, &project.root) };
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let open = unconfirmed(&folders)?;
    let backlog = Backlog::read(&folders)?.unwrap_or_default();
    let named = |id: &str| open.iter().find(|one| one.id.as_deref() == Some(id)).ok_or_else(|| Failure::new(1, format!("{id} is not among the decisions to confirm (lbo.sh review)")));
    if matches!(words.as_slice(), ["keep" | "change", ..]) && let Some(way_out) = owner::cannot_confirm(&project.state) {
        return Err(Failure::new(1, format!("only the person confirms what was decided in their name, and this session is unattended. {way_out}")));
    }
    match words.as_slice() {
        ["check"] => {
            let serious: Vec<&str> = open.iter().filter(|one| looks::is_critical(one)).filter_map(|one| one.id.as_deref()).collect();
            if serious.is_empty() {
                out.say("nothing critical waits for your confirmation");
                return Ok(ExitCode::SUCCESS);
            }
            out.say(format!("critical and not confirmed yet: {}", serious.join(" ")));
            return Ok(ExitCode::from(1));
        }
        ["keep", "all"] => {
            let low: Vec<Decision> = open.iter().filter(|one| !looks::is_critical(one)).cloned().collect();
            let left = open.len() - low.len();
            if !low.is_empty() {
                keep(&folders, &low)?;
            }
            out.say(format!("kept: {} of low risk{}", low.len(), if left > 0 { format!("; {left} critical left, one at a time: lbo.sh review") } else { String::new() }));
        }
        ["keep", id] => {
            keep(&folders, std::slice::from_ref(named(id)?))?;
            out.say(format!("kept: {id}"));
        }
        ["change", id, answer] if !answer.trim().is_empty() => {
            let said = change(&folders, named(id)?, &backlog, answer)?;
            out.say(said);
        }
        [] if open.is_empty() => out.say("nothing was decided in your name that you have not confirmed"),
        [] if std::io::stdin().is_terminal() && out.is_terminal() && owner::unattended(&project.state).is_none() => ask(&folders, None, out)?,
        [] => {
            let (serious, low): (Vec<&Decision>, Vec<&Decision>) = open.iter().partition(|one| looks::is_critical(one));
            out.say(format!("Decided in your name, not confirmed yet: {}", open.len()));
            for one in &serious {
                out.raw(format!("\n{}", in_full(&folders.root, one, &backlog)));
            }
            if !low.is_empty() {
                out.raw(format!("\nLow risk:\n{}", low.iter().map(|one| in_short(one)).collect::<String>()));
            }
            out.say("\nKeep one: lbo.sh review keep <id>   All of low risk: lbo.sh review keep all\nAnother answer: lbo.sh review change <id> \"<your answer>\"   Until you say so they stay unconfirmed, and nothing is published while a critical one is.");
        }
        _ => return Err(Failure::new(1, USAGE)),
    }
    Ok(ExitCode::SUCCESS)
}
