//! Watching whether the link of an open session is still up.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use porthmos_kernel::tasks::wait_unless_cancelled;
use porthmos_vfs::FileSystem;

pub const PROBE_INTERVAL: Duration = Duration::from_secs(10);

/// Calls `changed` with the new state each time the link drops or comes back, until cancelled or for a
/// filesystem that cannot tell.
pub async fn watch(fs: Arc<dyn FileSystem>, cancel: Arc<AtomicBool>, mut changed: impl FnMut(bool)) {
    let mut healthy = true;
    loop {
        let Some(alive) = fs.connection_alive().await else {
            return;
        };
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if alive != healthy {
            healthy = alive;
            changed(healthy);
        }
        if !wait_unless_cancelled(PROBE_INTERVAL, &cancel).await {
            return;
        }
    }
}
