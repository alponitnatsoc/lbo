//! Minutes and seconds are different types, so one cannot be used as the other by mistake.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// A length of time in seconds, or a moment as seconds since 1970.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub struct Seconds(pub f64);

/// A length of time in whole minutes.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub struct Minutes(pub i64);

impl Seconds {
    /// The present moment. LBO_NOW fixes it for tests/core.sh.
    pub fn now() -> Seconds {
        let fixed = std::env::var("LBO_NOW").ok().and_then(|text| text.parse().ok());
        Seconds(fixed.unwrap_or_else(|| since_1970(SystemTime::now())))
    }

    pub fn since(self, earlier: Seconds) -> Seconds {
        Seconds(self.0 - earlier.0)
    }

    /// When a file was last modified; None when that cannot be read.
    pub fn modified(path: &Path) -> Option<Seconds> {
        let moment = fs::metadata(path).ok()?.modified().ok()?;
        Some(Seconds(since_1970(moment)))
    }

    pub fn whole(self) -> Seconds {
        Seconds(self.0.floor())
    }

    /// As minutes and seconds: 1m05s.
    pub fn as_clock(self) -> String {
        let seconds = self.0.floor() as i64;
        format!("{}m{:02}s", seconds / 60, seconds % 60)
    }

    pub fn whole_minutes(self) -> Minutes {
        Minutes((self.0 / 60.0).floor() as i64)
    }
}

impl Minutes {
    pub fn in_seconds(self) -> Seconds {
        Seconds(self.0 as f64 * 60.0)
    }
}

fn since_1970(moment: SystemTime) -> f64 {
    match moment.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs_f64(),
        Err(before) => -before.duration().as_secs_f64(),
    }
}
