//! Keys, tokens and passwords do not belong in what lbo saves: logs, requests, drafts, decisions, findings. They are
//! replaced before or right after the file is written.

use std::borrow::Cow;
use std::fs;
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

use crate::context::glob;

pub const HIDDEN: &str = "[hidden by lbo]";

/// How known keys begin, and how many characters follow at least.
const KNOWN: [(&str, usize); 31] = [
    ("sk-ant-", 16), ("sk-proj-", 16), ("sk-svcacct-", 16), ("sk-", 32), ("sk_live_", 16), ("sk_test_", 16), ("rk_live_", 16), ("whsec_", 16),
    ("ghp_", 30), ("gho_", 30), ("ghu_", 30), ("ghs_", 30), ("ghr_", 30), ("github_pat_", 30), ("glpat-", 16), ("xoxb-", 16), ("xoxp-", 16),
    ("xoxa-", 16), ("xapp-", 16), ("AKIA", 16), ("ASIA", 16), ("AIza", 30), ("npm_", 30), ("hf_", 30), ("pypi-", 40), ("dop_v1_", 40),
    ("shpat_", 30), ("lin_api_", 30), ("SG.", 40), ("eyJ", 60), ("ya29.", 30),
];
/// In the name of a variable or a field that holds one.
const NAMES: [&str; 11] = ["secret", "token", "password", "passwd", "api_key", "apikey", "api-key", "access_key", "private_key", "credential", "bearer"];
/// A value with one of these is made up.
const MADE_UP: [&str; 10] = ["test", "fake", "dummy", "example", "changeme", "placeholder", "xxxx", "your", "sample", "made-up"];

fn of_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_-".contains(&byte)
}

fn of_value(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_-+/=.~%!@#^*$:".contains(&byte)
}

fn run(bytes: &[u8], from: usize, belongs: fn(u8) -> bool) -> usize {
    bytes.iter().skip(from).take_while(|byte| belongs(**byte)).count() + from
}

/// The values of variables of this process that are named like a secret.
fn from_environment() -> &'static [String] {
    static VALUES: OnceLock<Vec<String>> = OnceLock::new();
    VALUES.get_or_init(|| {
        let named = |name: &str| name.to_ascii_lowercase().split('_').any(|word| matches!(word, "key" | "secret" | "token" | "password" | "passwd" | "credential" | "credentials" | "apikey"));
        let set = std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
        set.filter(|(name, value)| named(name) && value.len() >= 12 && !value.starts_with(['/', '~', '.']) && !value.contains(['\n', ' ', '"', '\\'])).map(|(_, value)| value).collect()
    })
}

/// Does this look like a made-at-random value, and not like a word, a path or a reference to one?
fn is_random(value: &str) -> bool {
    let mut seen: Vec<u8> = value.bytes().collect();
    seen.sort_unstable();
    seen.dedup();
    let low = value.to_ascii_lowercase();
    value.len() >= 16 && seen.len() >= 8 && value.bytes().any(|b| b.is_ascii_digit()) && value.bytes().any(|b| b.is_ascii_alphabetic())
        && !value.starts_with(['/', '~', '.', '$', '%']) && !value.contains("://") && !MADE_UP.iter().any(|word| low.contains(word))
}

/// Where a known kind of key begins at `at`, its end.
fn known(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if at > 0 && bytes.get(at - 1).is_some_and(|before| of_word(*before)) {
        return None;
    }
    let rest = text.get(at..)?;
    let (start, least) = KNOWN.iter().find(|(start, least)| {
        rest.strip_prefix(start).is_some_and(|after| run(after.as_bytes(), 0, |b| of_word(b) || b == b'.') >= *least)
    })?;
    let end = run(bytes, at + start.len(), |b| of_word(b) || b == b'.');
    let whole = text.get(at..end)?;
    let low = whole.to_ascii_lowercase();
    let is_one = match *start {
        "eyJ" => whole.matches('.').count() == 2,
        "AKIA" | "ASIA" => whole.len() == at_least(start, *least) && whole.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()),
        _ => whole.bytes().any(|b| b.is_ascii_digit()) && !MADE_UP[1..].iter().any(|word| low.contains(word)),
    };
    is_one.then_some(end)
}

fn at_least(start: &str, least: usize) -> usize {
    start.len() + least
}

/// `NAME=value`, `"name": "value"`, `Bearer value` at the end of a name: where the value is.
fn assigned(text: &str, name: Range<usize>) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let low = text.get(name.clone())?.to_ascii_lowercase();
    if !NAMES.iter().any(|known| low.contains(known)) {
        return None;
    }
    let skip = |from: usize, these: &'static [u8]| bytes.iter().skip(from).take_while(|byte| these.contains(byte)).count() + from;
    let mut at = skip(name.end, b"\"'\\ ");
    if low != "bearer" || bytes.get(at).is_some_and(|byte| b":=".contains(byte)) {
        bytes.get(at).filter(|byte| b":=".contains(byte))?;
        at = skip(at + 1, b"\"'\\ ");
    }
    let end = run(bytes, at, of_value);
    let value = text.get(at..end)?;
    is_random(value).then_some(at..end)
}

/// The password in `scheme://name:password@host`, unless the host is this computer.
fn in_address(text: &str, at: usize) -> Option<Range<usize>> {
    let from = at + 3;
    let rest = text.get(from..)?;
    let whole = rest.split(|c: char| c.is_whitespace() || "/\"'`<>\\".contains(c)).next()?;
    let (who, host) = whole.rsplit_once('@')?;
    let (name, password) = who.split_once(':')?;
    let start = from + name.len() + 1;
    (host.contains('.') && !host.starts_with("127.") && !password.is_empty() && !password.starts_with(['$', '{', '%', '['])).then_some(start..start + password.len())
}

/// From the line that begins a private key to the one that ends it, or to where its text stops.
fn private_key(text: &str, at: usize) -> Option<Range<usize>> {
    let rest = text.get(at..)?;
    let head = rest.strip_prefix("-----BEGIN ")?.split("-----").next()?;
    if head.len() > 40 || !head.contains("PRIVATE KEY") {
        return None;
    }
    let from = at + "-----BEGIN ".len() + head.len() + "-----".len();
    let body = text.get(from..)?;
    let end = body.find("-----END").or_else(|| body.find('"')).unwrap_or(body.len());
    Some(from..from + end)
}

fn found(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut found: Vec<Range<usize>> = Vec::new();
    for value in from_environment() {
        found.extend(text.match_indices(value.as_str()).map(|(at, _)| at..at + value.len()));
    }
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let one = match byte {
            b'-' => private_key(text, at),
            b':' if bytes.get(at..at + 3) == Some(b"://") => in_address(text, at),
            _ => None,
        };
        if let Some(range) = one {
            at = range.end.max(at + 1);
            found.push(range);
        } else if byte.is_ascii_alphabetic() {
            if let Some(end) = known(text, at) {
                found.push(at..end);
                at = end;
                continue;
            }
            let end = run(bytes, at, of_word);
            if let Some(range) = assigned(text, at..end) {
                at = range.end;
                found.push(range);
            } else {
                at = end;
            }
        } else {
            at += 1;
        }
    }
    found.sort_by_key(|range| (range.start, range.end));
    found
}

/// The text without the secrets in it.
pub fn hide(text: &str) -> Cow<'_, str> {
    let found = found(text);
    if found.is_empty() {
        return Cow::Borrowed(text);
    }
    let (mut safe, mut at) = (String::with_capacity(text.len()), 0);
    for range in found {
        if range.start >= at {
            safe.push_str(text.get(at..range.start).unwrap_or_default());
            safe.push_str(HIDDEN);
        }
        at = at.max(range.end);
    }
    safe.push_str(text.get(at..).unwrap_or_default());
    Cow::Owned(safe)
}

pub fn has_one(text: &str) -> bool {
    !found(text).is_empty()
}

/// Takes them out of a file that somebody else wrote: a check its log, an agent its findings. True when there were some.
pub fn hide_in(file: &Path) -> bool {
    let Ok(bytes) = fs::read(file) else { return false };
    let text = String::from_utf8_lossy(&bytes);
    let Cow::Owned(safe) = hide(&text) else { return false };
    fs::write(file, safe).is_ok()
}

/// What agents wrote into the state since the last look: drafts, requirements, findings, the spec.
pub fn sweep(state: &Path) {
    let marker = state.join("logs/swept");
    let changed = |file: &Path| fs::metadata(file).and_then(|about| about.modified()).ok();
    let (since, now) = (changed(&marker), fs::write(&marker, ""));
    let files = ["drafts", "reqs", "findings"].iter().flat_map(|folder| glob(&state.join(folder)));
    for file in files.chain([state.join("spec.md")]).filter(|file| file.is_file()) {
        if (now.is_err() || since.is_none_or(|since| changed(&file).is_none_or(|at| at >= since))) && hide_in(&file) {
            eprintln!("lbo: {} had something like a key, a token or a password in it; it says {HIDDEN} there now", file.display());
        }
    }
    // The log of a check whose lbo was killed before it could clean it. Its record stays next to it.
    for record in glob(&state.join("logs")).into_iter().filter(|file| file.to_string_lossy().ends_with(".log.run")) {
        let pid = fs::read(&record).ok().and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok()?.get("pid")?.as_u64());
        if pid.is_some_and(|pid| crate::process::is_gone(&pid.to_string())) {
            hide_in(&record.with_extension(""));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HIDDEN, hide};

    #[test]
    fn secrets_go() {
        // put together here, so that no file has anything that looks like a real one
        let random = ["a8Kd02LmQz", "7Xw4Rt9Bv1"].concat();
        let long = format!("{random}{random}");
        for (before, secret, after) in [
            ("key ", format!("sk-ant-api03-{long}"), " used"),
            ("", format!("ghp_{long}"), ""),
            ("API_TOKEN=", random.clone(), "\n"),
            ("{\"password\": \"", random.clone(), "\"}"),
            ("{\\\"client_secret\\\":\\\"", random.clone(), "\\\"}"),
            ("Authorization: Bearer ", random.clone(), ""),
            ("postgres://me:", "pa55word".to_string(), "@db.example.org/x"),
            ("-----BEGIN RSA PRIVATE KEY-----", "\nMIIB\nabc\n".to_string(), "-----END RSA PRIVATE KEY-----"),
        ] {
            assert_eq!(hide(&format!("{before}{secret}{after}")), format!("{before}{HIDDEN}{after}"));
        }
        assert_eq!(hide(&["x AKIA", "IOSFODNN7ABCDEFQ y"].concat()), format!("x {HIDDEN} y"));
    }

    #[test]
    fn the_rest_stays() {
        for text in [
            "token: 12345678901234567890", "tokens=abc", "API_KEY=$OTHER_KEY_1234567890ab", "password = read_password_from(stdin)", "API_KEY=test-key-1234567890ab make test",
            "postgres://postgres:postgres@localhost:5432/test", "commit 699cedb1f0e2a8b5c4d3e2f1a0b9c8d7e6f5a4b3", "sk-learn", "token_file=/run/secrets/token1234567", "https://a.b/c?d=e",
            "lbo.sh decide --by person R01-red \"may it?\" APPROVE", "ñandú token ñ", "-----BEGIN CERTIFICATE-----abc",
        ] {
            assert_eq!(hide(text), text);
        }
    }
}
