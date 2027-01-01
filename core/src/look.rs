//! The terminal look: colour only on a terminal, and never with NO_COLOR. All empty otherwise.
#![allow(dead_code)] // until the port is complete

use std::io::IsTerminal;

#[derive(Default)]
pub struct Look {
    pub bold: &'static str,
    pub dim: &'static str,
    pub orange: &'static str,
    pub green: &'static str,
    pub yellow: &'static str,
    pub red: &'static str,
    pub cyan: &'static str,
    pub off: &'static str,
}

pub fn look() -> Look {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let dumb = std::env::var("TERM").map_or(true, |term| term.is_empty() || term == "dumb");
    if !std::io::stdout().is_terminal() || set("LBO_PLAIN") || set("NO_COLOR") || dumb {
        return Look::default();
    }
    Look {
        bold: "\x1b[1m",
        dim: "\x1b[2m",
        orange: "\x1b[38;5;208m",
        green: "\x1b[32m",
        yellow: "\x1b[33m",
        red: "\x1b[31m",
        cyan: "\x1b[36m",
        off: "\x1b[0m",
    }
}

const LOGO: &str = r"    __    __
   / /   / /_  ____
  / /   / __ \/ __ \
 / /___/ /_/ / /_/ /
/_____/_.___/\____/
";

pub fn banner(version: &str) -> String {
    let Look { bold, dim, orange, off, .. } = look();
    format!("{orange}{LOGO}{off}{bold}lbo{off} · loop-budgeted orchestration {dim}v{version}{off}\n")
}
