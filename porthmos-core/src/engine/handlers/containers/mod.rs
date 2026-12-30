//! Container files as sessions of their own. The containers themselves are `porthmos-server-tools`.

use std::sync::Arc;

use porthmos_vfs::FileSystem;

use super::super::{Engine, Event, LiveSession, Location, SessionId};

impl Engine {
    pub(crate) fn container_files_ready(&mut self, parent: SessionId, name: String, fs: Arc<dyn FileSystem>) {
        let Some(live) = self.book.sessions.get(&parent) else {
            return;
        };
        let (entry, protocol) = (live.entry.clone(), live.protocol.clone());
        let fs = porthmos_copy::contained(fs);
        let child = self.book.allocate_id();
        self.book.container_sessions.insert(child, parent);
        self.book.container_names.insert(name.clone());
        self.book.sessions.insert(child, LiveSession { name: name.clone(), entry, protocol, fs, exec: None });
        self.emit(Event::Connected { session: child, name, shell_available: false });
        self.emit_capabilities(child);
        self.emit(Event::ContainerFilesOpened { session: child });
        self.with_files(|files, cx| files.list(cx, Location::Session(child), None));
    }

    pub(crate) fn close_containers_of(&mut self, parent: SessionId) {
        let children: Vec<SessionId> = self
            .book
            .sessions
            .keys()
            .copied()
            .filter(|id| self.book.container_sessions.get(id) == Some(&parent))
            .collect();
        for child in children {
            self.disconnect(child);
        }
    }
}

#[cfg(test)]
mod tests;
