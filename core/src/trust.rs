//! What DONE needs besides passing checks: a change that is there, a check that failed without it, reviews that passed, and
//! the work on the person's branch. `proof.rs` asks here before a requirement lands.

use std::path::PathBuf;
use std::process::Stdio;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::looks;
use crate::cmd::testdiff::is_test_file;
use crate::decisions;
use crate::folders::Folders;
use crate::landing::{LandingState, Repo, array, fed, field, strings};
use crate::model::{Decision, Item};
use crate::proof::{append, records_in};
use crate::roles::{given, raw};
use crate::{Failure, cmd, out::Out, process};

/// What `kind` of an item may be.
pub const KINDS: [&str; 3] = ["behavior", "refactor", "docs"];

/// What a requirement changes, which says what has to show that it works.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// No requirement to look at. An item that says nothing of its kind is a change of behavior.
    NotSaid,
    /// A check must have failed without the change.
    Behavior,
    /// Nothing that works should change, so the checks that were there show it.
    Refactor,
    Docs,
}

pub fn kind_of(item: &Item) -> &str {
    item.other.get("kind").and_then(Value::as_str).unwrap_or_default()
}

/// An item that does not say what it changes counts as a change of behavior everywhere; with nobody there to ask, it keeps that.
pub fn settle_kind(item: &mut Item) -> bool {
    let unsaid = kind_of(item).is_empty();
    if unsaid {
        item.other.insert("kind".to_string(), Value::from("behavior"));
    }
    unsaid
}

/// What to say of items that do not.
pub fn unsaid_kind(ids: &[&str]) -> String {
    format!(
        "  warning: no kind (behavior, refactor or docs), so it counts as a change of behavior: a listed check has to fail without it, and there has to be a change: {}. Another kind: lbo.sh backlog set <id> '{{\"kind\": \"refactor\"}}' (or \"docs\")",
        ids.join(" ")
    )
}

/// One line of logs/red.jsonl: what a check did on the old code with the new tests.
#[derive(Serialize)]
pub struct Red<'a> {
    pub req: &'a str,
    pub cmd: &'a str,
    /// The tree of the old code with the new tests.
    pub old: &'a str,
    /// "red": it failed there and passed on the new code in the same folder. "green": it passed there. "unclear": why not.
    pub result: &'a str,
    pub why: String,
}

/// One line of logs/branches.jsonl: what happened to the integration branch, which git forgets when it is deleted.
/// "next": the requirement began, with `branch` checked out. "made": the branch was made here. "built": its tip at a
/// closing step.
#[derive(Serialize)]
pub struct Trace<'a> {
    pub req: &'a str,
    pub event: &'a str,
    pub commit: &'a str,
    pub branch: &'a str,
}

/// The commands that run the file named after them.
pub const RUNNERS: [&str; 11] = ["sh", "bash", "zsh", "dash", "python", "python3", "node", "ruby", "perl", "source", "."];

/// Does the command run this file, as `./x`, `x` or `sh x`?
pub fn runs_file(command: &str, file: &str) -> bool {
    let mut is_first = true;
    let mut runner = false;
    for word in command.replace([';', '&', '|', '(', ')', '\n'], " ; ").split_whitespace() {
        let word = word.trim_matches(['"', '\'']);
        if word == ";" {
            (is_first, runner) = (true, false);
            continue;
        }
        if (is_first || runner) && word.strip_prefix("./").unwrap_or(word) == file {
            return true;
        }
        let named = word.rsplit('/').next().unwrap_or(word);
        let sets = word.contains('=') && !word.starts_with('-');
        runner = (is_first && (RUNNERS.contains(&word) || RUNNERS.contains(&named))) || (runner && word.starts_with('-'));
        is_first = is_first && sets;
    }
    false
}

/// The roles whose review the requirement needs, by what `roles` says of it, whether the person skipped the step or not.
pub fn reviewers(repo: &Repo) -> Result<Vec<&'static str>, Failure> {
    let mut table = Out::collect();
    let _ = cmd::run(repo.ctx, "roles", std::slice::from_ref(&repo.fid), &mut table)?;
    let table = table.take();
    let on = |role: &str| {
        table.lines().any(|line| line.strip_prefix(role).is_some_and(|rest| rest.starts_with(' ') && rest.trim_start_matches(' ').starts_with("yes ")))
    };
    let mut reviewers: Vec<&'static str> = ["security", "performance"].into_iter().filter(|role| on(role)).collect();
    let reviewed = repo.item().is_some_and(|item| given(item.get("review")).is_some_and(|review| raw(review) == "true"));
    if on("architect") || reviewed {
        reviewers.push("conformance");
    }
    Ok(reviewers)
}

/// The review that a role step is, if any: the Architect's review of a whole requirement is its conformance review.
pub fn review_of(role: &str, id: &str, requirement: &str) -> Option<&'static str> {
    match role {
        _ if id != requirement => None,
        "security" => Some("security"),
        "performance" => Some("performance"),
        "architect" => Some("conformance"),
        _ => None,
    }
}

/// What the `Verdict:` line of a review says; None without one.
pub fn verdict(text: &str) -> Option<bool> {
    let said = text.lines().find_map(|line| line.trim_start_matches(['#', '*', ' ']).strip_prefix("Verdict:"))?;
    let word = said.trim_matches(|c: char| !c.is_ascii_alphabetic()).to_ascii_uppercase();
    Some(matches!(word.as_str(), "CLEAR" | "CONFORMS"))
}

/// Keeps what a finished review said of the commit it looked at. Findings stand until that content changes: a second
/// reader, or the reader of another part, does not take them back.
pub fn keep_review(reviews: &mut Map<String, Value>, review: &str, tip: &str, passed: bool, file: &str) -> bool {
    let stands = reviews.get(review).is_some_and(|old| field(old, "tip") == tip && field(old, "verdict") == "findings");
    let passed = passed && !stands;
    let verdict = if passed { "pass" } else { "findings" };
    reviews.insert(review.to_string(), serde_json::json!({"verdict": verdict, "tip": tip, "file": file}));
    passed
}

impl Repo<'_> {
    pub fn item(&self) -> Option<Value> {
        let backlog = self.backlog()?;
        array(&backlog, "items").iter().find(|item| field(item, "id") == self.fid).cloned()
    }

    pub fn kind(&self) -> Kind {
        let Some(item) = self.item() else { return Kind::NotSaid };
        match field(&item, "kind") {
            "refactor" => Kind::Refactor,
            "docs" => Kind::Docs,
            // Also an item that was imported, or is from before 0.13, and says nothing: the same rules with the person there.
            _ => Kind::Behavior,
        }
    }

    /// Keeps where the integration branch was; once for the same place.
    pub fn trace(&self, event: &str, commit: &str, branch: &str) -> Result<(), Failure> {
        let known = self.traced(event).is_some_and(|last| field(&last, "commit") == commit && field(&last, "branch") == branch);
        if known || self.fid.is_empty() {
            return Ok(());
        }
        append(&self.state.join("logs/branches.jsonl"), &Trace { req: &self.fid, event, commit, branch })
    }

    /// The last of these since the requirement began, or began again.
    fn traced(&self, event: &str) -> Option<Value> {
        let all: Vec<Value> = records_in(&self.state.join("logs/branches.jsonl")).into_iter().filter(|line| field(line, "req") == self.fid).collect();
        let since = all.iter().rposition(|line| field(line, "event") == "next").unwrap_or(0);
        all.into_iter().skip(since).rfind(|line| field(line, "event") == event)
    }

    /// Where the integration branch was made, unless it is known already: one made again after a merge began earlier.
    pub fn trace_made(&self) -> Result<(), Failure> {
        let integration = self.integration();
        match self.rev(&format!("refs/heads/{integration}^{{commit}}")).filter(|_| self.traced("made").is_none()) {
            Some(tip) => self.trace("made", &tip, &integration),
            None => Ok(()),
        }
    }

    pub fn trace_built(&self) -> Result<(), Failure> {
        let integration = self.integration();
        self.rev(&format!("refs/heads/{integration}^{{commit}}")).map_or(Ok(()), |tip| self.trace("built", &tip, &integration))
    }

    /// The last commit of the requirement's work: its branch, or where that was before it was deleted.
    fn work_tip(&self) -> Option<String> {
        let built = || self.rev(&format!("{}^{{commit}}", field(&self.traced("built")?, "commit")));
        self.rev(&format!("refs/heads/{}^{{commit}}", self.integration())).or_else(built)
    }

    /// The requirement's own change: the commit it is compared with, and what it ends with. None without either.
    fn own_change(&self) -> Option<(String, String)> {
        let tip = self.work_tip()?;
        let from = self.start_of(&tip);
        // What came to the person's branch between `next` and the first task is not the requirement's.
        let made = self.traced("made").map(|made| field(&made, "commit").to_string());
        let from = made.filter(|made| self.holds(&from, made) && self.holds(made, &tip)).unwrap_or(from);
        Some((self.rev(&format!("{from}^{{commit}}")).filter(|_| !from.is_empty())?, tip))
    }

    /// The commit that the requirement's own change began from, and where it ends.
    pub fn before_change(&self) -> Option<(String, String)> {
        self.own_change()
    }

    /// A requirement that changed nothing is not finished by that.
    pub fn nothing_changed(&self) -> Option<String> {
        if self.kind() == Kind::NotSaid {
            return None;
        }
        // A branch that is not there and that no closing step saw: the person may have merged it and deleted it, so what
        // counts is whether their branch moved since the requirement began there. Without that record it was never built.
        let merged = || {
            // lbo notes when it makes the branch: without one, what moved theirs was something else
            if self.traced("next").is_some() && self.traced("made").is_none() {
                return true;
            }
            let began = self.traced("next").map(|next| field(&next, "commit").to_string()).filter(|commit| !commit.is_empty());
            began.is_none_or(|began| self.tree_of(&began) == self.tree_of("HEAD"))
        };
        let same = self.own_change().map_or_else(|| self.work_tip().is_none() && merged(), |(from, tip)| self.tree_of(&from) == self.tree_of(&tip));
        same.then(|| {
            format!("  there is no change: {fid} ends with the files it began with, so nothing was built and it cannot be DONE\n  Build it. When it turns out that nothing has to change: lbo.sh park \"nothing to change: <how you know>\", and the person decides what becomes of it", fid = self.fid)
        })
    }

    /// The last yes `<id>-<what>` of the person, or a Decider where theirs counts, when what they said it to is still the content.
    pub fn approved_now(&self, what: &str, tip: &str) -> bool {
        let folders = Folders { home: PathBuf::new(), project: self.state.clone(), lane: self.state.clone(), root: self.root.clone() };
        let all: Vec<Decision> = decisions::all(&folders).unwrap_or_default();
        let Some(yes) = decisions::latest(&all, &format!("{}-{what}", self.fid)) else { return false };
        let at = yes.tip.clone().unwrap_or_default();
        let whose = yes.is_by_person() || (what == "review" && decisions::is_separate(yes) && !looks::waits_for_look(yes) && looks::reserved(&self.state, &self.fid, what).is_none());
        let counts = yes.is_yes() && whose && !at.is_empty() && self.same_content(&self.tree_of(&at), &at, &self.tree_of(tip)).is_ok();
        // when it can't be worked out again how much is at stake, it does not count
        counts && matches!(self.look_missing(yes), Ok(None))
    }

    // ---- a check that failed without the change ----------------------------------------------------

    /// The tree of the old code with the new tests: what the requirement changed in test files, and in the files that its
    /// checks run, on top of what it began with.
    pub fn old_with_tests(&self, from: &str, tip: &str, more: &[String]) -> Result<String, Failure> {
        let cannot = |what: &str| Failure::new(1, format!("git could not {what}, so no check can show that it fails without {}", self.fid));
        let commands: Vec<String> = self.needed_checks().into_iter().filter_map(|check| check.cmd).chain(more.iter().cloned()).collect();
        let mut compare = self.git(&["diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev", from, tip]);
        let changed = compare.stdin(Stdio::null()).output().ok().filter(|answer| answer.status.success()).ok_or_else(|| cannot("compare the old code with the new"))?;
        let mut parts = changed.stdout.split(|byte| *byte == 0);
        let mut entries = Vec::new();
        while let (Some(about), Some(path)) = (parts.next(), parts.next()) {
            let name = String::from_utf8_lossy(path);
            if !is_test_file(&path.to_ascii_lowercase()) && !commands.iter().any(|command| runs_file(command, &name)) {
                continue;
            }
            let about = String::from_utf8_lossy(about);
            let fields: Vec<&str> = about.split(' ').collect();
            let (Some(mode), Some(blob)) = (fields.get(1), fields.get(3)) else { continue };
            let mode = if *mode == "000000" { "0" } else { mode }; // 0 takes the file out
            entries.extend_from_slice(format!("{mode} {blob}\t").as_bytes());
            entries.extend_from_slice(path);
            entries.push(0);
        }
        let index = self.state.join(format!("logs/red.index.{}", std::process::id()));
        let done = (|| {
            let there = self.git(&["read-tree", from]).env("GIT_INDEX_FILE", &index).stdin(Stdio::null()).status();
            there.ok().filter(std::process::ExitStatus::success)?;
            fed(self.git(&["update-index", "-z", "--index-info"]).env("GIT_INDEX_FILE", &index), &entries, false).filter(|answer| answer.status.success())?;
            process::read(self.git(&["write-tree"]).env("GIT_INDEX_FILE", &index))
        })();
        let _ = std::fs::remove_file(&index);
        done.ok_or_else(|| cannot("put the new tests on the old code"))
    }

    /// What has to run to see a check fail without the change: a commit of the old code with the new tests, and the new one.
    /// None when nothing has to: another kind of change, seen already, or approved by the person.
    pub fn red_to_show(&self) -> Result<Option<(String, String)>, Failure> {
        if self.kind() != Kind::Behavior {
            return Ok(None);
        }
        let Some((from, tip)) = self.own_change() else { return Ok(None) };
        if self.approved_now("red", &tip) {
            return Ok(None);
        }
        let tree = self.old_with_tests(&from, &tip, &[])?;
        // One that waits for the full run need not have passed on what lands.
        let commands: Vec<String> = self.needed_checks().into_iter().filter(|check| !check.deferred).filter_map(|check| check.cmd).collect();
        if commands.iter().any(|command| crate::outside::left_to_driver(&self.state, command)) {
            return Ok(None); // lbo-loop compares the old and the new code itself
        }
        let shown = self.reds(&tree).iter().any(|red| field(red, "result") == "red" && commands.iter().any(|command| command == field(red, "cmd")));
        Ok((!shown).then_some((tree, tip)))
    }

    /// The check that was seen to fail on the old code of what is there now.
    pub fn red_seen(&self) -> Option<Value> {
        if self.kind() != Kind::Behavior {
            return None;
        }
        let (from, tip) = self.own_change()?;
        let tree = self.old_with_tests(&from, &tip, &[]).ok()?;
        self.reds(&tree).into_iter().find(|red| field(red, "result") == "red")
    }

    /// The person's last answer `<id>-fits`, when it is about the content of this commit (default: the work as it is).
    pub fn fit_said(&self, tip: &str) -> Option<Decision> {
        let tip = if tip.is_empty() { self.work_tip()? } else { tip.to_string() };
        let folders = Folders { home: PathBuf::new(), project: self.state.clone(), lane: self.state.clone(), root: self.root.clone() };
        let said = decisions::latest(&decisions::all(&folders).unwrap_or_default(), &format!("{}-fits", self.fid)).cloned()?;
        let at = said.tip.clone().filter(|at| !at.is_empty())?;
        (said.is_by_person() && self.same_content(&self.tree_of(&at), &at, &self.tree_of(&tip)).is_ok()).then_some(said)
    }

    /// What is known of the checks on this tree.
    pub fn reds(&self, tree: &str) -> Vec<Value> {
        records_in(&self.state.join("logs/red.jsonl")).into_iter().filter(|red| field(red, "old") == tree && field(red, "req") == self.fid).collect()
    }

    pub fn record_red(&self, red: &Red) -> Result<(), Failure> {
        append(&self.state.join("logs/red.jsonl"), red)
    }

    /// The commit to check out for a tree that is on no branch.
    pub fn commit_of_tree(&self, tree: &str) -> Result<String, Failure> {
        let mut command = self.git(&["commit-tree", tree, "-m", "lbo: the old code with the new tests"]);
        for name in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
            command.env(name, "lbo");
        }
        process::read(&mut command).ok_or_else(|| Failure::new(1, "git could not save the old code with the new tests"))
    }

    /// Why nothing shows yet that a check fails without the change, with the way on.
    pub fn red_missing(&self) -> Result<Option<String>, Failure> {
        let Some((tree, _)) = self.red_to_show()? else { return Ok(None) };
        let known = self.reds(&tree);
        if self.needed_checks().is_empty() {
            return Ok(Some(format!("  it lists no check, so none can show that it does anything. Add the one that tests what was asked for: lbo.sh feature check \"<command>\", then: lbo.sh verify\n  Only a person can see it: they say so with lbo.sh decide --by person {}-red \"<question>\" \"APPROVE\" \"<what shows it instead>\"", self.fid)));
        }
        if known.is_empty() {
            return Ok(Some("  no check was seen to fail without this change: lbo.sh verify runs them on the old code with the new tests".to_string()));
        }
        let mut list = String::new();
        for red in &known {
            list.push_str(&format!("\n    {}\n      {}", field(red, "cmd"), field(red, "why")));
        }
        Ok(Some(format!(
            "  no listed check fails without this change, so none shows that it does anything:{list}\n  \
             When the examples of the request pass on the old code, it already works: lbo.sh park \"already works: <the examples that pass>\". Never widen the request, or add something nobody asked for, to get a test that fails\n  \
             When something that was asked for did not work before, and no listed check tests it: list the test of exactly that (lbo.sh feature check \"<command>\"), then: lbo.sh verify\n  \
             No behavior changes: the person says so with lbo.sh backlog set {fid} '{{\"kind\": \"refactor\"}}' (or \"docs\")\n  \
             It cannot be shown this way (tests in the file they test, a check that needs more than what is in git): ask the person,\n  \
             whose own yes is the only one that counts (unattended: lbo.sh park), then: lbo.sh decide --by person {fid}-red \"<question>\" \"APPROVE\" \"<what shows it instead>\"",
            fid = self.fid
        )))
    }

    // ---- reviews -----------------------------------------------------------------------------------

    /// The reviews that are on and have not passed on the content of this commit, with the way on.
    pub fn reviews_missing(&self, tip: &str) -> Result<Option<String>, Failure> {
        let board = self.board();
        let Some(feature) = board.get("feature").filter(|_| self.kind() != Kind::NotSaid) else { return Ok(None) };
        if strings(feature, "skipped").iter().any(|step| step == "REVIEW") {
            return Ok(None); // only the person can
        }
        let tree = self.tree_of(tip);
        let mut list = String::new();
        // A yes leaves the findings it saw as they are; it is no review, and covers no finding that came later.
        let approved = self.approved_now("review", tip);
        let folders = Folders { home: PathBuf::new(), project: self.state.clone(), lane: self.state.clone(), root: self.root.clone() };
        let yes = decisions::latest(&decisions::all(&folders).unwrap_or_default(), &format!("{}-review", self.fid)).cloned();
        let covers = |review: &str, file: &str| {
            let said = yes.as_ref().and_then(|yes| yes.other.get("findings")).and_then(|seen| seen.get(review)).and_then(Value::as_u64);
            let now = std::fs::read(file).ok().filter(|text| !text.is_empty());
            approved && now.is_some_and(|now| said == Some(u64::from(crate::context::cksum(&now))))
        };
        for review in reviewers(self)? {
            let why = match feature.get("reviews").and_then(|reviews| reviews.get(review)) {
                None => "has no recorded verdict".to_string(),
                Some(seen) if self.same_content(&self.tree_of(field(seen, "tip")), field(seen, "tip"), &tree).is_err() => "was of other content than what would land".to_string(),
                Some(seen) if field(seen, "verdict") != "pass" && !covers(review, field(seen, "file")) => format!("has findings: {}", field(seen, "file")),
                Some(_) => continue,
            };
            list.push_str(&format!("\n    {review}: {why}"));
        }
        if list.is_empty() {
            return Ok(None);
        }
        let way = if crate::desk::served().is_some() {
            format!("lbo.sh ask {} <role>", self.fid)
        } else {
            format!("lbo.sh diff; lbo.sh brief, start, dispatch and finish {} <role>", self.fid)
        };
        Ok(Some(format!(
            "  reviews that have not passed on this content:{list}\n  Run the review ({way}; conformance is the architect). Findings: fix them, then review again.\n  A finding that needs no fix: ask the person (unattended: the Decider, with the id {fid}-review), then: lbo.sh decide --by person {fid}-review \"<question>\" \"APPROVE\" \"<why>\"{look}",
            fid = self.fid,
            look = self.about_look("review")
        )))
    }

    // ---- on the person's branch --------------------------------------------------------------------

    /// A landing that was interrupted after a hook had changed it: git does not find the branch in `to`, and merging it
    /// again would only conflict. Is all of the work there? A part of it is no landing.
    pub fn landed_by_halves(&self, work: &str, to: &str) -> bool {
        let landing = self.landing(&self.fid);
        let before = format!("{}^", landing.after);
        landing.state == LandingState::CannotTell && self.is_all_in(&before, work, &before, to)
    }

    /// With `manual` landing the person merges, into the branch on which the requirement began. Until then the work is
    /// ready to land, and not DONE.
    pub fn not_merged(&self) -> Option<String> {
        if self.kind() == Kind::NotSaid {
            return None;
        }
        let tip = self.work_tip()?;
        let integration = self.integration();
        let known = self.rev(&format!("refs/heads/{integration}")).is_some();
        let work = if known { integration } else { tip.clone() };
        let began = self.traced("next").map(|next| field(&next, "branch").to_string()).unwrap_or_default();
        let (on, to) = match self.rev(&format!("refs/heads/{began}^{{commit}}")).filter(|_| !began.is_empty()) {
            Some(commit) => (began, commit),
            None => (crate::landing::branch_in(&self.root), "HEAD".to_string()),
        };
        (!self.brought_in(&tip, &to) && !self.landed_by_halves(&work, &to)).then(|| {
            format!("{fid} is ready to land, and not DONE: {work} is not in {on}. The person merges it, with {on} checked out: git merge {work}   Then the same command again", fid = self.fid)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_a_check_runs() {
        for command in ["sh ci/x.sh", "ci/x.sh --all", "./ci/x.sh", "A=1 bash -e ci/x.sh", "cd . && sh ci/x.sh", "bash 'ci/x.sh'"] {
            assert!(runs_file(command, "ci/x.sh"), "{command}");
        }
        for command in ["test -s ci/x.sh", "grep -q a ci/x.sh", "sh other.sh ci/x.sh", "make ci"] {
            assert!(!runs_file(command, "ci/x.sh"), "{command}");
        }
    }

    #[test]
    fn verdicts() {
        assert_eq!(verdict("Verdict: CLEAR\n"), Some(true));
        assert_eq!(verdict("# Review\n\n**Verdict: CONFORMS**\n"), Some(true));
        assert_eq!(verdict("Verdict: FINDINGS 2"), Some(false));
        assert_eq!(verdict("Verdict: NOT CLEAR"), Some(false));
        assert_eq!(verdict("Verdict:"), Some(false));
        assert_eq!(verdict("CLEAR"), None);
    }

    #[test]
    fn findings_stand_until_the_content_changes() {
        let mut reviews = Map::new();
        assert!(!keep_review(&mut reviews, "security", "a", false, "f"));
        assert!(!keep_review(&mut reviews, "security", "a", true, "f"));
        assert!(keep_review(&mut reviews, "security", "b", true, "f"));
    }
}
