//! Which session and which file systems a job runs on, asked of the engine through the kernel's [`Context`].

use std::sync::Arc;

use porthmos_kernel::{Context, SessionId};
use porthmos_vfs::FileSystem;

use crate::Direction;

/// The source and destination of a job, or `None` when its session is closed.
pub fn filesystems_for(
    context: &Context<'_>, local: &Arc<dyn FileSystem>, session: SessionId, direction: Direction,
) -> Option<(Arc<dyn FileSystem>, Arc<dyn FileSystem>)> {
    let remote = context.capability::<Arc<dyn FileSystem>>(session)?;
    Some(match direction {
        Direction::Upload => (local.clone(), remote),
        Direction::Download => (remote, local.clone()),
    })
}

/// The session a job can run on now: its own, or the newest one of the same connection with the link up.
pub fn usable_session(context: &Context<'_>, session: SessionId) -> Option<SessionId> {
    let found = context.session(session)?;
    match found.open {
        Some(open) if !open.lost => Some(session),
        _ => context.usable_session_for(&found.connection),
    }
}

#[cfg(test)]
mod tests;
