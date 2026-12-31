//! Whether a process still runs, for the lock and for running checks.

use std::process::{Command, Stdio};

/// True only when the system says that there is no such process. A sandbox may refuse to signal one that lives
/// ("Operation not permitted"), and what cannot be asked counts as alive too: the other mistake loses work.
/// The shell has `kill` built in, so no such program is needed; asking the system directly needs `unsafe` code or
/// another package. lbo.sh has the same rule in `gone`.
pub fn is_gone(pid: &str) -> bool {
    let answer = Command::new("sh").args(["-c", "kill -0 \"$1\"", "sh", pid]).env("LC_ALL", "C").stdin(Stdio::null()).output();
    answer.is_ok_and(|answer| !answer.status.success() && String::from_utf8_lossy(&answer.stderr).contains("No such process"))
}
