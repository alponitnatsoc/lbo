//! Starting other programs (git, claude, codex, graphify, bash, ps), and whether a process still runs.

use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::{lock, model, sys};

/// Every program lbo starts is made here: it shares the state lock held by this command, and reads the same defaults.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    if let Some(holder) = lock::held_by_us() {
        command.env("LBO_LOCK", holder);
    }
    if let Some(defaults) = model::config_defaults() {
        command.env("LBO_CONFIG_DEFAULTS", defaults);
    }
    if let Some(common) = crate::git::pinned() {
        command.env(crate::git::DRIVER, common);
    }
    command
}

/// The exit code as a shell gives it: 128 + the signal for a program that a signal ended.
pub fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// What a command wrote, without the line ends after it, as `$(...)` gives it; None when it could not run or failed.
/// Its error output is dropped (`2>/dev/null`) and it reads nothing.
pub fn read(command: &mut Command) -> Option<String> {
    let answer = command.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string();
    answer.status.success().then_some(text)
}

/// `command -v`: where a program of this name is on the PATH.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|folder| folder.join(name)).find(|file| {
        file.metadata().is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
    })
}

/// How a command with a deadline ended, and what it wrote until then.
pub struct Within {
    /// Its exit code; 124 past the deadline, 125 ended by a signal, 127 not started, 130 lbo was told to stop.
    pub code: i32,
    pub output: Vec<u8>,
}

/// Runs a command that must answer within `limit`, in a process group of its own, which is killed as a whole when the
/// time is up or lbo is interrupted. "Answered" means its output closed, so a child it left behind cannot hold lbo.
/// It reads nothing; its error output joins the output or is dropped.
pub fn output_within(command: &mut Command, limit: Duration, with_errors: bool) -> Within {
    let not_started = Within { code: 127, output: Vec::new() };
    let Ok((mut reader, writer)) = std::io::pipe() else { return not_started };
    let errors = if with_errors { writer.try_clone().map(Stdio::from) } else { Ok(Stdio::null()) };
    let Ok(errors) = errors else { return not_started };
    command.stdin(Stdio::null()).stdout(writer).stderr(errors).process_group(0);
    let _catch = sys::catch(&[sys::SIGINT, sys::SIGTERM, sys::SIGHUP]);
    let Ok(mut child) = command.spawn() else { return not_started };
    command.stdout(Stdio::null()).stderr(Stdio::null()); // drop our ends of the pipe, or it never closes
    let (send, receive) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        let mut piece = [0; 4096];
        while let Ok(count @ 1..) = reader.read(&mut piece) {
            if send.send(piece.get(..count).unwrap_or_default().to_vec()).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + limit;
    let mut output = Vec::new();
    let mut closed = false;
    let group = child_group(child.id());
    let stop = |code| {
        let _ = sys::kill_group(group, sys::SIGKILL);
        code
    };
    let code = loop {
        if sys::caught().is_some() {
            break stop(130);
        }
        if Instant::now() >= deadline {
            break stop(124);
        }
        if closed {
            match child.try_wait() {
                Ok(Some(status)) => break status.code().unwrap_or(125),
                Ok(None) => thread::sleep(Duration::from_millis(10)),
                Err(_) => break 125,
            }
        } else {
            match receive.recv_timeout(Duration::from_millis(20)) {
                Ok(piece) => output.extend(piece),
                Err(mpsc::RecvTimeoutError::Disconnected) => closed = true,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    };
    let _ = child.wait();
    Within { code, output }
}

fn child_group(pid: u32) -> i32 {
    i32::try_from(pid).unwrap_or(0) // 0 is refused by kill_group
}

/// True only when the system says that there is no such process. A sandbox may refuse to signal one that lives
/// ("Operation not permitted"), and what cannot be asked counts as alive too: the other mistake loses work.
pub fn is_gone(pid: &str) -> bool {
    pid.trim().parse().is_ok_and(sys::no_such_process)
}
