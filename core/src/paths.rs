//! Whether two pieces of work may write the same files.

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
