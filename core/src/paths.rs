//! Whether two pieces of work may write the same files.

/// The entries of `ours` that may name a file an entry of `theirs` names too. It may report a pair that is safe, never
/// miss one that is not: only the part before a wildcard is compared, and one being the start of the other is enough.
pub fn shared(ours: &[String], theirs: &[String]) -> Vec<String> {
    ours.iter().filter(|our| theirs.iter().any(|their| overlaps(our, their))).cloned().collect()
}

/// For each of `sets`, the pairs `[entry, file]` where an entry of the set may name a file that `files` names too.
pub fn pairs(files: &[String], sets: &[Vec<String>]) -> Vec<Vec<[String; 2]>> {
    let of_set = |set: &Vec<String>| set.iter().flat_map(|entry| files.iter().filter(|file| overlaps(entry, file)).map(|file| [entry.clone(), file.clone()])).collect();
    sets.iter().map(of_set).collect()
}

/// A `{a,b}` or `{1..3}` that a shell would expand; a lone `{id}` is a plain name.
pub fn expands(path: &str) -> bool {
    path.match_indices('{').any(|(at, _)| path[at..].split_once('}').is_some_and(|(inside, _)| inside.contains(',') || inside.contains("..")))
}

fn overlaps(a: &str, b: &str) -> bool {
    let ((a, a_open), (b, b_open)) = (fixed_part(a), fixed_part(b));
    if a.is_empty() || b.is_empty() {
        return true;
    }
    if a_open || b_open {
        return a.starts_with(&b) || b.starts_with(&a);
    }
    // Two plain paths: one must be the other or a folder of it; `src/a` is not `src/ab`.
    let (a, b): (Vec<&str>, Vec<&str>) = (a.split('/').collect(), b.split('/').collect());
    a.starts_with(&b) || b.starts_with(&a)
}

/// The part before a wildcard, without empty or "." parts (`src//a.rs` and `src/./a.rs` are `src/a.rs`), and whether a
/// wildcard followed it.
fn fixed_part(pattern: &str) -> (String, bool) {
    let end = pattern.char_indices().find(|&(at, c)| "*?[\\".contains(c) || (c == '{' && expands(&pattern[at..])));
    let fixed = end.map_or(pattern, |(at, _)| &pattern[..at]);
    let parts: Vec<&str> = fixed.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    let wild = end.is_some();
    // Before a wildcard, `lib/` is a folder: it must not match `libx`.
    let slash = wild && fixed.ends_with('/') && !parts.is_empty();
    (parts.join("/") + if slash { "/" } else { "" }, wild)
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
            ("src//a.rs", "src/a.rs", true),
            ("src/./a.rs", "src/a.rs", true),
            ("src/a", "src/ab", false),
            ("./", "src/q", true),
            ("{{name}}/x", "docs/z", false),
            ("docs/{a,b}.md", "docs/a.md", true),
            ("lib/**", "libx/a.rs", false),
            ("lib/**", "lib/a/b.rs", true),
            ("src/a*", "src/ab", true),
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
