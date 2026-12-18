//! System clock adapter for the [`Clock`] port.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::ports::Clock;

/// [`Clock`] backed by the system time.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock must be after the unix epoch")
            .as_secs()
    }
}
