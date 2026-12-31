//! The desktop keeps file times as whole seconds since 1970; the file systems use `SystemTime`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `None` also for a time before 1970.
pub fn unix_seconds(time: Option<SystemTime>) -> Option<u64> {
    time?.duration_since(UNIX_EPOCH).ok().map(|since| since.as_secs())
}

/// `None` when the platform cannot hold the time.
pub fn from_unix_seconds(seconds: u64) -> Option<SystemTime> {
    UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}
