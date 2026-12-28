use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use tokio::time::Instant;

pub const MAX_CHUNK: usize = 256 * 1024;
const WAIT_SLICE: Duration = Duration::from_millis(200);
const CHUNKS_PER_SECOND: u64 = 10;

#[derive(Default)]
struct Inner {
    rate: AtomicU64,
    generation: AtomicU64,
    next_free: Mutex<Option<Instant>>,
}

#[derive(Clone, Default)]
pub struct SpeedLimit(Arc<Inner>);

impl SpeedLimit {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn with(limit: Option<u64>) -> Self {
        let speed = Self::new();
        speed.set(limit);
        speed
    }

    pub fn get(&self) -> Option<u64> {
        Some(self.0.rate.load(Ordering::Relaxed)).filter(|rate| *rate > 0)
    }

    pub fn set(&self, limit: Option<u64>) {
        let mut next = self.timeline();
        self.0.rate.store(limit.unwrap_or(0), Ordering::Relaxed);
        self.0.generation.fetch_add(1, Ordering::Relaxed);
        *next = None;
    }

    pub fn chunk_cap(&self) -> usize {
        match self.get() {
            None => MAX_CHUNK,
            Some(rate) => (rate / CHUNKS_PER_SECOND).clamp(1, MAX_CHUNK as u64) as usize,
        }
    }

    pub async fn throttle(&self, bytes: u64, cancel: &AtomicBool) -> bool {
        loop {
            let Some((start, cost, generation)) = self.reserve(bytes) else {
                return true;
            };
            loop {
                if cancel.load(Ordering::Relaxed) {
                    self.give_back(cost, generation);
                    return false;
                }
                let now = Instant::now();
                if now >= start {
                    return true;
                }
                if self.0.generation.load(Ordering::Relaxed) != generation {
                    break;
                }
                tokio::time::sleep((start - now).min(WAIT_SLICE)).await;
            }
        }
    }

    fn reserve(&self, bytes: u64) -> Option<(Instant, Duration, u64)> {
        let mut next = self.timeline();
        let rate = self.0.rate.load(Ordering::Relaxed);
        if rate == 0 {
            return None;
        }
        let generation = self.0.generation.load(Ordering::Relaxed);
        let billed = bytes.min((rate / CHUNKS_PER_SECOND).clamp(1, MAX_CHUNK as u64));
        let cost = Duration::from_secs_f64(billed as f64 / rate as f64);
        let now = Instant::now();
        let start = next.map_or(now, |free| free.max(now));
        *next = Some(start + cost);
        Some((start, cost, generation))
    }

    fn give_back(&self, cost: Duration, generation: u64) {
        let mut next = self.timeline();
        if self.0.generation.load(Ordering::Relaxed) != generation {
            return;
        }
        if let Some(free) = *next {
            *next = Some(free.checked_sub(cost).unwrap_or(free));
        }
    }

    fn timeline(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        self.0.next_free.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests;
