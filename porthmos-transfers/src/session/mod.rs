//! The sessions and file systems of a job, asked of the engine through the kernel's [`Context`].

use std::sync::Arc;

use porthmos_kernel::{Context, Location, SessionId};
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

/// Tells the desktop to list the side a job wrote to again.
pub fn refresh_destination(context: &Context<'_>, session: SessionId, direction: Direction) {
    match direction {
        Direction::Upload => refresh_server(context, session),
        Direction::Download => context.location_changed(Location::Local),
    }
}

/// Tells the desktop to list the side a job read from again, after a move took files off it.
pub fn refresh_source(context: &Context<'_>, session: SessionId, direction: Direction) {
    match direction {
        Direction::Upload => context.location_changed(Location::Local),
        Direction::Download => refresh_server(context, session),
    }
}

fn refresh_server(context: &Context<'_>, session: SessionId) {
    if context.session(session).is_some_and(|found| found.open.is_some()) {
        context.location_changed(Location::Session(session));
    }
}

#[cfg(test)]
mod tests;
