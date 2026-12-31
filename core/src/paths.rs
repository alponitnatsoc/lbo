//! What paths lead to: whether two pieces of work may write the same files, and whether a command names the main checkout.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// The entries of `ours` that may name a file an entry of `theirs` names too. It may report a pair that is safe, never
/// miss one that is not: only the part before a wildcard is compared, and one being the start of the other is enough.
pub fn shared(ours: &[String], theirs: &[String]) -> Vec<String> {
    let overlaps = |a: &String, b: &String| fixed_part(a).starts_with(fixed_part(b)) || fixed_part(b).starts_with(fixed_part(a));
    ours.iter().filter(|our| theirs.iter().any(|their| overlaps(our, their))).cloned().collect()
}

fn fixed_part(pattern: &str) -> &str {
    let pattern = pattern.trim_start_matches("./");
    pattern.split(['*', '?', '[', '\\']).next().unwrap_or_default().trim_end_matches('/')
}

/// Where a command names this checkout, as it is written there. What counts is the folder a path leads to, so a link,
/// `/private` or `~` makes no difference, and `Luma-old` or `Luma old` is not `Luma`. Not reported: `.claude/` and
/// `.agents/` in it, where a project may keep the skill; another worktree or repository below it; and lbo itself, called
/// by its path. A path made by the command while it runs, or a relative one, is not seen.
pub fn names_checkout<'a>(command: &'a str, checkout: &Path) -> Option<&'a str> {
    let checkout = identity(checkout)?;
    let mut words = command.split(' ');
    let lbo = words.next().filter(|word| word.ends_with("lbo.sh") && matches!(words.next(), Some("diffcheck" | "exec")));
    let mut before = None;
    for (at, c) in command.char_indices() {
        let starts = before.is_none_or(|b: char| b.is_whitespace() || "'\"`=:;,&|()<>{[!".contains(b));
        if starts && at >= lbo.map_or(0, str::len) {
            let quoted = matches!(before, Some('\'' | '"'));
            if let Some(length) = leads_to(&command[at..], quoted, checkout) {
                return Some(&command[at..at + length]);
            }
        }
        before = Some(c);
    }
    None
}

/// The length of the path at the start of `text`, up to the checkout; None when it does not lead into it. Where a path
/// with a space ends cannot be known, so each possible end is tried; no existing folder is reached by a wrong one.
fn leads_to(text: &str, quoted: bool, checkout: (u64, u64)) -> Option<usize> {
    let home = ["~", "$HOME", "${HOME}"].into_iter().find(|home| text.strip_prefix(home).is_some_and(|rest| rest.starts_with('/')));
    let mut path = if home.is_some() { std::env::var("HOME").ok()? } else { String::new() };
    let skipped = home.map_or(0, str::len);
    if !text[skipped..].starts_with('/') {
        return None;
    }
    let mut found = None;
    let mut chars = text[skipped..].char_indices().peekable();
    loop {
        let next = chars.next();
        let may_end = match next {
            None => true,
            Some((_, '\\')) => matches!(chars.peek(), Some((_, '\'' | '"' | '\n'))),
            Some((_, c)) if c.is_whitespace() => !quoted,
            Some((_, c)) => "/'\"`;&|()<>:,=]}*?".contains(c),
        };
        if may_end && !path.is_empty() {
            let folder = Path::new(&path);
            if identity(folder) == Some(checkout) {
                found = found.or(Some(next.map_or(text.len(), |(at, _)| skipped + at)));
            } else if found.is_some() {
                let of_a_tool = folder.ends_with(".claude") || folder.ends_with(".agents");
                if (of_a_tool && folder.parent().and_then(identity) == Some(checkout)) || folder.join(".git").exists() {
                    return None;
                }
            }
            if matches!(next, Some((_, '/'))) && !folder.is_dir() {
                return found; // nothing below it exists either
            }
        }
        match next {
            None => return found,
            Some((_, '\\')) => path.extend(chars.next().map(|(_, c)| c)),
            Some((_, c)) => path.push(c),
        }
    }
}

/// What makes two paths the same folder, whatever they are called.
fn identity(path: &Path) -> Option<(u64, u64)> {
    fs::metadata(path).ok().map(|found| (found.dev(), found.ino()))
}

#[cfg(test)]
mod tests {
    use super::shared;

    #[test]
    fn overlap_is_seen_in_both_orders() {
        let cases = [
            ("src/a/**", "src/a/x.swift", true),
            ("src/a", "src/a/x.swift", true),
            ("src/a/", "src/a", true),
            ("src/a/x.swift", "src/a/x.swift", true),
            ("**", "docs/x.md", true),
            ("*.md", "src/x.swift", true), // refused although safe
            ("./src/a/x.swift", "src/a/*", true),
            ("src/a?.swift", "src/ab.swift", true),
            ("src/[ab].swift", "src/a.swift", true),
            ("src/a/**", "src/b/**", false),
            ("src/a/x.swift", "src/a/y.swift", false),
            ("Tests/**", "src/**", false),
        ];
        for (a, b, expected) in cases {
            for (ours, theirs) in [(a, b), (b, a)] {
                let found = shared(&[ours.to_string()], &[theirs.to_string()]);
                assert_eq!(!found.is_empty(), expected, "{ours} and {theirs}");
            }
        }
        assert!(shared(&[], &["src/**".to_string()]).is_empty());
    }
}
