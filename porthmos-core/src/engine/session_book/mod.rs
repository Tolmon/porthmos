use std::collections::{BTreeMap, HashMap, HashSet};

use porthmos_vfs::VfsPath;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{LiveSession, SessionId};

#[derive(Default)]
pub(crate) struct SessionBook {
    pub(crate) sessions: BTreeMap<SessionId, LiveSession>,
    pub(crate) lost_sessions: HashSet<SessionId>,
    pub(crate) session_folders: HashMap<SessionId, VfsPath>,
    pub(crate) resume_folders: HashMap<String, VfsPath>,
    pub(crate) connecting: HashSet<String>,
    pub(crate) container_sessions: HashMap<SessionId, SessionId>,
    pub(crate) container_names: HashSet<String>,
    next_session_id: AtomicU64,
}

impl SessionBook {
    pub(crate) fn allocate_id(&self) -> SessionId {
        self.next_session_id.fetch_add(1, Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests;
