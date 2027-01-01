//! Running git. A folder of `.` is the current one.
#![allow(dead_code)] // until the port is complete

use std::path::Path;
use std::process::{Command, Output, Stdio};

use crate::Failure;
use crate::process;

/// `git -C <folder> <args>`, to set up further.
pub fn command(folder: &Path, args: &[&str]) -> Command {
    let mut command = process::command("git");
    command.arg("-C").arg(folder).args(args);
    command
}

/// Standard output, without the line ends after it; None when git fails. Its messages are not shown.
pub fn read(folder: &Path, args: &[&str]) -> Option<String> {
    process::read(&mut command(folder, args))
}

/// Whether git succeeds; nothing is shown.
pub fn ok(folder: &Path, args: &[&str]) -> bool {
    let mut command = command(folder, args);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

/// Everything: both outputs and the status, whatever it is.
pub fn output(folder: &Path, args: &[&str]) -> Result<Output, Failure> {
    let answer = command(folder, args).stdin(Stdio::null()).output();
    answer.map_err(|e| Failure::new(127, format!("cannot run git: {e}")))
}

/// As a line of a script under `set -e`: git's messages are shown, and when it fails the command ends with its code and
/// says nothing of its own.
pub fn run(folder: &Path, args: &[&str]) -> Result<String, Failure> {
    let answer = command(folder, args).stderr(Stdio::inherit()).output();
    let answer = answer.map_err(|e| Failure::new(127, format!("cannot run git: {e}")))?;
    if !answer.status.success() {
        return Err(Failure::silent(u8::try_from(process::exit_code(answer.status)).unwrap_or(1)));
    }
    Ok(String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string())
}
