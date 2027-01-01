//! scripts/config.sh: the user's settings over the installed defaults (the merge is `model::read_config`), and the
//! lock on the generated role files, which belong to the user's home even when project state has its own LBO_HOME.
#![allow(dead_code)] // until the port is complete

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub fn agent_lock_path() -> PathBuf {
    Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".lbo-agents.lock")
}

/// Opens a lock file without emptying it. The lock lasts while the file, or a descriptor a child got of it
/// (`sys::keep_open`), stays open; dropping it lets go.
pub fn lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().append(true).create(true).open(path)
}

/// The shared role-file lock of a driver and its turn; waits for a refresh to end.
pub fn agents_shared() -> io::Result<File> {
    let file = lock_file(&agent_lock_path())?;
    file.lock_shared()?;
    Ok(file)
}

/// The exclusive lock for a refresh; None while anything holds the lock.
pub fn agents_exclusive() -> io::Result<Option<File>> {
    try_exclusive(&agent_lock_path())
}

/// `flock(LOCK_EX | LOCK_NB)` on a file; None when someone else holds it.
pub fn try_exclusive(path: &Path) -> io::Result<Option<File>> {
    let file = lock_file(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}
