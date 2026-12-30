use crate::i18n;
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use super::super::{Engine, Event};
use crate::{
    Severity,
    history::{History, HistoryEntry, render_entries},
};
use porthmos_storage::seal::Protection;

pub(crate) struct HistoryLog {
    pub(crate) store: History,
    write_warned: bool,
    write_seq: u64,
    clear_tag: Option<u64>,
    session_names: Mutex<HashMap<u64, String>>,
}

impl HistoryLog {
    pub(crate) fn new(store: History) -> Self {
        Self { store, write_warned: false, write_seq: 0, clear_tag: None, session_names: Mutex::default() }
    }

    pub(crate) fn remember_session(&self, session_id: u64, name: String) {
        self.names().insert(session_id, name);
    }

    pub(crate) fn remembered(&self, session_id: u64) -> Option<String> {
        self.names().get(&session_id).cloned()
    }

    fn names(&self) -> MutexGuard<'_, HashMap<u64, String>> {
        self.session_names.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Engine {
    pub(crate) fn publish_history(&self) {
        self.emit(Event::History(self.history.store.newest_first()));
    }

    pub(crate) fn clear_history(&mut self) {
        self.history.store.clear_memory();
        // a plain file left by a failed move would bring the entries back
        if let Protection::Sealed(_) = self.history.store.data().get()
            && let Err(error) = std::fs::remove_file(self.history.store.path())
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("couldn't remove the plain history: {error}");
        }
        self.persist_history(true);
        self.publish_history();
    }

    pub(crate) fn session_name(&self, session_id: u64) -> String {
        self.book
            .sessions
            .get(&session_id)
            .map(|session| session.name.clone())
            .or_else(|| self.history.remembered(session_id))
            .unwrap_or_else(|| "unknown".to_string())
    }

    pub(crate) fn store_entry(&mut self, entry: HistoryEntry) {
        self.history.store.push(entry);
        self.persist_history(false);
    }

    fn persist_history(&mut self, clearing: bool) {
        self.history.write_seq += 1;
        let tag = self.history.write_seq;
        if clearing {
            self.history.clear_tag = Some(tag);
        }
        let data = self.history.store.data();
        if let Protection::Locked = data.get() {
            // kept in memory; the owner was told at start, and is told again when clearing does nothing
            if clearing {
                self.report_history_failure(i18n::text("local_data.locked_short"), clearing);
            }
            return;
        }
        if !self.history.store.is_writable() {
            self.report_history_failure(
                "the existing history file could not be read or set aside, so it was left alone".to_string(),
                clearing,
            );
            return;
        }
        let snapshot = self.history.store.snapshot();
        let path = self.history.store.write_path();
        // the protection the path was chosen for, even if it changes before the write
        let protection = data.get();
        let render = move || {
            render_entries(&snapshot)
                .and_then(|text| History::encode(&protection, text))
                .map_err(|err| format!("{err:#}"))
        };
        if let Err(message) = self.writer.write_lazy(path, 0o600, tag, render) {
            self.report_history_failure(message, clearing);
        }
    }

    pub(crate) fn history_write_failed(&mut self, message: String, tag: u64) {
        let clearing = self.history.clear_tag == Some(tag);
        self.report_history_failure(message, clearing);
    }

    fn report_history_failure(&mut self, message: String, clearing: bool) {
        if clearing {
            self.report(Severity::Warning, i18n::text_with("history.clear_failed", &[("cause", &message)]));
        } else if !self.history.write_warned {
            self.history.write_warned = true;
            self.report(Severity::Warning, i18n::text_with("history.save_failed", &[("cause", &message)]));
        } else {
            tracing::debug!("{message}");
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.writer.close();
        self.shutdown_features();
        self.tasks.abort_all();
    }
}

#[cfg(test)]
mod tests;
