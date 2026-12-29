//! Which lost connections are being retried, and how long to wait before each attempt.

use std::{collections::HashMap, time::Duration};

pub const RETRY_DELAYS: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(40),
];

#[derive(Default)]
pub struct ReconnectState {
    pub enabled: bool,
    attempts: HashMap<String, u32>,
}

impl ReconnectState {
    pub fn new(enabled: bool) -> Self {
        Self { enabled, ..Self::default() }
    }

    pub fn attempt(&self, name: &str) -> Option<u32> {
        self.attempts.get(name).copied()
    }

    /// Notes that `attempt` is waiting and returns its delay, or forgets the connection when none are left.
    pub fn schedule(&mut self, name: &str, attempt: u32) -> Option<Duration> {
        let delay = RETRY_DELAYS.get(attempt as usize).copied();
        match delay {
            Some(_) => {
                self.attempts.insert(name.to_string(), attempt);
            }
            None => {
                self.forget(name);
            }
        }
        delay
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.attempts.clear();
        }
    }

    pub fn forget(&mut self, name: &str) -> bool {
        self.attempts.remove(name).is_some()
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn is_idle(&self) -> bool {
        self.attempts.is_empty()
    }
}
