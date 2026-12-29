use porthmos_files::feature::StartFolder;
use porthmos_vfs::VfsPath;

use super::super::{Engine, Location, SessionId};

impl Engine {
    pub(crate) fn open_start_directory(&mut self, session: SessionId) {
        let Some(live) = self.book.sessions.get(&session) else {
            return;
        };
        let start = StartFolder {
            name: live.name.clone(),
            requested: live.entry.start_path().map(str::to_string),
            resume: self.book.resume_folders.remove(&live.name),
            remembered: self.last_used.store.folder(&live.name),
        };
        self.with_files(|files, cx| files.open_start_directory(cx, session, start));
    }

    pub(crate) fn remember_folder(&mut self, location: Location, path: VfsPath) {
        match location {
            Location::Local => self.remember_local_folder(&path),
            Location::Session(session) => self.remember_session_folder(session, path),
        }
    }

    fn remember_session_folder(&mut self, session: SessionId, path: VfsPath) {
        let Some(live) = self.book.sessions.get(&session) else {
            return;
        };
        let name = live.name.clone();
        if !self.book.container_sessions.contains_key(&session) {
            self.record_last_folder(&name, &path);
        }
        self.book.session_folders.insert(session, path);
    }

    pub(crate) fn keep_folder_for_reconnect(&mut self, session: SessionId, name: &str, was_lost: bool) {
        let folder = self.book.session_folders.remove(&session);
        match folder.filter(|_| was_lost) {
            Some(folder) => self.book.resume_folders.insert(name.to_string(), folder),
            None => self.book.resume_folders.remove(name),
        };
    }
}

#[cfg(test)]
mod tests;
