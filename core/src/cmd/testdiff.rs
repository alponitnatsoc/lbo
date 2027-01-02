//! `lbo testdiff [task|_int|all]`: assertions and tests that existed before and were changed or removed, and early exits or
//! skips added to a test file that existed. Added tests are not listed. Those already in place when decision <feature>-testdiff said APPROVE are not asked about again. Other
//! changed lines of a test (waits, setup) are listed too, but need no yes. Lines are bytes, compared as in the C locale.

use std::collections::HashMap;
use std::process::{ExitCode, Stdio};

use super::changes::Work;
use crate::context::Ctx;
use crate::out::Out;
use crate::{Failure, git};

type Bytes = Vec<u8>;

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let work = Work::read(ctx.project()?)?;
    if work.id.is_empty() {
        return Err(Failure::new(1, "no active feature"));
    }
    let integration = work.integration();
    let mut from = String::new();
    let which = args.first().map_or("", String::as_str);
    let (range, end) = match which {
        "" | "_int" => (format!("{integration}~1..{integration}"), integration.clone()), // a serial task commits there
        "all" => {
            if work.is_commit(&integration) {
                from = work.start_of(&integration);
            }
            (format!("{from}...{integration}"), integration.clone())
        }
        task => {
            let branch = work.branch_of(&work.worktree_of(task));
            (format!("{integration}...{branch}"), branch)
        }
    };
    // git's error would look like "no test was changed".
    if !work.is_commit(&end) {
        return Err(Failure::new(1, format!("no branch {end}; usage: lbo.sh testdiff [<task>|_int|all]")));
    }
    let all = changed(&work, &range);
    let marked = |mark: &[u8]| all.iter().filter_map(|line| line.strip_prefix(mark).map(<[u8]>::to_vec)).collect::<Vec<Bytes>>();
    let (mut asked, rest) = (marked(b"! "), marked(b"- "));
    let others = |out: &mut Out| {
        if rest.is_empty() {
            return;
        }
        out.say(format!("other changed lines in existing tests (waits, setup): {}. They need no yes; name them in the report:", rest.len()));
        for line in rest.iter().take(20) {
            out.raw("  ");
            out.bytes(line);
            out.raw("\n");
        }
    };
    if asked.is_empty() {
        if rest.is_empty() {
            out.say("none: no existing test line was removed or changed");
        } else {
            out.say("none: no existing assertion or test was removed or changed");
            others(out);
        }
        return Ok(ExitCode::SUCCESS);
    }
    let ok = work.approved(ctx, "testdiff")?;
    if !ok.is_empty() && work.holds(&ok, &integration) {
        take_out(&work, &mut asked, &ok, &end, (which == "all").then_some(from.as_str()));
        if asked.is_empty() {
            out.say(format!("none new: every changed assertion or test was approved in decision {}-testdiff, {}", work.id, work.yes_by("testdiff")?));
            others(out);
            return Ok(ExitCode::SUCCESS);
        }
    }
    for line in &asked {
        out.bytes(line);
        out.raw("\n");
    }
    out.say(format!(
        "TEST CHANGES: {} line(s) removed, changed or switched off in existing assertions or tests; the person must approve them (record it as decision {}-testdiff, beginning APPROVE)",
        asked.len(),
        work.id
    ));
    others(out);
    Ok(ExitCode::from(1))
}

/// Leaves only what was not there yet at the yes. `from` is where the whole requirement began, when all of it is asked about.
fn take_out(work: &Work, asked: &mut Vec<Bytes>, yes: &str, end: &str, from: Option<&str>) {
    if work.holds(end, yes) {
        asked.clear();
    } else if let Some(from) = from {
        let mut seen: HashMap<Bytes, usize> = HashMap::new();
        for line in changed(work, &format!("{from}...{yes}")) {
            if let Some(line) = line.strip_prefix(b"! ") {
                *seen.entry(line.to_vec()).or_default() += 1;
            }
        }
        asked.retain(|line| match seen.get_mut(line) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        });
    }
}

/// Did the requirement change assertions or tests, and is the yes that was given at this commit to all of them?
pub fn rests_on(work: &Work, yes: &str) -> bool {
    let integration = work.integration();
    let from = work.start_of(&integration);
    let mut asked: Vec<Bytes> = changed(work, &format!("{from}...{integration}")).iter().filter_map(|line| line.strip_prefix(b"! ").map(<[u8]>::to_vec)).collect();
    if asked.is_empty() || yes.is_empty() || !work.holds(yes, &integration) {
        return false;
    }
    take_out(work, &mut asked, yes, &integration, Some(&from));
    asked.is_empty()
}

fn printed(work: &Work, args: &[&str], loud: bool) -> Bytes {
    let mut command = git::command(&work.project.root, args);
    command.stderr(if loud { Stdio::inherit() } else { Stdio::null() });
    command.output().map(|answer| answer.stdout).unwrap_or_default()
}

/// The commit the left side of a range stands for.
fn old_side(work: &Work, range: &str) -> String {
    match range.split_once("...") {
        Some((a, b)) => git::read(&work.project.root, &["merge-base", a, b]).unwrap_or_default(),
        None => range.split_once("..").map_or(range, |(a, _)| a).to_string(),
    }
}

/// "! file: line" for a removed line of an assertion or a test, "- file: line" for another one of a test file.
fn changed(work: &Work, range: &str) -> Vec<Bytes> {
    let args = [
        "-c", "core.quotePath=false", "diff", "-U0", "--no-renames", "--no-ext-diff", "--no-color",
        "--src-prefix=a/", "--dst-prefix=b/", "--diff-filter=MD", range,
    ];
    let diff = printed(work, &args, true);
    let old = old_side(work, range);
    let show = |file: &[u8]| printed(work, &["show", &format!("{old}:{}", String::from_utf8_lossy(file))], false);
    removed(&diff, show)
}

fn records(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let text = text.strip_suffix(b"\n").unwrap_or(text);
    text.split(|byte| *byte == b'\n').take(if text.is_empty() { 0 } else { usize::MAX })
}

fn trimmed(mut x: &[u8]) -> &[u8] {
    while let [b' ' | b'\t', rest @ ..] = x {
        x = rest;
    }
    while let [rest @ .., b' ' | b'\t'] = x {
        x = rest;
    }
    x
}

/// `@@ -12,3 +14 @@`: the start and count of a side.
fn side(field: Option<&[u8]>) -> (i64, i64) {
    let field = String::from_utf8_lossy(field.unwrap_or_default()).into_owned();
    let (start, count) = field.split_once(',').map_or((field.as_str(), None), |(start, count)| (start, Some(count)));
    let number = |text: &str| text.trim_start_matches(['-', '+']).parse::<i64>().unwrap_or(0);
    (number(start), count.map_or(1, number))
}

/// The removed lines of a diff's test files that were not added again in the same file. `show` gives a file as it was.
fn removed(diff: &[u8], show: impl Fn(&[u8]) -> Bytes) -> Vec<Bytes> {
    let mut file = Bytes::new();
    let (mut test, mut known) = (false, false);
    let mut hot: Vec<bool> = Vec::new();
    let (mut minus, mut plus, mut at) = (0i64, 0i64, 0i64);
    let mut gone: Vec<(Bytes, Bytes, bool)> = Vec::new();
    let mut added: HashMap<(Bytes, Bytes), usize> = HashMap::new();
    let mut off: Vec<(Bytes, Bytes)> = Vec::new();
    for line in records(diff) {
        if minus > 0 && line.starts_with(b"-") {
            minus -= 1;
            at += 1;
            let x = line.get(1..).unwrap_or_default();
            if test && x.iter().any(|c| !matches!(c, b' ' | b'\t')) {
                let marked = !known || usize::try_from(at - 1).ok().and_then(|i| hot.get(i)).copied().unwrap_or(false);
                gone.push((file.clone(), x.to_vec(), marked));
            }
        } else if plus > 0 && line.starts_with(b"+") {
            plus -= 1;
            if test {
                let text = trimmed(line.get(1..).unwrap_or_default());
                *added.entry((file.clone(), text.to_vec())).or_default() += 1;
                if switches_off(&text.to_ascii_lowercase()) || (is_shell(&file) && leaves(text)) {
                    off.push((file.clone(), text.to_vec()));
                }
            }
        } else if line.starts_with(b"--- ") {
            let name = line.get(6..).unwrap_or_default();
            file = name.strip_suffix(b"\t").unwrap_or(name).to_vec();
            test = is_test_file(&file.to_ascii_lowercase());
            if test {
                (hot, known) = look(&show(&file));
            }
        } else if line.starts_with(b"@@ ") {
            let mut fields = line.split(|byte| matches!(byte, b' ' | b'\t')).filter(|field| !field.is_empty()).skip(1);
            let (start, count) = side(fields.next());
            at = start - 1;
            minus = count;
            plus = side(fields.next()).1;
        }
    }
    // One that was there already, and only moved, switches nothing off now.
    let mut before: HashMap<(Bytes, Bytes), usize> = HashMap::new();
    for (file, text, _) in &gone {
        *before.entry((file.clone(), trimmed(text).to_vec())).or_default() += 1;
    }
    off.retain(|line| match before.get_mut(line) {
        Some(count) if *count > 0 => {
            *count -= 1;
            false
        }
        _ => true,
    });
    let mut out = Vec::new();
    for (file, text, marked) in gone {
        if let Some(count) = added.get_mut(&(file.clone(), trimmed(&text).to_vec())).filter(|count| **count > 0) {
            *count -= 1; // the same line added back in the same file was only moved
            continue;
        }
        let mut line = if marked { b"! ".to_vec() } else { b"- ".to_vec() };
        line.extend(file);
        line.extend(b": ");
        line.extend(text);
        out.push(line);
    }
    for (file, text) in off {
        out.push([&b"! "[..], &file, b": added: ", &text].concat());
    }
    out
}

/// `x` is in lower case, without blanks around it: it ends a test early, skips one or hides its failure.
fn switches_off(x: &[u8]) -> bool {
    if [&b"//"[..], b"/*", b"* ", b"# "].iter().any(|p| x.starts_with(p)) {
        return false;
    }
    let anywhere = [
        &b"exit(0)"[..], b".skip(", b".skip ", b".only(", b".todo(", b"|| true", b"|| :", b"set +e", b"@skip", b"mark.skip", b"mark.xfail",
        b"#[ignore", b"[ignore", b"@disabled", b"@ignore", b"xctskip", b"skiptest", b"skipif", b"expectedfailure",
    ];
    if matches!(x, b"exit" | b"exit;" | b"return" | b"return;") || anywhere.iter().any(|part| has(x, part)) {
        return true;
    }
    suffixes(x).any(|(at, rest)| {
        let bounded = at.checked_sub(1).and_then(|i| x.get(i)).is_none_or(|c| !word_byte(*c) && *c != b'.');
        bounded
            && (rest.strip_prefix(b"exit 0").is_some_and(|after| after.first().is_none_or(|c| !word_byte(*c)))
                || [&b"xit("[..], b"t.skip", b"xtest(", b"xdescribe(", b"fit(", b"fdescribe("].iter().any(|word| rest.starts_with(word)))
    })
}

/// By its name: in other languages `return 0` is what a function gives.
fn is_shell(file: &[u8]) -> bool {
    let name = file.rsplit(|byte| *byte == b'/').next().unwrap_or_default();
    !name.contains(&b'.') || [&b".sh"[..], b".bash", b".bats", b".zsh"].iter().any(|ending| name.ends_with(ending))
}

/// A line of a shell script that ends a test as if it had passed: `return 0` or `exit 0` anywhere, or either without a
/// number where the line begins.
fn leaves(x: &[u8]) -> bool {
    !x.starts_with(b"#") && suffixes(x).any(|(at, rest)| {
        let bounded = at.checked_sub(1).and_then(|i| x.get(i)).is_none_or(|c| !word_byte(*c) && !matches!(c, b'.' | b'-' | b'$'));
        let Some(after) = [&b"return"[..], b"exit"].iter().find_map(|word| rest.strip_prefix(*word)).filter(|_| bounded) else { return false };
        let value = after.get(skip_to(after)..).unwrap_or_default();
        let ends = |text: &[u8]| text.first().is_none_or(|c| matches!(c, b' ' | b'\t' | b';' | b'#' | b'}' | b')' | b'&' | b'|'));
        if after.len() > value.len() && value.strip_prefix(b"0").is_some_and(ends) {
            return true;
        }
        at == 0 && ends(after) && (value.is_empty() || matches!(value.first(), Some(b';' | b'#')))
    })
}

fn skip_to(x: &[u8]) -> usize {
    x.iter().take_while(|c| matches!(c, b' ' | b'\t')).count()
}

pub fn is_test_file(path: &[u8]) -> bool {
    let mut parts: Vec<&[u8]> = path.split(|byte| *byte == b'/').collect();
    let name = parts.pop().unwrap_or_default();
    parts.iter().any(|part| matches!(*part, b"test" | b"tests" | b"spec" | b"specs" | b"__tests__")) || has(name, b"test") || has(name, b"spec")
}

/// Which lines of the old file belong to an assertion or a test, and whether any was recognised. An assertion goes on
/// until its brackets are closed.
fn look(text: &[u8]) -> (Vec<bool>, bool) {
    let mut hot = Vec::new();
    let (mut open, mut last, mut any) = (0.0f64, false, false);
    for x in records(text) {
        let lower = x.to_ascii_lowercase();
        let start = skip(&lower, b" \t");
        let mut here = false;
        if open > 0.0 || (last && [&b"."[..], b"?", b":", b"&&", b"||"].iter().any(|p| start.starts_with(p))) {
            here = true;
            open += depth(x);
        } else if [&b"//"[..], b"/*", b"*", b"# "].iter().any(|p| start.starts_with(p)) {
            // a comment
        } else if declares(&lower) {
            here = true;
            any = true;
        } else if asserts(&lower) {
            here = true;
            any = true;
            open = depth(x);
        }
        if open < 0.0 {
            open = 0.0;
        }
        last = here;
        if last && open == 0.0 && x.ends_with(b"\\") {
            open = 0.5;
        } else if open == 0.5 {
            open = 0.0;
        }
        hot.push(here);
    }
    (hot, any)
}

fn has(x: &[u8], part: &[u8]) -> bool {
    x.windows(part.len()).any(|window| window == part)
}

/// What is left after the leading characters of `set`.
fn skip<'a>(x: &'a [u8], set: &[u8]) -> &'a [u8] {
    let end = x.iter().position(|c| !set.contains(c)).unwrap_or(x.len());
    x.get(end..).unwrap_or_default()
}

/// The leading run of characters that pass, and what follows.
fn run_of(x: &[u8], passes: impl Fn(u8) -> bool) -> (&[u8], &[u8]) {
    x.split_at(x.iter().position(|c| !passes(*c)).unwrap_or(x.len()))
}

fn suffixes(x: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    (0..x.len()).map(|at| (at, x.get(at..).unwrap_or_default()))
}

fn word_byte(c: u8) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'
}

/// `x` is in lower case: a test, or a group of tests.
fn declares(x: &[u8]) -> bool {
    if [&b"test.settimeout"[..], b"test.slow", b"test.use", b"test.before", b"test.after"].iter().any(|p| has(x, p)) {
        return false;
    }
    let called = [&b"it"[..], b"test", b"tests", b"describe", b"context", b"specify", b"scenario", b"suite", b"testcase", b"test_case"];
    let declaring = [&b"func"[..], b"fn", b"def", b"fun", b"void", b"function", b"class", b"struct", b"sub", b"proc"];
    let annotated = [&b"test"[..], b"fact", b"theory", b"suite", b"disabled", b"ignore", b"parameterized"];
    for (at, rest) in suffixes(x) {
        let bounded = at.checked_sub(1).and_then(|i| x.get(i)).is_none_or(|c| !word_byte(*c) && *c != b'.');
        if bounded {
            for word in called {
                if let Some(after) = rest.strip_prefix(word) {
                    let after = run_of(after, |c| c.is_ascii_lowercase() || c == b'.').1;
                    if matches!(skip(after, b" \t").first(), Some(b'(' | b'\'' | b'"' | b'{')) {
                        return true;
                    }
                }
            }
        }
        for word in declaring {
            if let Some(after) = rest.strip_prefix(word).filter(|after| matches!(after.first(), Some(b' ' | b'\t'))) {
                let after = skip(after, b" \t");
                let after = after.strip_prefix(b"`").or_else(|| after.strip_prefix(b"\"")).unwrap_or(after);
                let name = run_of(after, word_byte).0;
                if has(name, b"test") || has(name, b"spec") || has(name, b"should") {
                    return true;
                }
            }
        }
        if let Some(after) = rest.strip_prefix(b"@").or_else(|| rest.strip_prefix(b"#")) {
            let after = after.strip_prefix(b"!").unwrap_or(after);
            let after = after.strip_prefix(b"[").unwrap_or(after);
            let name = run_of(after, |c| c.is_ascii_lowercase() || c == b'_' || c == b':').0;
            if annotated.iter().any(|word| has(name, word)) {
                return true;
            }
        }
    }
    let start = skip(x, b" \t");
    let (name, after) = run_of(start, word_byte);
    if has(name, b"test") && skip(after, b" \t").starts_with(b"()") {
        return true;
    }
    let steps = [&b"given"[..], b"when", b"then", b"and", b"but", b"scenario", b"scenario outline", b"example", b"examples"];
    steps.iter().any(|step| start.strip_prefix(*step).is_some_and(|after| matches!(after.first(), Some(b' ' | b':'))))
}

fn asserts(x: &[u8]) -> bool {
    let anywhere = [
        &b"assert"[..], b"expect", b"should", b"verif", b"xctunwrap", b"xctskip", b"raises", b"throws", b"fail", b"match", b"snapshot",
        b"golden", b"panic", b"#require", b"t.error", b"t.fatal",
    ];
    if anywhere.iter().any(|part| has(x, part)) {
        return true;
    }
    let first = [&b"check"[..], b"ensure", b"must", b"is", b"isnt", b"ok", b"no", b"not_ok", b"same", b"equal", b"refute"];
    let (name, after) = run_of(skip(x, b" \t"), |c| c.is_ascii_lowercase() || c == b'_');
    if first.iter().any(|word| name.starts_with(word)) && matches!(after.first(), Some(b' ' | b'\t' | b'(')) {
        return true;
    }
    suffixes(x).any(|(_, rest)| {
        let required = rest.strip_prefix(b"require").is_some_and(|after| run_of(after, |c| c.is_ascii_lowercase()).1.starts_with(b"."));
        let ends = rest.strip_prefix(b"||").or_else(|| rest.strip_prefix(b"&&")).is_some_and(|after| {
            let after = skip(after, b" \t");
            [&b"exit"[..], b"return", b"die", b"false", b"{"].iter().any(|word| after.starts_with(word))
        });
        required || ends
    })
}

/// Brackets opened minus brackets closed, outside quoted text.
fn depth(x: &[u8]) -> f64 {
    let mut plain = Bytes::new();
    let mut bytes = x.iter();
    while let Some(&c) = bytes.next() {
        if c != b'\\' || bytes.next().is_none() {
            plain.push(c);
        }
    }
    let mut rest = plain.as_slice();
    let mut depth = 0i32;
    while let Some((&c, after)) = rest.split_first() {
        rest = after;
        match c {
            b'"' | b'\'' => {
                if let Some(end) = after.iter().position(|other| *other == c) {
                    rest = after.get(end + 1..).unwrap_or_default();
                }
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    f64::from(depth)
}
