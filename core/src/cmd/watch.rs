//! `lbo watch`: one line per running check, so nobody reads a log to learn whether it is moving.

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use crate::Failure;
use crate::checks::{self, Watchdog};
use crate::context::Ctx;
use crate::out::Out;
use crate::time::Seconds;

pub fn run(ctx: &Ctx, _args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    let checks = checks::recorded(&project.state.join("logs"), Seconds::now().whole());
    for check in &checks {
        let (passed, failed) = tests_in(&check.log);
        let checks::Check { name, elapsed, limit, since_output, log, .. } = check;
        let usually = check.usual.map_or(String::new(), |usual| format!(", usually {}", usual.as_clock()));
        let mut line = format!(
            "{} {name}  {} of {}m limit{usually}  last output {}s ago  tests {passed} passed {failed} failed  log: {}",
            match (check.ended, &check.watchdog) {
                (true, _) => "GONE",
                (false, Watchdog::Alive) => "RUNNING",
                (false, Watchdog::Gone) => "ORPHAN",
            },
            elapsed.as_clock(),
            limit.0,
            since_output.0.ceil() as i64,
            log.display(),
        );
        if check.ended {
            line.push_str("  (ended without a result; stopped from outside)");
        } else if matches!(check.watchdog, Watchdog::Gone) {
            line.push_str(&format!("  (its watchdog is gone: kill -- -{})", check.process_group));
        }
        out.say(line);
    }
    if checks.is_empty() {
        out.say("no check running");
    }
    Ok(ExitCode::SUCCESS)
}

/// How many tests the log says passed and failed, as XCTest, go, pytest and TAP write it.
fn tests_in(log: &Path) -> (usize, usize) {
    let bytes = fs::read(log).unwrap_or_default();
    let count = |case: &[u8], starts: [&[u8]; 3]| {
        let matching = bytes.split(|&b| b == b'\n').filter(|line| {
            let named = line.strip_prefix(b"Test Case ").is_some_and(|rest| rest.windows(case.len()).any(|w| w == case));
            named || starts.iter().any(|start| line.starts_with(start))
        });
        matching.count()
    };
    (count(b"' passed", [b"--- PASS", b"PASSED", b"ok "]), count(b"' failed", [b"--- FAIL", b"FAILED", b"not ok "]))
}
