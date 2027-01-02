//! The locks a front-end command holds until it ends (`lock` in lbo.sh, and the controller's own). The rules are in
//! `store::take_lock`. A command that is killed leaves its link; the next one sees that its holder is gone.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::{Failure, store};

struct Held {
    home: PathBuf,
    /// The state lock: programs started from here, and `Store` in this process, work under it (LBO_LOCK).
    shared: bool,
}

static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

fn held() -> std::sync::MutexGuard<'static, Vec<Held>> {
    HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn take(home: &Path, shared: bool) -> Result<(), Failure> {
    if held().iter().any(|lock| lock.home == home) {
        return Ok(());
    }
    if store::take_lock(home, std::process::id(), store::patience())? {
        held().push(Held { home: home.to_path_buf(), shared });
    }
    Ok(())
}

/// The state lock of this home, held until the command ends; one command at a time may change the state files.
pub fn state(home: &Path) -> Result<(), Failure> {
    take(home, true)
}

/// A lock that only keeps a second command of the same kind out, such as `<state>/controller/.lock`.
pub fn other(folder: &Path) -> Result<(), Failure> {
    take(folder, false)
}

/// `busy` in lbo.sh: a living command holds the state lock, so what looks unfinished may be under way.
pub fn busy(home: &Path) -> bool {
    fs::read_link(home.join(".lock")).is_ok_and(|pid| !crate::process::is_gone(&pid.to_string_lossy()))
}

/// What LBO_LOCK is for the programs this command starts, when it took the state lock itself.
pub fn held_by_us() -> Option<String> {
    held().iter().any(|lock| lock.shared).then(|| std::process::id().to_string())
}

/// The holder whose lock on this home counts as ours: this process, or the command that started it.
pub fn shared_with_caller(home: &Path) -> Option<String> {
    if held().iter().any(|lock| lock.shared && lock.home == home) {
        return Some(std::process::id().to_string());
    }
    std::env::var("LBO_LOCK").ok()
}

/// How many locks are held, for `release_since`.
pub fn count() -> usize {
    held().len()
}

/// Runs something slow without the locks held, and takes them again.
pub fn while_released<T>(run: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    let were: Vec<(PathBuf, bool)> = held().iter().map(|lock| (lock.home.clone(), lock.shared)).collect();
    release_all();
    let result = run();
    for (home, shared) in were {
        take(&home, shared)?;
    }
    result
}

/// Called by the front end as the command ends.
pub fn release_all() {
    release_since(0);
}

/// Releases the locks taken after `count` of them were held, as the end of a command called by another one did.
pub fn release_since(count: usize) {
    let own = std::process::id().to_string();
    let mut locks = held();
    let from = count.min(locks.len());
    for lock in locks.drain(from..) {
        let link = lock.home.join(".lock");
        if fs::read_link(&link).is_ok_and(|holder| holder.to_string_lossy() == own) {
            let _ = fs::remove_file(link);
        }
    }
}
