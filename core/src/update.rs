//! At most once a day, and only on a terminal (never for an agent): say when a newer release exists (`update_note`).

use std::fs;
use std::io::IsTerminal;

use crate::context::Ctx;
use crate::look::look;
use crate::process;

const TAGS: &str = "https://api.github.com/repos/alponitnatsoc/lbo/tags?per_page=30";

/// A version's first three numbers, as awk reads them: what is not there is zero.
fn numbers(version: &str) -> [u64; 3] {
    let mut parts = version.split('.').map(|part| {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().unwrap_or(0)
    });
    std::array::from_fn(|_| parts.next().unwrap_or(0))
}

/// The newest `"name": "v1.2.3"` of the answer; empty when there is none.
fn latest(answer: &str) -> String {
    let mut found = Vec::new();
    for rest in answer.split("\"name\":").skip(1) {
        let Some(name) = rest.trim_start_matches(' ').strip_prefix("\"v") else { continue };
        let Some((version, _)) = name.split_once('"') else { continue };
        if version.starts_with(|c: char| c.is_ascii_digit()) && version.chars().all(|c| c.is_ascii_digit() || c == '.') {
            found.push(version);
        }
    }
    found.sort_by_key(|version| (numbers(version), *version));
    found.last().map_or(String::new(), |version| version.to_string())
}

pub fn note(ctx: &Ctx) {
    if !std::io::stdout().is_terminal() || std::env::var_os("LBO_NO_UPDATE_CHECK").is_some_and(|value| !value.is_empty()) {
        return;
    }
    let file = ctx.home.join(".latest-version");
    let _ = fs::create_dir_all(&ctx.home);
    let age = fs::metadata(&file).and_then(|about| about.modified()).ok().and_then(|then| then.elapsed().ok());
    let stale = !file.is_file() || age.is_some_and(|age| age.as_secs() > 86400);
    if stale {
        let answer = process::read(process::command("curl").args(["-fsS", "-m", "2", TAGS])).unwrap_or_default();
        let _ = fs::write(&file, format!("{}\n", latest(&answer))); // also when offline: try again tomorrow
    }
    let newest = fs::read_to_string(&file).unwrap_or_default();
    let (newest, current) = (newest.trim_end_matches('\n'), ctx.version());
    if newest.is_empty() || numbers(newest) <= numbers(&current) {
        return;
    }
    let skill = ctx.skill_dir.to_string_lossy();
    let how = if ["/Cellar/", "/opt/lbo/", "/linuxbrew/"].iter().any(|part| skill.contains(part)) {
        "brew upgrade lbo".to_string()
    } else if ctx.skill_dir.join(".git").is_dir() {
        format!("git -C {skill} pull && lbo setup")
    } else {
        "reinstall it, then lbo setup".to_string()
    };
    let colors = look();
    eprintln!("{}lbo {newest} is available (this is {current}). Update: {how}{}\n", colors.yellow, colors.off);
}

#[cfg(test)]
mod tests {
    use super::{latest, numbers};

    #[test]
    fn the_newest_tag_wins() {
        assert_eq!(latest(r#"[{"name": "v0.9.0"},{"name":"v0.11.0"},{"name":"v1-rc"}]"#), "0.11.0");
        assert!(numbers("0.11.0") > numbers("0.9.9"));
    }
}
