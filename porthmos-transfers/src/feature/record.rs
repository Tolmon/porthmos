//! What goes into the history: one entry for every row that finishes, fails to plan or is interrupted.

use std::collections::{HashMap, HashSet};

use porthmos_kernel::Context;

use super::Transfers;
use crate::{
    Direction, JobStatus, Message, RowChange, TransferJob,
    history::{HistoryEntry, HistoryResult, empty_entry, entry_for_jobs},
    rows::{QueueRow, RowKind, RowState},
};

#[derive(Default)]
pub(super) struct Recorded {
    recorded: HashSet<RowKind>,
    counted: HashMap<RowKind, HashSet<u64>>,
}

impl Transfers {
    /// No row is remembered as recorded.
    pub fn records_nothing(&self) -> bool {
        self.recorded.recorded.is_empty() && self.recorded.counted.is_empty()
    }

    pub(super) fn skip_recording(&mut self, kind: RowKind) {
        self.recorded.recorded.insert(kind);
    }

    fn scan_session(&self, batch_id: u64) -> Option<u64> {
        self.work.planning.iter().find(|scan| scan.batch_id == batch_id).map(|scan| scan.session_id).or_else(|| {
            self.work.reviews.iter().find(|review| review.batch_id == batch_id).map(|review| review.session_id)
        })
    }

    pub fn process_row_changes(&mut self, cx: &Context<'_>) {
        let changes = self.transfers.take_changes();
        if changes.is_empty() {
            return;
        }
        let mut seen: HashSet<RowKind> = HashSet::new();
        let mut kinds: Vec<RowKind> = Vec::new();
        for change in changes {
            let kind = match change {
                RowChange::Finished(kind) | RowChange::Reopened(kind) | RowChange::Removed(kind) => kind,
            };
            if seen.insert(kind) {
                kinds.push(kind);
            }
        }
        for kind in kinds {
            match self.transfers.row(kind) {
                None => {
                    if let RowKind::Batch(batch_id) = kind {
                        self.forget_pending_deletions(batch_id);
                    }
                    self.recorded.recorded.remove(&kind);
                    self.recorded.counted.remove(&kind);
                }
                Some(row) if row.is_finished() => {
                    if let RowKind::Batch(batch_id) = kind {
                        self.finish_pending_deletions(cx, batch_id, row.state == RowState::Done);
                    }
                    if self.recorded.recorded.insert(kind) {
                        let entry = self.entry_for_row(cx, &row);
                        self.log_failed_jobs(&row, &entry.connection);
                        let completed = self.completed_ids(&row);
                        self.recorded.counted.insert(kind, completed);
                        cx.record_history(entry);
                    }
                }
                Some(_) => {
                    self.recorded.recorded.remove(&kind);
                }
            }
        }
    }

    fn completed_ids(&self, row: &QueueRow) -> HashSet<u64> {
        self.transfers
            .jobs_of(row.kind)
            .into_iter()
            .filter(|job| job.status == JobStatus::Completed)
            .map(|job| job.id)
            .collect()
    }

    pub fn entry_for_row(&self, cx: &Context<'_>, row: &QueueRow) -> HistoryEntry {
        let earlier = self.recorded.counted.get(&row.kind);
        let jobs: Vec<&TransferJob> = self
            .transfers
            .jobs_of(row.kind)
            .into_iter()
            .filter(|job| earlier.is_none_or(|counted| !counted.contains(&job.id)))
            .collect();
        let session_id = jobs.first().map(|job| job.session_id).or_else(|| match row.kind {
            RowKind::Scan(batch_id) => self.scan_session(batch_id),
            _ => None,
        });
        let connection = session_id.map(|id| Self::session_name(cx, id)).unwrap_or_else(|| "unknown".to_string());
        entry_for_jobs((self.host.clock)(), connection, row, &jobs)
    }

    pub(super) fn record_failed_scan(
        &mut self, cx: &Context<'_>, session_id: u64, direction: Direction, label: String, message: &Message,
    ) {
        let connection = Self::session_name(cx, session_id);
        tracing::error!(target: "porthmos::transfers", connection = %connection, file = %label, "{message}");
        cx.record_history(empty_entry((self.host.clock)(), connection, direction, label, HistoryResult::Failed));
    }

    pub fn record_interrupted(&mut self, cx: &Context<'_>) {
        self.process_row_changes(cx);
        let rows: Vec<QueueRow> = self
            .snapshot(cx)
            .rows
            .into_iter()
            .filter(|row| !row.is_finished() && !self.is_sync_scan(row.kind))
            .collect();
        for row in &rows {
            if self.recorded.recorded.insert(row.kind) {
                let entry = self.entry_for_row(cx, row);
                self.log_failed_jobs(row, &entry.connection);
                cx.record_history(entry);
            }
        }
    }

    fn log_failed_jobs(&self, row: &QueueRow, connection: &str) {
        for job in self.transfers.jobs_of(row.kind) {
            if let JobStatus::Failed(message) = &job.status {
                tracing::error!(target: "porthmos::transfers", connection = %connection, file = %job.display_name, "{message}");
            }
        }
    }
}
