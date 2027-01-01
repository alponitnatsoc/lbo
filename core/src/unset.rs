//! `unset_in` of lbo.sh: the names a command expands as `$NAME` or `${NAME}` that neither the environment nor the
//! command sets. Quotes decide what the shell expands, so they are followed: N code, D "...", B `...`, E ${...}. It
//! names nothing when it is not sure: here-documents, `case`, and commands that can set a variable out of sight. Code
//! for another shell, inside single quotes, is not looked at. A name the command also uses in another way (NAME=, for
//! NAME, ${NAME:-x}) is handled there.

/// The names that only the environment could set, in the order the command first expands them.
pub fn expanded(command: &str) -> Vec<String> {
    let mut text = command.as_bytes().to_vec();
    text.push(b'\n');
    if unsure(&text) {
        return Vec::new();
    }
    let found = scan(&text).unwrap_or_default();
    found.into_iter().filter(|name| !used_otherwise(&text, name)).filter_map(|name| String::from_utf8(name).ok()).collect()
}

/// Names the shell sets itself.
pub fn set_by_the_shell(name: &str) -> bool {
    matches!(name, "REPLY" | "MAPFILE" | "OPTARG" | "OLDPWD" | "PIPESTATUS" | "FUNCNAME" | "COPROC") || name.starts_with("BASH_")
}

fn word(byte: Option<&u8>) -> bool {
    byte.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

fn from(text: &[u8], at: usize) -> &[u8] {
    text.get(at..).unwrap_or_default()
}

fn before(text: &[u8], at: usize) -> Option<&u8> {
    at.checked_sub(1).and_then(|i| text.get(i))
}

fn positions<'a>(text: &'a [u8], part: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    (0..text.len()).filter(move |&i| from(text, i).starts_with(part))
}

fn unsure(text: &[u8]) -> bool {
    if positions(text, b"<<").next().is_some() || positions(text, b"$'").next().is_some() {
        return true;
    }
    // (^|no)(esac|source|eval)no
    let hidden = [&b"esac"[..], b"source", b"eval"].iter().any(|key| {
        positions(text, key).any(|i| !word(before(text, i)) && text.get(i + key.len()).is_some() && !word(text.get(i + key.len())))
    });
    // A `.` command: (^|[;&|({!\n]|then|do|else)[ \t]*\.[ \t]
    let dot = positions(text, b".").any(|i| {
        if !matches!(text.get(i + 1), Some(b' ' | b'\t')) {
            return false;
        }
        let mut head = text.get(..i).unwrap_or_default();
        while let Some((b' ' | b'\t', rest)) = head.split_last() {
            head = rest;
        }
        head.last().is_none_or(|b| b";&|({!\n".contains(b)) || [&b"then"[..], b"do", b"else"].iter().any(|k| head.ends_with(k))
    });
    hidden || dot
}

/// The length of the name at the start of the text; 0 when there is none.
fn name_length(text: &[u8]) -> usize {
    if !text.first().is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_') {
        return 0;
    }
    text.iter().take_while(|b| word(Some(b))).count()
}

/// The names expanded outside single quotes; None when the quoting does not add up.
fn scan(text: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut stack = vec![b'N'];
    let mut found: Vec<Vec<u8>> = Vec::new();
    let mut i = 0;
    while let Some(&c) = text.get(i) {
        let rest = from(text, i + 1);
        let top = stack.last().copied().unwrap_or(0);
        let code = top == b'N' || top == b'B';
        let mut name: &[u8] = b"";
        // E after D: a single quote is an ordinary character in "${...}".
        let quoted_braces = top == b'E' && stack.iter().rev().find(|&&b| b != b'E') == Some(&b'D');
        match c {
            b'\\' => i += 1,
            b'\'' if top != b'D' && !quoted_braces => i += rest.iter().position(|&b| b == b'\'')? + 1,
            b'"' if top == b'D' => drop(stack.pop()),
            b'"' => stack.push(b'D'),
            b'`' if top == b'B' => drop(stack.pop()),
            b'`' => stack.push(b'B'),
            b'#' if code && before(text, i).is_none_or(|b| b" \t\n;&|(".contains(b)) => {
                i += rest.iter().position(|&b| b == b'\n').map_or(0, |at| at + 1);
            }
            b'(' if code => stack.push(b'N'),
            b')' if code => {
                if top == b'B' || stack.len() == 1 {
                    return None;
                }
                stack.pop();
            }
            b'}' if top == b'E' => drop(stack.pop()),
            b'$' => match rest.split_first() {
                Some((b'(', _)) => {
                    stack.push(b'N');
                    i += 1;
                }
                Some((b'{', inside)) => {
                    let length = name_length(inside);
                    if length > 0 && inside.get(length) == Some(&b'}') {
                        name = inside.get(..length).unwrap_or_default();
                        i += length + 2;
                    } else {
                        stack.push(b'E');
                        i += 1;
                    }
                }
                _ => {
                    let length = name_length(rest);
                    name = rest.get(..length).unwrap_or_default();
                    i += length;
                }
            },
            _ => {}
        }
        if !name.is_empty() && !stack.contains(&b'E') && !found.iter().any(|n| n == name) {
            found.push(name.to_vec());
        }
        i += 1;
    }
    (stack == *b"N").then_some(found)
}

/// Replaces each match, from the left, by a space; `matched` gives the length of a match that starts here.
fn blank(text: &[u8], matched: impl Fn(&[u8], usize) -> Option<usize>) -> Vec<u8> {
    let mut left = Vec::new();
    let mut i = 0;
    while let Some(&byte) = text.get(i) {
        match matched(text, i) {
            Some(length) => {
                left.push(b' ');
                i += length;
            }
            None => {
                left.push(byte);
                i += 1;
            }
        }
    }
    left
}

/// `NAME` followed by a character that is no part of a name, or `{NAME}`: its length.
fn reference(text: &[u8], name: &[u8]) -> Option<usize> {
    if let Some(rest) = text.strip_prefix(name) {
        return rest.first().filter(|b| !word(Some(b))).map(|_| name.len() + 1);
    }
    text.strip_prefix(b"{")?.strip_prefix(name)?.starts_with(b"}").then_some(name.len() + 2)
}

/// Does the command use the name other than as `$NAME` and `${NAME}`?
fn used_otherwise(text: &[u8], name: &[u8]) -> bool {
    // NAME=$NAME sets nothing.
    let assigns = |text: &[u8], at: usize| {
        let rest = from(text, at).strip_prefix(name)?.strip_prefix(b"=")?;
        let quote = usize::from(rest.starts_with(b"\""));
        let value = from(rest, quote).strip_prefix(b"$")?;
        Some(name.len() + 1 + quote + 1 + reference(value, name)?)
    };
    let left = blank(text, |text, i| {
        let start = if i == 0 { assigns(text, 0) } else { None };
        start.or_else(|| if word(text.get(i)) { None } else { assigns(text, i + 1).map(|length| length + 1) })
    });
    let left = blank(&left, |text, i| Some(1 + reference(from(text, i).strip_prefix(b"$")?, name)?));
    positions(&left, name).any(|i| !word(before(&left, i)) && left.get(i + name.len()).is_some() && !word(left.get(i + name.len())))
}
