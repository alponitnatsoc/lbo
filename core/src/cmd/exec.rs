//! `lbo exec [-n times] [--max min] [--quiet min] <log-name> <command>`

use std::path::Path;
use std::process::ExitCode;

use crate::Failure;
use crate::context::Ctx;
use crate::exec::{self, Request};
use crate::out::Out;

const USAGE: &str = "usage: lbo.sh exec [-n times] [--max min] [--quiet min] <log-name> <command>";

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    run_in(ctx, Path::new("."), args, out)
}

/// `(cd <folder> && lbo.sh exec <args>)`.
pub fn run_in(ctx: &Ctx, folder: &Path, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    ctx.config()?; // before anything about the words, as in the shell
    let usage = || Failure::new(1, USAGE);
    let (mut times, mut max, mut quiet) = (None, None, None);
    let mut words = args;
    while let Some((option, rest)) = words.split_first() {
        let value = match option.as_str() {
            "-n" => &mut times,
            "--max" => &mut max,
            "--quiet" => &mut quiet,
            _ => break,
        };
        let (given, rest) = rest.split_first().filter(|(given, _)| !given.is_empty()).ok_or_else(usage)?;
        *value = Some(given);
        words = rest;
    }
    let (name, command) = words.split_first().filter(|(name, rest)| !name.is_empty() && !rest.is_empty()).ok_or_else(usage)?;
    // At most nine digits, without a leading zero.
    let number = |text: Option<&String>| -> Result<Option<u32>, Failure> {
        let Some(text) = text else { return Ok(None) };
        let digits = text.len() <= 9 && !text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| text.parse().ok()).flatten().map(Some).ok_or_else(usage)
    };
    let request = Request {
        folder,
        times: number(times)?.unwrap_or(1),
        max: number(max)?.map(i64::from),
        quiet: number(quiet)?.map(i64::from),
        name,
        command: &command.join(" "),
        purpose: None,
    };
    exec::run(ctx, &request, out).map(ExitCode::from)
}
