use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Result;
use chrono::{DateTime, Utc};
use porthmos_storage::{
    persist::{remove_if_there, supersede},
    seal::{DataKey, LocalData, Protection, SEALED_SUFFIX, with_suffix},
};
use porthmos_vfs::glob_match;
use serde::{Deserialize, Serialize};

use crate::{
    Paths, i18n,
    persist::{Loaded, read_or_set_aside, toml_problem},
    transfer::Direction,
};

pub use porthmos_transfers::history::{HistoryEntry, HistoryResult, MAX_FAILED_FILES};

pub const MAX_ENTRIES: usize = 1000;

pub fn direction_text(direction: Direction) -> String {
    match direction {
        Direction::Upload => i18n::text("history.direction.upload"),
        Direction::Download => i18n::text("history.direction.download"),
    }
}

const DETAIL_NAMES: usize = 10;

pub fn details(entry: &HistoryEntry, finished: &str, size: &str) -> (String, String) {
    let printable = crate::edit::printable;
    let mut lines = vec![
        i18n::text_with("history.details.finished", &[("value", finished)]),
        i18n::text_with(
            "history.details.connection",
            &[("name", &printable(&entry.connection)), ("direction", &direction_text(entry.direction))],
        ),
        i18n::text_with(
            "history.details.result",
            &[
                ("result", &entry.result.detailed_text()),
                ("done", &entry.files_done.to_string()),
                ("total", &entry.files_total.to_string()),
                ("size", size),
            ],
        ),
    ];
    if !entry.local_path.is_empty() {
        lines.push(i18n::text_with("history.details.local", &[("path", &printable(&entry.local_path))]));
    }
    if !entry.remote_path.is_empty() {
        lines.push(i18n::text_with("history.details.remote", &[("path", &printable(&entry.remote_path))]));
    }
    if !entry.failed_files.is_empty() {
        lines.push(i18n::text("history.details.failed_files"));
        lines.extend(entry.failed_files.iter().take(DETAIL_NAMES).map(|name| format!("- {}", printable(name))));
        let shown = entry.failed_files.len().min(DETAIL_NAMES);
        let hidden = entry.failed_count.max(entry.failed_files.len()).saturating_sub(shown);
        if hidden > 0 {
            lines.push(i18n::text_with("history.details.more", &[("count", &hidden.to_string())]));
        }
    }
    let failed = matches!(entry.result, HistoryResult::Failed | HistoryResult::PartlyFailed { .. });
    if failed || !entry.failed_files.is_empty() {
        lines.push(i18n::text("history.details.log"));
    }
    (i18n::text_with("history.details.title", &[("label", &printable(&entry.label))]), lines.join("\n"))
}

#[derive(Deserialize)]
struct HistoryFile {
    entries: Vec<HistoryEntry>,
}

#[derive(Serialize)]
struct HistoryFileRef<'a> {
    entries: &'a [HistoryEntry],
}

pub struct History {
    path: PathBuf,
    entries: Arc<Vec<HistoryEntry>>,
    writable: bool,
    /// The sealed file did not open with the key: it is not written over.
    unreadable: bool,
    data: LocalData,
    /// Entries finished before this are not brought back from the sealed file.
    cleared_before: Option<DateTime<Utc>>,
}

const SEALED_CONTEXT: &str = "history";

impl History {
    pub fn load(paths: &Paths) -> (Self, Option<String>) {
        let path = paths.history_file();
        let protection = match crate::local_data::sealed_data(paths) {
            true => Protection::Locked,
            false => Protection::Plain,
        };
        let data = LocalData::new(protection);
        let entries = Arc::new(Vec::new());
        let mut history =
            Self { path: path.clone(), entries, writable: true, unreadable: false, data, cleared_before: None };
        match read_or_set_aside(&path, "transfer history", |text| {
            toml::from_str::<HistoryFile>(text).map_err(|err| toml_problem(text, &err))
        }) {
            Loaded::Missing => (history, None),
            Loaded::Ready(file) => {
                history.entries = Arc::new(file.entries);
                history.trim();
                (history, None)
            }
            Loaded::SetAside { warning, protected } => {
                history.writable = !protected;
                (history, Some(warning))
            }
        }
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub fn newest_first(&self) -> Vec<HistoryEntry> {
        self.entries.iter().rev().cloned().collect()
    }

    pub fn push(&mut self, entry: HistoryEntry) {
        Arc::make_mut(&mut self.entries).push(entry);
        self.trim();
    }

    pub fn render(&self) -> Result<String> {
        render_entries(&self.entries)
    }

    pub fn snapshot(&self) -> Arc<Vec<HistoryEntry>> {
        self.entries.clone()
    }

    /// The protection in force for all local data; the history is read first, so it holds it.
    pub fn data(&self) -> LocalData {
        self.data.clone()
    }

    /// Turns the text of the file into what goes on disk.
    pub(crate) fn encode(protection: &Protection, text: String) -> Result<Vec<u8>> {
        match protection {
            Protection::Sealed(key) => key.seal(SEALED_CONTEXT, text.as_bytes()),
            Protection::Plain | Protection::Locked => Ok(text.into_bytes()),
        }
    }

    pub fn sealed_path(&self) -> PathBuf {
        with_suffix(&self.path, SEALED_SUFFIX)
    }

    /// Where the next write goes.
    pub fn write_path(&self) -> PathBuf {
        match self.data.get() {
            Protection::Sealed(_) => self.sealed_path(),
            Protection::Plain | Protection::Locked => self.path.clone(),
        }
    }

    /// Brings in what is sealed and seals what is plain. A plain file goes only once its sealed copy reads back.
    pub fn unlock(&mut self, key: &DataKey) -> Result<()> {
        if !self.is_writable() {
            return Ok(());
        }
        let sealed = self.sealed_path();
        let older = key.read(&sealed, SEALED_CONTEXT).and_then(|found| {
            let Some(bytes) = found else { return Ok(None) };
            let text = String::from_utf8(bytes)?;
            let file =
                toml::from_str::<HistoryFile>(&text).map_err(|err| anyhow::anyhow!(toml_problem(&text, &err)))?;
            Ok(Some(file.entries))
        });
        let older = match older {
            Ok(older) => older,
            Err(error) => {
                // never written over: what is in it may still be recovered
                self.unreadable = true;
                return Err(error);
            }
        };
        if let Some(mut all) = older {
            all.retain(|entry| self.cleared_before.is_none_or(|cleared| entry.finished_at > cleared));
            all.retain(|entry| !self.entries.contains(entry));
            all.extend(self.entries.iter().cloned());
            all.sort_by_key(|entry| entry.finished_at);
            self.entries = Arc::new(all);
            self.trim();
        }
        supersede(&self.path, || {
            let broken = (1..1000).map(|index| with_suffix(&self.path, &format!(".broken.{index}")));
            let strays = [with_suffix(&self.path, ".tmp"), with_suffix(&self.path, ".broken")];
            for stray in strays.into_iter().chain(broken) {
                key.encrypt_copy(&stray)?;
            }
            let plain = self.path.exists();
            if plain || sealed.exists() || !self.entries.is_empty() {
                key.write(&sealed, SEALED_CONTEXT, self.render()?.as_bytes())?;
            }
            if plain {
                remove_if_there(&self.path)?;
            }
            Ok(())
        })
    }

    /// After the sealed file was moved aside, so a new one can be written.
    pub(crate) fn start_over(&mut self) {
        self.unreadable = false;
    }

    pub fn clear_memory(&mut self) {
        // while locked the sealed entries are not cleared, so unlocking must not drop them
        if !matches!(self.data.get(), Protection::Locked) {
            self.cleared_before = Some(Utc::now());
        }
        self.entries = Arc::new(Vec::new());
    }

    pub fn is_writable(&self) -> bool {
        self.writable && !self.unreadable
    }

    #[cfg(test)]
    pub(crate) fn set_writable_for_test(&mut self, writable: bool) {
        self.writable = writable;
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn trim(&mut self) {
        let excess = self.entries.len().saturating_sub(MAX_ENTRIES);
        if excess > 0 {
            Arc::make_mut(&mut self.entries).drain(..excess);
        }
    }
}

pub fn render_entries(entries: &[HistoryEntry]) -> Result<String> {
    Ok(toml::to_string(&HistoryFileRef { entries })?)
}

pub fn matches(entry: &HistoryEntry, filter: &str) -> bool {
    let filter = filter.trim();
    if filter.is_empty() {
        return true;
    }
    let result = entry.result.text();
    let fields = [
        entry.connection.as_str(),
        entry.label.as_str(),
        entry.local_path.as_str(),
        entry.remote_path.as_str(),
        result.as_str(),
    ];
    if filter.contains(['*', '?']) {
        fields.iter().any(|field| glob_match(filter, field))
    } else {
        let needle = filter.to_lowercase();
        fields.iter().any(|field| field.to_lowercase().contains(&needle))
    }
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
