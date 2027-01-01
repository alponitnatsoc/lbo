//! What enters the backlog and the project map: requests, confirmed drafts, imports and the person's settings.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::Failure;
use crate::args::{self, Args};
use crate::check_lines::{self, Diffcheck};
use crate::{decisions, looks};
use crate::folders::{Folders, is_plain_name};
use crate::model::{self, Backlog, Board, Decision, DeferredProof, Delegated, Gate, Item, ItemStatus, MapFeature, Missing, ProjectMap, Rule, amount, name, number, or_default, shown};
use crate::paths::names_checkout;
use crate::requirement::ACCEPT_FORM;
use crate::secrets::has_one;
use crate::store::{Change, Store};
use crate::time::Seconds;
use crate::trust::{KINDS, RUNNERS, kind_of, settle_kind, unsaid_kind};

fn refuse<T>(why: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::new(1, why.into()))
}

/// Checks run in the requirement's worktree. One that names the main checkout would test the code without the change.
/// Asked of checks that enter the backlog; those already in it are left as they are.
pub fn check_checks(folders: &Folders, of: &str, checks: &[String]) -> Result<(), Failure> {
    for (at, check) in checks.iter().enumerate() {
        if has_one(check) {
            return refuse(format!(
                "check {} of {of} has something like a key, a token or a password in it, and lbo does not save those. Put it into the environment before the run, and name only the variable in the check ($NAME); nothing was saved",
                at + 1
            ));
        }
        if let Some(named) = names_checkout(check, &folders.root) {
            return refuse(format!(
                "check {} of {of} names the main checkout ({named}), which does not have the change, so it would test the old code: {check}\n  \
                 A check starts at the top of the requirement's worktree. Write its paths relative to that (Tests/run.sh, not {named}/Tests/run.sh) \
                 and leave out a cd to it; nothing was saved",
                at + 1
            ));
        }
    }
    Ok(())
}

/// The words of a simple command, without their quotes.
fn shell_words(command: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut letters = command.chars();
    while let Some(c) = letters.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None | Some('"'), '\\') => word.get_or_insert_default().extend(letters.next()),
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// A suite that is listed under two command strings (`Tests/run.sh`, `bash Tests/run.sh`) runs twice, since a check counts by
/// its exact command.
pub fn same_suite(checks: &[String]) -> Option<String> {
    let what = |check: &str| {
        let mut words = shell_words(check);
        let runs = words.first().is_some_and(|word| RUNNERS.contains(&word.rsplit('/').next().unwrap_or(word)));
        if runs && words.get(1).is_some_and(|word| !word.starts_with('-')) {
            words.remove(0);
        }
        if let Some(first) = words.first_mut() {
            *first = first.strip_prefix("./").unwrap_or(first).to_string();
        }
        words
    };
    let twin = checks.iter().enumerate().find_map(|(at, check)| Some((checks.iter().take(at).find(|other| *other != check && what(other) == what(check))?, check)));
    twin.map(|(one, other)| format!("  warning: two checks run the same file, so it runs twice: {one}   and   {other}   Keep one of them: lbo.sh backlog set <id> '{{\"checks\": [...]}}'"))
}

/// A listed `diffcheck` is no check of its own: landing always looks at the changed files itself. Some lists describe it in
/// words (`diffcheck R01: only src`). With another command behind it, such as `&& make test`, it is a check to run.
pub fn is_diffcheck(check: &str) -> bool {
    check_lines::diffcheck(check) == Some(Diffcheck::Listed)
}

/// Each acceptance line names what proves it: one of the item's checks, or the person.
fn check_accept(id: &str, item: &Item) -> Result<(), Failure> {
    for (at, line) in item.accept_lines().iter().enumerate() {
        let wrong = match (&line.proof, &line.control) {
            _ if line.text.trim().is_empty() => "has no text".to_string(),
            (None, _) => "names no proof".to_string(),
            (Some(proof), _) if proof != "person" && (is_diffcheck(proof) || !item.checks.contains(proof)) => format!("names a proof that is not one of its checks: {proof}"),
            (_, None) => "does not say where a user starts it (control)".to_string(),
            _ => continue,
        };
        return refuse(format!("acceptance line {} of {id} {wrong}; nothing was saved. Each line: {ACCEPT_FORM}", at + 1));
    }
    Ok(())
}

/// Whoever could lose data that cannot be recovered shows first, on fake data, that it does not.
fn check_risk(id: &str, item: &Item) -> Result<(), Failure> {
    let data_checks = item.data_checks();
    if let Some(check) = data_checks.iter().find(|check| !item.checks.contains(check) || is_diffcheck(check)) {
        return refuse(format!("a behavioral data check of {id} is not among its checks: {check}; nothing was saved"));
    }
    match item.risk("data_risk") {
        Some(risk) if !risk.is_empty() && data_checks.is_empty() => refuse(format!(
            "{id} could lose data ({risk}), but no check shows on fake data that it does not. Name that one in \"checks\" and in \"data_checks\"; nothing was saved"
        )),
        _ => Ok(()),
    }
}

/// What the change is decides what has to show that it works (`trust::Kind`).
fn check_kind(id: &str, item: &Item) -> Result<(), Failure> {
    match item.other.get("kind") {
        None => Ok(()),
        Some(kind) if kind.as_str().is_some_and(|kind| KINDS.contains(&kind)) => Ok(()),
        Some(kind) => refuse(format!("the kind of {id} is {kind}; it is one of: {}. Nothing was saved", KINDS.join(", "))),
    }
}

/// Saves a request in the person's words under the next free id; `add <id>` turns it into a requirement.
pub fn request(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let text = if args.words.is_empty() { args::read_stdin()? } else { args.words.join(" ") };
    let text = text.trim_end_matches('\n');
    if text.is_empty() {
        return refuse("usage: lbo.sh request <text>   (or the text on stdin)");
    }
    let store = Store::open(folders)?;
    let board = Board::read(folders)?;
    let backlog = Backlog::read(folders)?.unwrap_or_default();
    // Ids follow the last one of the form letters + number: R09 -> R10.
    let split = |id: &str| -> Option<(String, String)> {
        let digits = id.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let letters = id.strip_suffix(digits)?;
        (!letters.is_empty() && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
            .then(|| (letters.to_string(), digits.to_string()))
    };
    let (prefix, digits) = backlog.items.iter().rev().find_map(|item| split(&item.id)).unwrap_or(("R".to_string(), "00".to_string()));
    let saved = fs::read_dir(folders.project.join("drafts")).into_iter().flatten().flatten();
    let saved = saved.filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".request.md").map(String::from));
    let taken = backlog.items.iter().map(|item| item.id.clone()).chain(saved);
    let numbers = taken.filter_map(|id| split(&id)).filter(|(letters, _)| *letters == prefix);
    let last: u64 = numbers.filter_map(|(_, digits)| digits.parse().ok()).max().unwrap_or(0);
    let id = format!("{prefix}{:0width$}", last + 1, width = digits.len());
    let mut content = format!("{text}\n");
    if let Some(active) = board.active().filter(|_| board.feature.gate != Some(Gate::Closed)) {
        let _ = writeln!(content, "\n(recorded while working on {active})");
    }
    let mut change = Change::default().text(folders.draft(&format!("{id}.request.md")), content);
    if !folders.backlog().is_file() {
        change = change.json(folders.backlog(), &backlog)?;
    }
    store.save(change)?;
    let _ = writeln!(out, "{id}");
    Ok(())
}

// ---- accept --------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Draft {
    item: Item,
    #[serde(default, deserialize_with = "or_default")]
    map: ProjectMap,
    #[serde(default, deserialize_with = "or_default")]
    effects: Vec<Effect>,
}

#[derive(Deserialize)]
struct Effect {
    id: String,
    action: Action,
    why: Option<String>,
}

#[derive(Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Action {
    None,
    Update,
    Reverify,
    Replace,
    Remove,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Action::None => "none",
            Action::Update => "update",
            Action::Reverify => "reverify",
            Action::Replace => "replace",
            Action::Remove => "remove",
        }
    }
    fn ends_a_requirement(self) -> bool {
        matches!(self, Action::Replace | Action::Remove)
    }
}

/// Puts a confirmed draft into the backlog and the map. Replacing or removing a requirement needs an explicit flag.
pub fn accept(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let (id, confirmed, delegated) = match args.words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [id] => (id.to_string(), false, None),
        [id, "--confirmed-replace"] => (id.to_string(), true, None),
        [id, "--delegated", why] if !why.trim().is_empty() => (id.to_string(), false, Some(why.to_string())),
        _ => return refuse("usage: lbo.sh accept <draft-id> [--confirmed-replace | --delegated \"<why you may approve it in the person's name>\"]"),
    };
    crate::onboarding::require_baseline(folders)?;
    let store = Store::open(folders)?;
    let path = folders.draft(&format!("{id}.json"));
    if !path.is_file() {
        return refuse(format!("draft {} is missing", path.display()));
    }
    let mut draft: Draft = model::read(&path)?;
    if args.option("unattended").is_some() {
        settle_kind(&mut draft.item);
    }
    if draft.item.id != id || draft.item.title.is_none() || !is_plain_name(&id) {
        return refuse(format!("draft {} must have item.id {id} and a title", path.display()));
    }
    let text = folders.requirement(&id);
    if !text.is_file() {
        return refuse(format!("requirement text {} is missing", text.display()));
    }
    let mut backlog = Backlog::read(folders)?.unwrap_or_default();
    let old = backlog.item(&id).cloned();
    if let Some(old) = old.as_ref().filter(|old| old.status != Some(ItemStatus::NeedsUpdate)) {
        return refuse(format!("{id} is already in the backlog ({}); only a NEEDS_UPDATE item can be revised", shown(&old.status.as_ref().map(name))));
    }
    let before = draft.item.before.clone().filter(|before| !before.is_empty());
    if let Some(before) = &before {
        let status = backlog.item(before).map_or("missing".to_string(), |item| shown(&item.status.as_ref().map(name)));
        if *before == id || !["PENDING", "NEEDS_UPDATE"].contains(&status.as_str()) {
            return refuse(format!("cannot place {id} before {before}: {before} is {status} (it must still be pending)"));
        }
    }
    check_checks(folders, &format!("draft {}", path.display()), &draft.item.checks)?;
    check_accept(&id, &draft.item)?;
    check_risk(&id, &draft.item)?;
    check_kind(&id, &draft.item)?;
    if let Some(completes) = &draft.item.completes {
        let status = backlog.item(completes).map_or("not in the backlog".to_string(), |item| shown(&item.status.as_ref().map(name)));
        if status != "PARTIAL" {
            return refuse(format!("{id} says that it completes {completes}, but {completes} is {status}, not PARTIAL"));
        }
        if draft.item.deps.contains(completes) {
            return refuse(format!("{id} completes {completes}, so it cannot also wait for it: take {completes} out of its deps"));
        }
    }
    let decided = decisions::all(folders)?;
    match &delegated {
        Some(_) => refuse_to_delegate(&id, &draft, old.as_ref(), &decided)?,
        None if args.option("unattended").is_some() && !has_their_yes(folders, &id, &decided) => {
            return refuse(format!(
                "nobody is here to confirm {id}, and an unattended session cannot do it for the person. A bug, or something that came up in testing, with a clear cause and effect \
                 and no risk: lbo.sh accept {id} --delegated \"<why>\". Anything else: lbo.sh decide {id}-accept \"<question>\" \"ASK: <question>\" \"<why>\", and go on with other work{}", args.way_out()
            ));
        }
        None => {}
    }
    let changed = |effect: &&Effect| matches!(effect.action, Action::Update | Action::Replace | Action::Remove);
    if let Some(effect) = draft.effects.iter().filter(changed).find(|effect| backlog.item(&effect.id).is_some_and(|item| item.status == Some(ItemStatus::Active))) {
        let advice = if effect.action == Action::Update {
            format!("park {} first, or draft this again after it is closed: an update does not reopen a finished requirement", effect.id)
        } else {
            format!("accept the draft after {} is closed or parked", effect.id)
        };
        return refuse(format!("{} is being built and the draft would {} it; {advice}", effect.id, effect.action.name()));
    }
    let ended: Vec<&Effect> = draft.effects.iter().filter(|effect| effect.action.ends_a_requirement()).collect();
    if !ended.is_empty() && !confirmed {
        for effect in ended {
            let _ = writeln!(out, "  {} {}: {}", effect.action.name(), effect.id, shown(&effect.why));
        }
        return refuse("this draft replaces or removes existing requirements; show the list above to the user and re-run with --confirmed-replace only after they agree");
    }
    let mut map: ProjectMap = model::read_if_there(&folders.map())?.unwrap_or_default();
    let now = Seconds::now();
    let mut change = Change::default();
    let yes = match &delegated {
        None => None,
        Some(why) => {
            let mut entry = decisions::entry(folders, &Board::read(folders)?, &format!("{id}-accept"), now);
            entry.req = Some(id.clone());
            entry.by = Some("orchestrator".to_string());
            entry.question = Some(format!("Build {id}: {}?", shown(&draft.item.title)));
            entry.decision = "APPROVE".to_string();
            entry.why = Some(why.clone());
            entry.limit = Some("none".to_string());
            change = change.append(folders.decisions(), &[entry])?;
            let mut other = Map::new();
            other.insert("at".to_string(), json!(number(now.0.floor())));
            Some(Delegated { by: "orchestrator".to_string(), why: why.clone(), other })
        }
    };
    add_to_backlog(&mut backlog, &draft, old, before.as_deref(), yes);
    check_dependencies(&backlog)?;
    add_to_map(&mut map, &draft);
    store.save(change.json(folders.backlog(), &backlog)?.json(folders.map(), &map)?)?;
    let _ = writeln!(out, "accepted {id}: {}", shown(&draft.item.title));
    if let Some(twice) = same_suite(&draft.item.checks) {
        let _ = writeln!(out, "{twice}");
    }
    if kind_of(&draft.item).is_empty() {
        let _ = writeln!(out, "{}", unsaid_kind(&[&id]));
    }
    if delegated.is_some() {
        let _ = writeln!(out, "  approved in the person's name, and recorded as that: status, report and decisions show it with the reason");
    }
    if let Some(before) = before {
        let _ = writeln!(out, "  placed before {before}; {before} now depends on {id}");
    }
    for effect in draft.effects.iter().filter(|effect| effect.action != Action::None) {
        let _ = writeln!(out, "  {} {}: {}", effect.action.name(), effect.id, shown(&effect.why));
    }
    Ok(())
}

/// What an agent may confirm in the person's name: a bug or something that came up in testing, that can damage nothing.
fn refuse_to_delegate(id: &str, draft: &Draft, old: Option<&Item>, decided: &[Decision]) -> Result<(), Failure> {
    let wait = format!("so the person decides. Unattended: lbo.sh decide {id}-accept \"<question>\" \"ASK: <question>\" \"<why>\", and go on with other work");
    let origin = draft.item.other.get("origin").map(model::text).unwrap_or_default();
    if !["bug", "testing"].contains(&origin.as_str()) {
        let origin = if origin.is_empty() { "not stated".to_string() } else { format!("'{origin}'") };
        return refuse(format!("only a bug, or something that came up in testing, can be approved in the person's name; the origin of {id} is {origin}, {wait}"));
    }
    for (field, what) in [("data_risk", "lose data that cannot be recovered"), ("other_risk", "damage production, privacy or users")] {
        match draft.item.risk(field) {
            Some(risk) if risk.is_empty() => {}
            Some(risk) => return refuse(format!("{id} could {what} ({risk}), {wait}")),
            None => return refuse(format!("the draft does not say in {field} whether {id} could {what} (\"none\", or what), {wait}")),
        }
    }
    if !["", "behavior"].contains(&kind_of(&draft.item)) {
        return refuse(format!("the draft says that {id} changes no behavior (kind {}), and then no check has to fail without it, {wait}", kind_of(&draft.item)));
    }
    if draft.effects.iter().any(|effect| effect.action.ends_a_requirement()) {
        return refuse(format!("{id} replaces or removes a requirement, {wait}"));
    }
    if let Some(what) = old.and_then(|old| loosened(old, &draft.item)) {
        return refuse(format!("{id} is in the backlog already, and with this draft {what}, {wait}"));
    }
    if decisions::is_declined(decided, &format!("{id}-accept")) {
        return refuse(format!("the person has answered {id}-accept, and it was no yes (lbo.sh decisions); an agent can only ask again, {wait}"));
    }
    match decisions::open_questions(decided, id).first() {
        Some(open) => refuse(format!("{open} waits for the person's own answer (lbo.sh decisions open); go on with other work")),
        None => Ok(()),
    }
}

/// The person's own yes to this draft, `<id>-accept`, given after the draft and its text were last changed.
fn has_their_yes(folders: &Folders, id: &str, decided: &[Decision]) -> bool {
    let Some(yes) = decisions::latest(decided, &format!("{id}-accept")).filter(|yes| yes.is_by_person() && yes.is_yes()) else { return false };
    let given = amount(&yes.at).unwrap_or(0.0);
    [folders.draft(&format!("{id}.json")), folders.requirement(id)].iter().all(|path| Seconds::modified(path).is_some_and(|changed| changed.0.floor() <= given))
}

fn add_to_backlog(backlog: &mut Backlog, draft: &Draft, old: Option<Item>, before: Option<&str>, yes: Option<Delegated>) {
    let id = &draft.item.id;
    for item in &mut backlog.items {
        let Some(effect) = draft.effects.iter().find(|effect| effect.id == item.id) else { continue };
        let status = match effect.action {
            Action::Update if item.has_landed() => item.status.clone().unwrap_or(ItemStatus::Done),
            Action::Update => ItemStatus::NeedsUpdate,
            Action::Replace => ItemStatus::Replaced,
            Action::Remove => ItemStatus::Removed,
            Action::None | Action::Reverify => continue,
        };
        item.status = Some(status);
        item.note = effect.why.clone();
        if effect.action.ends_a_requirement() {
            item.by = Some(id.clone());
        }
    }
    let mut item = draft.item.clone();
    item.before = None;
    item.delegated = yes;   // never from the draft, which an agent wrote
    item.missing.clear();
    item.completed_by = None;
    // Nor can a draft say what only happens later.
    (item.checkpoint, item.result, item.parked, item.rolled_back_at, item.by) = (None, None, None, None, None);
    item.status = Some(ItemStatus::Pending);
    item.method = Some("skill".to_string());
    item.reverify = draft.effects.iter().filter(|effect| effect.action == Action::Reverify).map(|effect| effect.id.clone()).collect();
    let mut place = backlog.items.len();
    if let Some(old) = old {
        // A revised item keeps its place and whatever the draft does not mention.
        for (field, value) in old.other {
            item.other.entry(field).or_insert(value);
        }
        place = backlog.items.iter().position(|other| other.id == *id).unwrap_or(place);
        backlog.items.retain(|other| other.id != *id);
    }
    if let Some(at) = before.and_then(|before| backlog.items.iter().position(|other| other.id == before)) {
        place = at;
        if let Some(waiting) = backlog.items.get_mut(at) {
            waiting.deps.push(id.clone());
            sort_unique(&mut waiting.deps);
        }
    }
    backlog.items.insert(place.min(backlog.items.len()), item);
}

fn add_to_map(map: &mut ProjectMap, draft: &Draft) {
    let id = &draft.item.id;
    let own_feature = |feature: &MapFeature| draft.item.feature.as_ref() == Some(&feature.id);
    let mut features: BTreeMap<String, MapFeature> = BTreeMap::new();
    for new in map.features.drain(..).chain(draft.map.features.iter().cloned()) {
        match features.get_mut(&new.id) {
            None => drop(features.insert(new.id.clone(), new)),
            Some(known) => {
                known.name = new.name.or(known.name.take());
                known.status = new.status.or(known.status.take());
                known.reqs.extend(new.reqs);
                known.modules.extend(new.modules);
                known.objectives.extend(new.objectives);
                known.other.extend(new.other);
            }
        }
    }
    let ended = |req: &String| draft.effects.iter().any(|effect| effect.id == *req && effect.action.ends_a_requirement());
    for feature in features.values_mut() {
        if own_feature(feature) {
            feature.reqs.push(id.clone());
        } else if !feature.reqs.is_empty() && feature.reqs.iter().all(|req| req == id || ended(req)) {
            feature.status = Some("replaced".to_string());
        }
        sort_unique(&mut feature.reqs);
        sort_unique(&mut feature.modules);
        sort_unique(&mut feature.objectives);
    }
    map.features = features.into_values().collect();
    let rules = map.nfr.drain(..).chain(draft.map.nfr.iter().cloned());
    let rules: BTreeMap<String, Rule> = rules.map(|rule| (rule.id.clone(), rule)).collect();
    map.nfr = rules.into_values().collect();
    for link in &draft.map.links {
        if !map.links.contains(link) {
            map.links.push(link.clone());
        }
    }
}

fn sort_unique(list: &mut Vec<String>) {
    let sorted: BTreeSet<String> = list.drain(..).collect();
    list.extend(sorted);
}

// ---- backlog -------------------------------------------------------------------------------------

const BACKLOG_USAGE: &str = "usage: lbo.sh backlog import <file | JSON | ->  |  set <id> <fields>  |  project <fields>  |  partial <id> \"<what is missing>\"  |  requeue <id>  |  show <id>";

pub fn backlog(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    match args.words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["import", _] if args.option("unattended").is_some() => {
            refuse("a list of requirements needs the person's yes, and an unattended session cannot give it. Save what came up with lbo.sh request, then add <id>".to_string() + &args.way_out())
        }
        ["import", given] => import(folders, args::json_input(given)?, out),
        ["set", id, given] => set_item(folders, id, args::json_input(given)?, args, out),
        ["set", id] => refuse(format!("lbo.sh backlog set {id} needs the fields to change, as JSON or a file with it: lbo.sh backlog set {id} '{{\"size\": \"S\"}}'. To read the requirement: lbo.sh backlog show {id}")),
        ["show", id] => show(folders, id, out),
        ["project", given] => {
            let fields: Map<String, Value> = args::json_input(given)?;
            // What makes an approval critical is the person's to lower, not a session's that wants one to count.
            if args.option("unattended").is_some() && let Some(name) = ["stage", "has_users"].into_iter().find(|name| fields.contains_key(*name)) {
                return refuse(format!("{name} says how much an approval puts at stake, so only the person sets it; an unattended session goes on with other work"));
            }
            set_project(folders, fields, out)
        }
        ["partial", id, missing] if !missing.trim().is_empty() => partial(folders, id, missing, out),
        ["record-batch", given] => record_batch(folders, args::json_input(given)?, out),
        ["release-check", check] => release_check(folders, check, out),
        ["requeue", id] => requeue(folders, id, args, out),
        _ => refuse(BACKLOG_USAGE),
    }
}

/// One requirement as it is in the backlog, for a person or an agent to read.
fn show(folders: &Folders, id: &str, out: &mut String) -> Result<(), Failure> {
    let backlog = Backlog::read(folders)?.unwrap_or_default();
    let Some(item) = backlog.item(id) else {
        let known: Vec<&str> = backlog.items.iter().map(|item| item.id.as_str()).collect();
        return refuse(format!("{id} is not in the backlog. It has: {}", if known.is_empty() { "nothing yet".to_string() } else { known.join(" ") }));
    };
    let _ = writeln!(out, "{id}  {}  {}", item.status.as_ref().map(name).unwrap_or_default(), item.title.as_deref().unwrap_or_default());
    let mut line = |label: &str, text: &str| {
        if !text.trim().is_empty() {
            let _ = writeln!(out, "  {label}: {}", text.replace('\n', "\n    "));
        }
    };
    line("asked", item.plain.as_deref().unwrap_or_default());
    line("set aside", item.parked.as_ref().and_then(|parked| parked.reason.as_deref()).unwrap_or_default());
    line("waits for", &item.deps.join(" "));
    line("may change", &item.writes.join("  "));
    for check in &item.checks {
        line("check", check);
    }
    for (at, accept) in item.accept_lines().iter().enumerate() {
        line(&format!("acceptance line {}", at + 1), &format!("{}   [shown by: {}]", accept.text, accept.proof.as_deref().unwrap_or("nothing yet")));
    }
    for missing in &item.missing {
        line("not shown yet", &format!("{} ({})", missing.text, missing.id));
    }
    for field in ["kind", "size", "data_risk", "other_risk", "tags", "already_worked"] {
        let value = item.other.get(field).map(|value| match value {
            Value::Array(list) => list.iter().map(model::text).collect::<Vec<_>>().join("; "),
            value => model::text(value),
        });
        line(&field.replace('_', " "), &value.unwrap_or_default());
    }
    let text = folders.requirement(id);
    if text.is_file() {
        line("text", &text.display().to_string());
    }
    Ok(())
}

/// Adds a list of items, or `{"land": ..., "items": [...]}`, to the backlog.
fn import(folders: &Folders, given: Value, out: &mut String) -> Result<(), Failure> {
    let given = if given.is_array() { json!({ "items": given }) } else { given };
    let given: Backlog = model::parse(given.to_string().as_bytes(), "the import")?;
    let store = Store::open(folders)?;
    let mut backlog = Backlog::read(folders)?.unwrap_or_default();
    if let Some(land) = &given.land {
        check_land(land)?;
    }
    backlog.land = given.land.or(backlog.land);
    backlog.other.extend(given.other);
    check_switches(&backlog)?;
    let count = given.items.len();
    for mut item in given.items {
        let id = item.id.clone();
        if !is_plain_name(&id) || item.title.as_deref().unwrap_or_default().is_empty() {
            return refuse(format!("item '{id}' needs a title and an id of letters, digits, '.', '_' and '-'; nothing was saved"));
        }
        if backlog.item(&id).is_some() {
            return refuse(format!("{id} is in the backlog already, or twice in the import; nothing was saved"));
        }
        match item.status.get_or_insert(ItemStatus::Pending) {
            ItemStatus::Pending | ItemStatus::Done => {}
            other => return refuse(format!("{id} is {}: an imported item is PENDING or DONE; nothing was saved", name(other))),
        }
        check_checks(folders, &id, &item.checks)?;
        check_kind(&id, &item)?;
        item.method.get_or_insert("skill".to_string());
        backlog.items.push(item);
    }
    check_dependencies(&backlog)?;
    let _ = writeln!(out, "imported {count} items; the backlog has {}", backlog.items.len());
    for item in backlog.items.iter().filter(|item| !item.is_done()) {
        for dep in item.deps.iter().filter(|dep| backlog.item(dep).is_none()) {
            let _ = writeln!(out, "  warning: {} waits on {dep}, which is not in the backlog, so it cannot start", item.id);
        }
        if !folders.requirement(&item.id).is_file() {
            let _ = writeln!(out, "  warning: no requirement text yet: {}", folders.requirement(&item.id).display());
        }
        if let Some(twice) = same_suite(&item.checks) {
            let _ = writeln!(out, "{}", twice.replace("<id>", &item.id));
        }
    }
    let unsaid: Vec<&str> = backlog.items.iter().filter(|item| !item.is_done() && kind_of(item).is_empty()).map(|item| item.id.as_str()).collect();
    if !unsaid.is_empty() {
        let _ = writeln!(out, "{}", unsaid_kind(&unsaid));
    }
    store.save(Change::default().json(folders.backlog(), &backlog)?)
}

fn check_dependencies(backlog: &Backlog) -> Result<(), Failure> {
    model::check_dependencies(backlog.items.iter().filter(|item| !item.is_done())
        .map(|item| (item.id.as_str(), item.deps.as_slice())))
}

fn check_land(land: &str) -> Result<(), Failure> {
    if ["manual", "ff", "squash"].contains(&land) { Ok(()) } else { refuse(format!("land is manual, ff or squash, not '{land}'")) }
}

/// Anything but true and false would read as off without a word.
fn check_switches(backlog: &Backlog) -> Result<(), Failure> {
    let wrong = ["clean_repo", "has_users"].into_iter().find(|name| !backlog.other.get(*name).is_none_or(Value::is_boolean));
    wrong.map_or(Ok(()), |name| refuse(format!("{name} is true or false")))?;
    let stage = backlog.other.get("stage");
    if stage.is_some_and(|stage| !stage.as_str().is_some_and(|stage| crate::looks::STAGES.contains(&stage))) {
        return refuse(format!("stage is one of: {}", crate::looks::STAGES.join(", ")));
    }
    Ok(())
}

/// Changes fields of an item; `null` removes one. What lbo itself records is not among them.
fn set_item(folders: &Folders, id: &str, fields: Map<String, Value>, args: &Args, out: &mut String) -> Result<(), Failure> {
    let recorded = ["id", "status", "result", "checkpoint", "parked", "rolled_back_at", "by", "before", "missing", "completed_by", "delegated"];
    if let Some(field) = fields.keys().find(|field| recorded.contains(&field.as_str())) {
        return refuse(format!("'{field}' is recorded by lbo's own commands (next, close, land, park, backlog requeue) and cannot be set"));
    }
    let store = Store::open(folders)?;
    let Some(mut backlog) = Backlog::read(folders)? else { return refuse("no backlog yet") };
    let Some(item) = backlog.item_mut(id) else { return refuse(format!("{id} is not in the backlog")) };
    let changed = fields.keys().cloned().collect::<Vec<_>>().join(", ");
    let (new_checks, new_accept) = (fields.contains_key("checks"), fields.contains_key("accept"));
    let new_risk = fields.contains_key("data_risk") || fields.contains_key("data_checks");
    let new: Item = merge(item, fields, &format!("item {id}"))?;
    if new_accept && item.has_landed() && item.other.get("accept") != new.other.get("accept") {
        return refuse(format!("{id} has landed; use a new requirement for changed acceptance criteria"));
    }
    if new_checks {
        check_checks(folders, id, &new.checks)?;
        let waits = |check: &&String| item.missing.iter().any(|line| line.deferred.as_ref().is_some_and(|proof| proof.check == **check));
        if let Some(check) = item.checks.iter().find(|check| !new.checks.contains(check) && waits(check)) {
            return refuse(format!("{id} landed with this check deferred, and it has not passed yet: {check}. Run it: lbo.sh batch. When it cannot tell anything: \
                                   lbo.sh deferred drop <n> \"<why>\"; nothing was saved"));
        }
    }
    // Lines that were there before without a proof are left as they are, until someone changes the list.
    if new_accept || (new_checks && item.accept_lines().iter().all(|line| line.proof.is_some() && line.control.is_some())) {
        check_accept(id, &new)?;
    }
    if new_risk || new_checks {
        check_risk(id, &new)?;
    }
    check_kind(id, &new)?;
    if kind_of(&new).is_empty() && !kind_of(item).is_empty() {
        return refuse(format!("{id} is of the kind {}; it can change to another one, not to none. Nothing was saved", kind_of(item)));
    }
    if args.option("unattended").is_some() && let Some(what) = loosened(item, &new) {
        return refuse(format!("{what}: that needs the person's yes, and an unattended session cannot give it{}", args.way_out()));
    }
    // The one being built has its checks on the board. What is found out while building must hold for this landing too.
    let mut change = Change::default();
    let mut board = Board::read(folders)?;
    let mut added = Vec::new();
    if (new_checks || new_risk || new_accept) && board.active() == Some(id) && item.status == Some(ItemStatus::Active) {
        let before = board.feature.checks.clone();
        board.feature.checks.retain(|check| !item.checks.contains(check) || new.checks.contains(check));
        let known = |check: &String| item.checks.contains(check) && !new.data_checks().contains(check);
        added = new.checks.iter().filter(|check| !known(check) && !board.feature.checks.contains(check)).cloned().collect();
        board.feature.checks.extend(added.iter().cloned());
        let deferred = board.feature.deferred.len();
        let data = new.data_checks();
        let accept = new.accept_lines();
        board.feature.deferred.retain(|check| board.feature.checks.contains(check) && !data.contains(check)
            && accept.iter().all(|line| line.proof.as_ref() != Some(check)));
        if before != board.feature.checks || deferred != board.feature.deferred.len() {
            change = change.json(folders.board(), &board)?;
        }
    }
    // what the board lists counts too, with what was found while building
    let twice = new_checks.then(|| same_suite(&new.checks).or_else(|| if added.is_empty() { None } else { same_suite(&board.feature.checks) })).flatten();
    let changed_deps = item.deps != new.deps;
    *item = new;
    if changed_deps { check_dependencies(&backlog)?; }
    store.save(change.json(folders.backlog(), &backlog)?)?;
    let _ = writeln!(out, "{id}: set {changed}");
    if let Some(twice) = twice {
        let _ = writeln!(out, "{twice}");
    }
    for check in added {
        let _ = writeln!(out, "  also a check of the work that is going on: {check}");
    }
    Ok(())
}

/// What a change takes away of what the person agreed to: a line, its proof by the person, a risk, a check on fake data, the wait for another item.
fn loosened(old: &Item, new: &Item) -> Option<String> {
    let lines = new.accept_lines();
    for line in old.accept_lines() {
        let Some(now) = lines.iter().find(|now| now.text == line.text) else { return Some(format!("the acceptance line \"{}\" would be gone", line.text)) };
        if line.proof.as_deref() == Some("person") && now.proof != line.proof {
            return Some(format!("the person was to confirm \"{}\"", line.text));
        }
    }
    if matches!(kind_of(old), "" | "behavior") && matches!(kind_of(new), "refactor" | "docs") {
        return Some(format!("no check would have to fail without {}", old.id));
    }
    let is_softer = |field: &str| old.risk(field).is_some_and(|risk| !risk.is_empty()) && new.risk(field).is_none_or(|risk| risk.is_empty());
    if let Some(field) = ["data_risk", "other_risk"].into_iter().find(|field| is_softer(field)) {
        return Some(format!("{field} would be taken back"));
    }
    if let Some(dep) = old.deps.iter().find(|dep| !new.deps.contains(dep)) {
        return Some(format!("{} would no longer wait for {dep}", old.id));
    }
    if looks::gives_up(old, new) {
        return Some("an approval that the person keeps for themselves would be given up".to_string());
    }
    let kept = new.data_checks();
    if let Some(check) = old.data_checks().iter().find(|check| !kept.contains(check)) {
        return Some(format!("{check} would no longer be a data check"));
    }
    old.checks.iter().find(|check| !new.checks.contains(check)).map(|check| format!("the check {check} would be gone"))
}

/// Changes the settings at the top of the backlog: land, roles, docs, clean_repo, has_users, stage.
fn set_project(folders: &Folders, fields: Map<String, Value>, out: &mut String) -> Result<(), Failure> {
    if fields.contains_key("items") {
        return refuse("items are added with lbo.sh accept or lbo.sh backlog import");
    }
    let store = Store::open(folders)?;
    let backlog = Backlog::read(folders)?.unwrap_or_default();
    let changed = fields.keys().cloned().collect::<Vec<_>>().join(", ");
    let backlog: Backlog = merge(&backlog, fields, "the backlog")?;
    if let Some(land) = &backlog.land {
        check_land(land)?;
    }
    check_switches(&backlog)?;
    store.save(Change::default().json(folders.backlog(), &backlog)?)?;
    let _ = writeln!(out, "project: set {changed}");
    Ok(())
}

fn merge<T: serde::Serialize + serde::de::DeserializeOwned>(old: &T, fields: Map<String, Value>, what: &str) -> Result<T, Failure> {
    let mut whole = serde_json::to_value(old).map_err(|e| Failure::new(1, format!("cannot change {what}: {e}")))?;
    if let Value::Object(whole) = &mut whole {
        whole.extend(fields);
        whole.retain(|_, value| !value.is_null());
    }
    model::parse(whole.to_string().as_bytes(), what)
}

/// Corrects an item that counts as finished and is not. Nothing is undone; what depends on it waits again.
fn partial(folders: &Folders, id: &str, missing: &str, out: &mut String) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let Some(mut backlog) = Backlog::read(folders)? else { return refuse("no backlog yet") };
    let Some(item) = backlog.item_mut(id) else { return refuse(format!("{id} is not in the backlog")) };
    if !item.has_landed() {
        return refuse(format!("{id} is {}; only a DONE item can turn out to be PARTIAL", shown(&item.status.as_ref().map(name))));
    }
    if item.is_done() {
        (item.missing, item.completed_by) = (Vec::new(), None); // an earlier gap was closed
    }
    let line = (1..).map(|n: usize| format!("{id}-missing-{n}")).find(|line| item.missing.iter().all(|known| known.id != *line)).unwrap_or_default();
    item.status = Some(ItemStatus::Partial);
    item.missing.push(Missing { id: line.clone(), text: missing.to_string(), why: None, deferred: None });
    let waits: Vec<String> = backlog.items.iter().filter(|other| other.status == Some(ItemStatus::Pending) && other.deps.iter().any(|dep| dep == id)).map(|item| item.id.clone()).collect();
    store.save(Change::default().json(folders.backlog(), &backlog)?)?;
    let _ = writeln!(out, "{id} PARTIAL, missing {line}: {missing}");
    if !waits.is_empty() {
        let _ = writeln!(out, "  these wait for it now: {}", waits.join(" "));
    }
    Ok(())
}

/// A parked or rolled-back item may start again.
fn requeue(folders: &Folders, id: &str, args: &Args, out: &mut String) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let questions = decisions::open_questions(&decisions::all(folders)?, id);
    if args.option("unattended").is_some() && let Some(open) = questions.first() {
        return refuse(format!("{open} waits for the person's own answer (lbo.sh decisions open); go on with other work{}", args.way_out()));
    }
    let Some(mut backlog) = Backlog::read(folders)? else { return refuse("no backlog yet") };
    let Some(item) = backlog.item_mut(id) else { return refuse(format!("{id} is not in the backlog")) };
    match &item.status {
        // Parked after it had landed, by 0.8.1: requeue would drop the checkpoint, the only way to undo the landing.
        Some(ItemStatus::Parked) if item.checkpoint.is_some() => {
            return refuse(format!("{id} has landed; undo that first: lbo.sh rollback {id}"));
        }
        Some(ItemStatus::Parked | ItemStatus::RolledBack) => {}
        Some(ItemStatus::NeedsUpdate) => return refuse(format!("{id} is NEEDS_UPDATE: revise it through add {id}, then lbo.sh accept {id}")),
        status => return refuse(format!("{id} is {}; only a PARKED or ROLLED_BACK item goes back to PENDING", shown(&status.as_ref().map(name)))),
    }
    item.status = Some(ItemStatus::Pending);
    item.parked = None;
    item.checkpoint = None;
    item.rolled_back_at = None;
    store.save(Change::default().json(folders.backlog(), &backlog)?)?;
    let _ = writeln!(out, "{id} PENDING");
    if !questions.is_empty() {
        let _ = writeln!(out, "  bare next skips it until {} is answered (lbo.sh decisions open)", questions.join(", "));
    }
    Ok(())
}

/// The person leaves out a deferred check that PARTIAL items wait for. That is no pass: each line now waits for their own yes.
fn release_check(folders: &Folders, check: &str, out: &mut String) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let Some(mut backlog) = Backlog::read(folders)? else { return Ok(()) };
    let mut released = Vec::new();
    for item in backlog.items.iter_mut().filter(|item| item.status == Some(ItemStatus::Partial)) {
        for line in item.missing.iter_mut().filter(|line| line.deferred.as_ref().is_some_and(|proof| proof.check == check)) {
            line.deferred = None;
            line.why = Some("the person left this check out; it waits for their own yes".to_string());
            released.push((item.id.clone(), line.id.clone()));
        }
    }
    if released.is_empty() {
        return Ok(());
    }
    store.save(Change::default().json(folders.backlog(), &backlog)?)?;
    for (id, line) in released {
        let _ = writeln!(out, "{id} stays PARTIAL. If it is finished without that check: lbo.sh decide --by person {line} \"<question>\" \"APPROVE\" \"<why>\"");
    }
    Ok(())
}

/// The controller supplies landing and command pairs verified against the run journal and Git.
fn record_batch(folders: &Folders, covered: BTreeMap<String, Vec<DeferredProof>>, out: &mut String) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let Some(mut backlog) = Backlog::read(folders)? else { return refuse("no backlog yet") };
    let mut changed = false;
    let mut completed = Vec::new();
    for item in backlog.items.iter_mut().filter(|item| item.status == Some(ItemStatus::Partial)) {
        let Some(covered) = covered.get(&item.id) else { continue };
        let before = item.missing.len();
        item.missing.retain(|line| line.deferred.as_ref().is_none_or(|proof| !covered.contains(proof)));
        if item.missing.len() == before { continue; }
        changed = true;
        if item.missing.is_empty() {
            item.status = Some(ItemStatus::Done);
            completed.push(item.id.clone());
            let _ = writeln!(out, "{} is DONE: all deferred checks passed", item.id);
        } else {
            let _ = writeln!(out, "{} stays PARTIAL: {} other criteria or checks remain", item.id, item.missing.len());
        }
    }
    // One that lost its last deferred check can now be completed by a successor that was DONE before it.
    let touched: Vec<&String> = covered.keys().collect();
    completed.extend(backlog.items.iter().filter(|item| item.is_done() && item.completes.as_ref().is_some_and(|other| touched.contains(&other))).map(|item| item.id.clone()));
    for id in completed {
        if let Some(other) = backlog.complete_predecessor(&id) {
            let _ = writeln!(out, "{other} is DONE now: {id} completes it");
        }
    }
    if changed { store.save(Change::default().json(folders.backlog(), &backlog)?)?; }
    Ok(())
}

// ---- map -----------------------------------------------------------------------------------------

/// Starts a project map from the backlog: one feature per requirement, links from deps.
pub fn map_seed(folders: &Folders, out: &mut String) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    crate::onboarding::require_baseline(folders)?;
    let Some(backlog) = Backlog::read(folders)? else { return refuse("no backlog yet") };
    if folders.map().exists() {
        return refuse("this project has a map already. See it: lbo.sh map. Bring it in line with the backlog: lbo.sh map refresh");
    }
    let feature = |item: &Item| MapFeature {
        id: format!("F-{}", item.id),
        name: item.title.clone(),
        status: Some(if item.has_landed() { "implemented" } else { "planned" }.to_string()),
        reqs: vec![item.id.clone()],
        modules: item.writes.clone(),
        objectives: Vec::new(),
        other: Map::new(),
    };
    let links = |item: &Item| item.deps.iter().map(|dep| json!({"from": item.id, "to": dep, "type": "depends"})).collect::<Vec<_>>();
    let map = ProjectMap {
        features: backlog.items.iter().map(feature).collect(),
        links: backlog.items.iter().flat_map(links).collect(),
        ..ProjectMap::default()
    };
    store.save(Change::default().json(folders.map(), &map)?)?;
    let _ = writeln!(out, "map seeded: {} features, {} links; goal is empty", map.features.len(), map.links.len());
    Ok(())
}

/// Installs a confirmed map draft, keeping the previous map as a backup.
pub fn map_set(folders: &Folders, args: &Args, out: &mut String) -> Result<(), Failure> {
    let path = match args.words.as_slice() {
        [] => folders.draft("map.json"),
        [path] => path.into(),
        _ => return refuse("usage: lbo.sh map-set [file]"),
    };
    if !path.is_file() {
        return refuse(format!("there is no new map to install: {} does not exist. The map in use did not change; see it: lbo.sh map. For a new one, say in the agent: /lbo map <objectives or a document>", path.display()));
    }
    if args.option("unattended").is_some() {
        return refuse(format!("installing a map needs the person's confirmation{}", args.way_out()));
    }
    let store = Store::open(folders)?;
    let draft: Value = model::read(&path)?;
    if !["objectives", "features"].iter().all(|field| draft.get(field).is_some_and(Value::is_array)) {
        return refuse(format!("{} is not a map (needs objectives and features arrays)", path.display()));
    }
    let map: ProjectMap = model::parse(draft.to_string().as_bytes(), "the map draft")?;
    let mut change = Change::default();
    if let Ok(previous) = fs::read_to_string(folders.map()) {
        change = change.text(folders.project.join("map.json.bak"), previous);
    }
    store.save(change.json(folders.map(), &map)?)?;
    if args.words.is_empty() {
        // It is the map now. Left there, it would look as if it still waited, and a later map-set would bring old facts back.
        let _ = fs::remove_file(&path);
    }
    let _ = writeln!(out, "map installed: {} objectives, {} features, {} rules", map.objectives.len(), map.features.len(), map.nfr.len());
    Ok(())
}

/// Work from one map and backlog snapshot. Explicit feature assignments also
/// get linked when the same requirement already serves another feature.
fn map_with_backlog(map: &mut ProjectMap, backlog: &Backlog) -> (Vec<String>, Vec<String>) {
    let mut changes = Vec::new();
    let mut warnings = Vec::new();
    let by_id: BTreeMap<_, _> = backlog.items.iter().map(|item| (item.id.as_str(), item)).collect();
    let mut linked: BTreeSet<String> = map.features.iter().flat_map(|feature| feature.reqs.iter().cloned()).collect();
    for item in backlog.items.iter().filter(|item| !matches!(item.status, Some(ItemStatus::Removed | ItemStatus::Replaced))) {
        let target = item.feature.clone().unwrap_or_else(|| format!("F-{}", item.id));
        if let Some(feature) = map.features.iter_mut().find(|feature| feature.id == target) {
            if !feature.reqs.contains(&item.id) && (item.feature.is_some() || !linked.contains(&item.id)) {
                feature.reqs.push(item.id.clone());
                linked.insert(item.id.clone());
                changes.push(format!("{} belongs to {target}, which does not name it", item.id));
            }
        } else if item.feature.is_some() || !linked.contains(&item.id) {
            map.features.push(MapFeature {
                id: target, name: item.title.clone(), status: Some("planned".to_string()), reqs: vec![item.id.clone()],
                modules: item.writes.clone(), objectives: Vec::new(), other: Map::new(),
            });
            linked.insert(item.id.clone());
            changes.push(format!("{} has no feature: {}", item.id, shown(&item.title)));
        }
    }
    for feature in &mut map.features {
        let requirements: Vec<_> = feature.reqs.iter().filter_map(|id| by_id.get(id.as_str())).collect();
        if requirements.len() != feature.reqs.len() {
            warnings.extend(feature.reqs.iter().filter(|id| !by_id.contains_key(id.as_str()))
                .map(|id| format!("{} names {id}, which is missing from the backlog", feature.id)));
            continue;
        }
        let ids = feature.reqs.join(", ");
        if feature.status.as_deref() == Some("planned") && requirements.iter().any(|item| item.has_landed())
            && requirements.iter().all(|item| item.has_landed() || matches!(item.status, Some(ItemStatus::Removed | ItemStatus::Replaced))) {
            feature.status = Some("implemented".to_string());
            changes.push(format!("{} is planned, but {ids} landed", feature.id));
        } else if feature.status.as_deref() == Some("implemented") && !requirements.is_empty()
            && requirements.iter().all(|item| item.status == Some(ItemStatus::RolledBack)) {
            feature.status = Some("planned".to_string());
            changes.push(format!("{} is implemented, but {ids} was rolled back", feature.id));
        }
    }
    (changes, warnings)
}

pub fn map_preview(folders: &Folders, out: &mut String) -> Result<(), Failure> {
    let mut map: ProjectMap = model::read(&folders.map())?;
    let current = json!(map);
    let (said, warnings) = map_with_backlog(&mut map, &Backlog::read(folders)?.unwrap_or_default());
    let _ = writeln!(out, "{}", json!({ "map": current, "said": said, "warnings": warnings }));
    Ok(())
}

pub fn map_refresh(folders: &Folders, out: &mut String) -> Result<(), Failure> {
    let store = Store::open(folders)?;
    let path = folders.map();
    let previous = fs::read_to_string(&path).map_err(|error| Failure::new(1, format!("{}: {error}", path.display())))?;
    let mut map: ProjectMap = model::parse(previous.as_bytes(), "map.json")?;
    let (changes, warnings) = map_with_backlog(&mut map, &Backlog::read(folders)?.unwrap_or_default());
    if changes.is_empty() {
        let _ = writeln!(out, "no automatic difference: nothing to change");
    } else {
        let backup = folders.project.join("map.json.bak");
        store.save(Change::default().text(backup.clone(), previous).json(path, &map)?)?;
        for item in changes {
            let _ = writeln!(out, "  settled: {item}");
        }
        let _ = writeln!(out, "the map before this is in {}", backup.display());
    }
    for warning in warnings {
        let _ = writeln!(out, "  review: {warning}");
    }
    Ok(())
}
