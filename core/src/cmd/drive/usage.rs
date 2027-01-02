//! The usage figures of a runtime, from its own CLI and without a model call (`claude_usage`, `moment`, `codex_usage`).

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::sys;

/// "<5-hour %> <its reset> <week %> <its reset>": resets in seconds since 1970, `-` for what is not known.
pub struct Figures {
    pub five: String,
    pub five_reset: String,
    pub week: String,
    pub week_reset: String,
}

impl Figures {
    /// As `read -r five freset week wreset` takes the line.
    fn from_line(line: &str) -> Option<Figures> {
        let mut words = line.split_whitespace().map(str::to_string);
        let five = words.next()?;
        let mut next = || words.next().unwrap_or_default();
        Some(Figures { five, five_reset: next(), week: next(), week_reset: next() })
    }
}

/// One row of `/usage`: the percentage, and the time and zone of its reset.
struct Row<'a> {
    used: &'a str,
    reset: Option<(&'a str, &'a str)>,
}

fn digits(text: &str) -> (&str, &str) {
    text.split_at(text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len()))
}

fn row<'a>(text: &'a str, name: &str) -> Option<Row<'a>> {
    let label = format!("{name}: ");
    text.match_indices(&label).find_map(|(at, _)| {
        let (used, rest) = digits(text.get(at + label.len()..)?);
        let rest = rest.strip_prefix("% used").filter(|_| !used.is_empty())?;
        let rest = rest.split('\n').next().unwrap_or_default();
        Some(Row { used, reset: reset(rest) })
    })
}

/// `resets (?<at>[^(\n]+) \((?<zone>[^)\n]+)\)`
fn reset(line: &str) -> Option<(&str, &str)> {
    line.match_indices("resets ").find_map(|(at, word)| {
        let (moment, rest) = line.get(at + word.len()..)?.split_once('(')?;
        let moment = moment.strip_suffix(' ').filter(|moment| !moment.is_empty())?;
        let (zone, _) = rest.split_once(')').filter(|(zone, _)| !zone.is_empty())?;
        Some((moment, zone))
    })
}

/// Reads what `claude -p /usage --output-format json` wrote. `now` is asked only for a time to place.
pub fn claude(answer: &[u8], now: &mut dyn FnMut() -> i64) -> Option<Figures> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let text = answer.get("result").and_then(Value::as_str)?;
    let session = row(text, "Current session");
    let week = row(text, "Current week (all models)");
    if session.is_none() && week.is_none() {
        return None;
    }
    // With no window open the session line may be missing: that is 0.
    let session_reset = session.as_ref().and_then(|row| row.reset);
    let week_reset = week.as_ref().and_then(|row| row.reset);
    let zone = session_reset.or(week_reset).map(|(_, zone)| zone);
    let mut placed = |reset: Option<(&str, &str)>| {
        let found = reset.and_then(|(moment_text, _)| moment(zone, moment_text, now()));
        found.map_or_else(|| "-".to_string(), |found| found.to_string())
    };
    Some(Figures {
        five: session.as_ref().map_or("0", |row| row.used).to_string(),
        five_reset: placed(session_reset),
        week: week.as_ref().map_or("-", |row| row.used).to_string(),
        week_reset: placed(week_reset),
    })
}

/// Days since 1970-01-01 of a date; a day past the end of its month runs into the next one, as with mktime.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year + day - 1 - 719_468
}

/// `(?<mon>[A-Z][a-z][a-z])[a-z]* (?<day>[0-9]+)(,| at)? ` at the start: the month, the day and what follows.
fn date(text: &str) -> Option<(&str, i64, &str)> {
    let name = text.get(..3)?;
    let mut letters = name.chars();
    if !letters.next()?.is_ascii_uppercase() || !letters.all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    let rest = text.get(3..)?.trim_start_matches(|c: char| c.is_ascii_lowercase()).strip_prefix(' ')?;
    let (day, rest) = digits(rest);
    let rest = rest.strip_prefix(',').or_else(|| rest.strip_prefix(" at")).unwrap_or(rest).strip_prefix(' ')?;
    Some((name, day.parse().ok()?, rest))
}

/// "Dec 31 at 9pm" or "11:20am" in this zone (the local one without): that moment; None when none is within 8 days. Without
/// a date it is the next such time, or the one that passed less than an hour ago: a figure can be that old.
fn moment(zone: Option<&str>, text: &str, now: i64) -> Option<i64> {
    let (day, rest) = match date(text) {
        Some((month, day, rest)) => (Some((month, day)), rest),
        None => (None, text),
    };
    let (hour, rest) = digits(rest);
    let hour: i64 = hour.parse().ok()?;
    let (minute, rest) = match rest.strip_prefix(':').map(digits) {
        Some((minute, rest)) if !minute.is_empty() => (minute.parse::<i64>().ok()?, rest),
        _ => (0, rest),
    };
    let afternoon = if rest.starts_with("pm") {
        12
    } else if rest.starts_with("am") {
        0
    } else {
        return None;
    };
    let time = (hour % 12 + afternoon) * 3600 + minute * 60;
    let calendar = sys::calendar(now, zone)?;
    let offset = calendar.offset;
    let here = now + offset;
    let candidates: Vec<i64> = match day {
        None => {
            let today = here - here % 86_400;
            let all = [today - 86_400, today, today + 86_400];
            return all.into_iter().map(|at| at + time - offset).find(|at| *at > now - 3600);
        }
        Some((month, day)) => {
            let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let month = months.iter().position(|name| *name == month)? as i64 + 1;
            let year = sys::calendar(here, Some("UTC0")).map_or(1970, |c| i64::from(c.year));
            [year - 1, year, year + 1].iter().map(|year| days(*year, month, day) * 86_400).collect()
        }
    };
    candidates.into_iter().map(|at| at + time - offset).rfind(|at| (at - now).abs() < 691_200)
}

fn end_within(server: &mut Child, limit: Duration) {
    let deadline = Instant::now() + limit;
    while matches!(server.try_wait(), Ok(None)) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let _ = server.kill(); // nothing happens to one that has ended
    let _ = server.wait();
}

const QUESTIONS: &str = "{\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"lbo-loop\",\"version\":\"1\"}}}\n{\"method\":\"initialized\"}\n{\"id\":2,\"method\":\"account/rateLimits/read\"}\n";

/// Asks `codex app-server`, with its input kept open for the response, within one deadline for startup and the provider.
pub fn codex(mut command: Command) -> Option<Figures> {
    let wait = std::env::var("LBO_USAGE_WAIT_S").ok().and_then(|text| text.parse().ok()).filter(|s| *s > 0).unwrap_or(8);
    command.arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut server = command.spawn().ok()?;
    let mut input = server.stdin.take()?;
    let output = server.stdout.take()?;
    let _ = input.write_all(QUESTIONS.as_bytes()).and_then(|()| input.flush());
    let (send, receive) = mpsc::channel::<Value>();
    thread::spawn(move || {
        let mut lines = BufReader::new(output).split(b'\n');
        while let Some(Ok(line)) = lines.next() {
            let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
            let id = message.get("id");
            if message.is_object() && (id.and_then(Value::as_str) == Some("2") || id.and_then(Value::as_f64) == Some(2.0)) {
                drop(lines); // closed before the server is told to end
                let _ = send.send(message);
                return;
            }
        }
    });
    let answer = match receive.recv_timeout(Duration::from_secs(wait)) {
        Ok(answer) => Some(answer),
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            let _ = server.kill();
            None
        }
    };
    drop(input);
    end_within(&mut server, Duration::from_secs(1));
    limits(&answer?)
}

/// Some plans have only one of the two limits, so its length says which it is.
fn limits(message: &Value) -> Option<Figures> {
    if message.get("id").and_then(Value::as_f64) != Some(2.0) {
        return None;
    }
    let limits = message.get("result")?.get("rateLimits").filter(|value| !value.is_null())?;
    let given = |value: Option<&Value>| value.filter(|v| !matches!(v, Value::Null | Value::Bool(false))).cloned();
    let both: Vec<(f64, Value, Option<Value>)> = [("primary", 300.0), ("secondary", 10080.0)]
        .iter()
        .filter_map(|(name, usual)| {
            let limit = limits.get(name);
            let used = limit?.get("usedPercent").filter(|v| !v.is_null())?.clone();
            let minutes = given(limit?.get("windowDurationMins")).map_or(*usual, |v| v.as_f64().unwrap_or(f64::MAX));
            Some((minutes, used, limit?.get("resetsAt").cloned()))
        })
        .collect();
    let five = both.iter().find(|limit| limit.0 <= 360.0);
    let week = both.iter().find(|limit| limit.0 > 360.0);
    if five.is_none() && week.is_none() {
        return None;
    }
    let text = |value: Option<Value>| match given(value.as_ref()) {
        Some(Value::String(text)) => text,
        Some(value) => value.to_string(),
        None => "-".to_string(),
    };
    let line = [five, week].iter().flat_map(|limit| [text(limit.map(|l| l.1.clone())), text(limit.and_then(|l| l.2.clone()))]).collect::<Vec<_>>();
    Figures::from_line(&line.join(" "))
}

#[cfg(test)]
mod tests {
    use super::moment;

    #[test]
    fn a_time_without_a_date_is_the_next_one() {
        let noon = 1_798_804_800; // 2027-01-01 12:00 UTC
        let at = |text: &str, now: i64| moment(Some("UTC0"), text, now).map(|at| (at - now) / 60);
        assert_eq!(at("1pm", noon), Some(60));
        assert_eq!(at("11:20pm", noon), Some(680));
        assert_eq!(at("3am", noon), Some(900));
        assert_eq!(at("11:30am", noon), Some(-30)); // it has just passed
        assert_eq!(at("10:30am", noon), Some(1350));
        assert_eq!(at("11:50pm", noon + 43_200), Some(-10)); // midnight came in between
        assert_eq!(at("1am", noon + 42_000), Some(80));
        assert_eq!(at("Jan 2 at 1pm", noon), Some(1500));
    }
}
