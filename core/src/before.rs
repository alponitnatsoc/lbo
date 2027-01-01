//! A check that was already broken: lbo itself runs a failed check on the code from before the change and compares the
//! two failures. Only when they are the same may the person approve it; when lbo can't tell, the change broke it.

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::Value;

use crate::landing::{Repo, field};
use crate::proof::{Passed, append, records_in};
use crate::Failure;

/// One line of logs/before.jsonl: how a check that failed on the new content did on the code from before the change.
#[derive(Serialize)]
pub struct Before<'a> {
    pub req: &'a str,
    pub check: &'a str,
    /// The run that failed (`Run::id`): a later one on the same content may fail in another way.
    pub run: &'a str,
    /// The tree it failed on, and the tree of the code before the change.
    pub new: &'a str,
    /// The commit whose content failed.
    pub commit: &'a str,
    pub old: &'a str,
    pub rc_new: i64,
    pub rc_old: i64,
    /// "same": it failed in the same way before; "different" or "unclear": the change broke it, and nobody approves it.
    pub result: &'a str,
    pub why: String,
}

/// Words of a line that reports a failure.
/// Lines that show the values of a failed assertion count too: `left:`, `right:`, `actual`, `got`.
const MARKS: [&str; 14] = ["fail", "error", "panic", "assert", "not ok", "exception", "traceback", "✗", "✘", "expected", "left:", "right:", "actual", "got:"];
/// Ends of a word that is a duration.
const UNITS: [&str; 7] = ["ms", "s", "sec", "secs", "seconds", "min", "m"];

/// The part of a path below one of these folders, or below a temporary folder, whose name is another one on each run.
fn below<'a>(path: &'a str, folders: &[&str]) -> Option<&'a str> {
    let ours = folders.iter().filter(|folder| !folder.is_empty()).filter_map(|folder| path.find(folder).map(|at| &path[at + folder.len()..]));
    if let Some(rest) = ours.min_by_key(|rest| rest.len()) {
        return Some(rest);
    }
    let after = |mark: &str| path.find(mark).map(|at| &path[at + mark.len()..]);
    let inside = after("/var/folders/").map(|rest| rest.splitn(4, '/').nth(3).unwrap_or_default()).or_else(|| after("/tmp/")).or_else(|| after("/private/var/"))?;
    Some(inside.find('/').map_or("", |at| &inside[at..]))
}

/// A word as it is on every run: durations, clock times, addresses and the folders it ran in are left out.
fn steady(word: &str, folders: &[&str]) -> String {
    let bare = word.trim_matches(|c: char| "()[]{},;:'\"".contains(c));
    if let Some(rest) = below(bare, folders) {
        // Which file it was counts; the line in it moves with any other change.
        return format!("<path>{}", rest.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':').to_lowercase());
    }
    if bare.starts_with("0x") && bare.len() > 2 && bare[2..].chars().all(|c| c.is_ascii_hexdigit()) {
        return "<addr>".to_string();
    }
    let digits = bare.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = &bare[digits.len()..];
    let number = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.') && digits.chars().any(|c| c.is_ascii_digit());
    if number && UNITS.contains(&unit) {
        return "<time>".to_string();
    }
    if bare.len() >= 5 && bare.contains(':') && bare.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.') {
        return "<time>".to_string();
    }
    word.to_lowercase()
}

/// The failures that a check's output shows, each line as it is on every run.
pub fn failures(log: &str, folders: &[&str]) -> BTreeSet<String> {
    log.lines()
        .filter(|line| {
            let low = line.to_lowercase();
            // A summary of counts ("2 passed; 1 failed") changes when fewer fail: it names no failure of its own.
            let summary = low.contains("passed") && low.contains("failed");
            !summary && MARKS.iter().any(|mark| low.contains(mark))
        })
        .map(|line| line.split_whitespace().map(|word| steady(word, folders)).collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect()
}

/// Did the check fail in the same way on the old code as on the new: the same exit code, and every failure of now was
/// there before (fewer is fine, a new one is not)? The reason when not, or when lbo can't tell.
pub fn same_way(old: (i64, &str), new: (i64, &str), folders: &[&str]) -> Result<(), String> {
    let (rc_old, log_old) = old;
    let (rc_new, log_new) = new;
    if let Some(code) = [rc_old, rc_new].into_iter().find(|code| matches!(code, 124 | 126 | 127)) {
        return Err(format!("it did not run to its end (exit {code}), so lbo can't tell whether it failed before"));
    }
    if rc_old == 0 {
        return Err("it passes on the code from before the change, so the change broke it".to_string());
    }
    if rc_old != rc_new {
        return Err(format!("it ended with exit {rc_old} before the change and {rc_new} now"));
    }
    let (before, now) = (failures(log_old, folders), failures(log_new, folders));
    if before.is_empty() || now.is_empty() {
        return Err("its output names no failure, so lbo can't tell whether they are the same".to_string());
    }
    let new_ones: Vec<&String> = now.difference(&before).collect();
    if !new_ones.is_empty() {
        let shown: Vec<&str> = new_ones.iter().take(3).map(|line| line.as_str()).collect();
        return Err(format!("it fails in a new way now: {}", shown.join(" | ")));
    }
    // Fewer failures than before is the same failure, as long as none is new: the change fixed part of it.
    Ok(())
}

impl Repo<'_> {
    pub fn record_before(&self, before: &Before) -> Result<(), Failure> {
        append(&self.state.join("logs/before.jsonl"), before)
    }

    /// Did lbo see this failure before the change too? What it saw is about one run: after a later failure of the same
    /// check, also on the same content, it has to look again.
    pub fn failed_before(&self, check: &str, passed: &Passed) -> bool {
        let Some(run) = passed.run.as_ref().filter(|run| passed.failed && !run.id.is_empty()) else { return false };
        let about = |seen: &Value| field(seen, "req") == self.fid && field(seen, "check") == check && field(seen, "run") == run.id;
        records_in(&self.state.join("logs/before.jsonl")).into_iter().rev().find(about).is_some_and(|seen| field(&seen, "result") == "same")
    }
}

#[cfg(test)]
mod tests {
    use super::{failures, same_way};

    #[test]
    fn the_same_failure() {
        let old = "running 3 tests\ntest a ... ok\ntest b ... FAILED (0.03s)\nfailures: b at /tmp/x1/src/b.rs:4\ntest result: FAILED. 2 passed; 1 failed; finished in 0.31s\n";
        let new = "running 3 tests\ntest a ... ok\ntest b ... FAILED (0.05s)\nfailures: b at /tmp/y2/src/b.rs:4\ntest result: FAILED. 2 passed; 1 failed; finished in 1.2s\n";
        assert_eq!(same_way((1, old), (1, new), &[]), Ok(()));
        let fewer = "running 3 tests\ntest a ... ok\ntest b ... FAILED (0.05s)\nfailures: b at /tmp/y2/src/b.rs:4\ntest result: FAILED. 1 passed; 1 failed; finished in 1.2s\n";
        assert_eq!(same_way((1, &format!("{old}test c ... FAILED\n")), (1, fewer), &[]), Ok(()));
        let more = format!("{new}test c ... FAILED\n");
        assert!(same_way((1, old), (1, &more), &[]).unwrap_err().contains("new way"));
        assert!(same_way((1, old), (2, new), &[]).unwrap_err().contains("exit 1"));
        assert!(same_way((124, old), (1, new), &[]).unwrap_err().contains("can't tell"));
        assert!(same_way((127, ""), (1, new), &[]).is_err());
        assert!(same_way((0, ""), (1, new), &[]).unwrap_err().contains("broke"));
        assert!(same_way((1, ""), (1, ""), &[]).unwrap_err().contains("can't tell"));
        assert!(same_way((1, "here /w/a failed\n"), (1, "here /w/b failed\n"), &["/w/a", "/w/b"]).is_ok());
        // another file is another failure, also in a temporary folder
        let at = |file: &str| format!("error: {file} is wrong\n");
        for (old, new) in [("/tmp/x.1/in-a", "/tmp/x.2/in-a"), ("/w/a/src/f.c:12:3", "/w/b/src/f.c:14:3"), ("/var/folders/a/b/T/r1/in-a", "/private/var/folders/a/b/T/r2/in-a")] {
            assert!(same_way((1, &at(old)), (1, &at(new)), &["/w/a", "/w/b"]).is_ok(), "{old}");
        }
        for (old, new) in [("/tmp/build/in-a", "/tmp/build/in-b"), ("/w/a/src/f.c", "/w/b/src/g.c")] {
            assert!(same_way((1, &at(old)), (1, &at(new)), &["/w/a", "/w/b"]).is_err(), "{old}");
        }
        let rust = |left: &str| format!("assertion `left == right` failed at src/a.rs:9\n  left: {left}\n right: 2\n");
        assert!(same_way((101, &rust("1")), (101, &rust("3")), &[]).unwrap_err().contains("new way"));
        assert_eq!(failures("a ok\n12:01:33 error at 0xdeadbeef\n", &[]).into_iter().collect::<Vec<_>>(), vec!["<time> error at <addr>".to_string()]);
    }
}
