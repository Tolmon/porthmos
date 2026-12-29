//! Telling the desktop what the queue looks like, at most once per publish interval.

use std::time::Instant;

use porthmos_kernel::{Context, tasks::Scope};

use super::{ID, Output, TransferEvent, Transfers, send};
use crate::{
    TransferSnapshot,
    rows::{RowState, ScanInfo},
};

impl Transfers {
    fn scans(&self) -> Vec<ScanInfo<'_>> {
        self.work
            .planning
            .iter()
            .map(|scan| ScanInfo {
                batch_id: scan.batch_id,
                label: &scan.display_name,
                direction: scan.direction,
                state: RowState::Scanning,
            })
            .chain(self.work.reviews.iter().map(|review| ScanInfo {
                batch_id: review.batch_id,
                label: self.transfers.batch_label(review.batch_id).unwrap_or("copy"),
                direction: review.direction,
                state: RowState::AwaitingAnswer,
            }))
            .collect()
    }

    pub fn snapshot(&self, cx: &Context<'_>) -> TransferSnapshot {
        let mut snapshot = TransferSnapshot {
            speed_limit: self.work.speed_limit.get(),
            ..TransferSnapshot::of(&self.transfers, &self.scans())
        };
        snapshot.connections = snapshot
            .rows
            .iter()
            .filter_map(|row| row.session_id)
            .filter(|session_id| !Self::has_session(cx, *session_id))
            .map(|session_id| (session_id, Self::session_name(cx, session_id)))
            .collect();
        snapshot
    }

    pub fn publish_transfers(&mut self, cx: &Context<'_>) {
        self.process_row_changes(cx);
        self.work.transfers_dirty = false;
        self.work.last_progress_publish = Some(Instant::now());
        let snapshot = self.snapshot(cx);
        if snapshot != self.work.published {
            self.work.published = snapshot.clone();
            cx.emit(ID, Output::TransfersChanged(snapshot));
        }
        self.save_unfinished_when_changed(cx);
    }

    pub fn request_publish(&mut self, cx: &Context<'_>) {
        let since = self.work.last_progress_publish.map(|published_at| published_at.elapsed());
        let interval = self.work.publish_interval;
        if interval.is_zero() || since.is_none_or(|since| since >= interval) {
            self.publish_transfers(cx);
            return;
        }
        self.work.transfers_dirty = true;
        if !self.work.flush_pending {
            self.work.flush_pending = true;
            let wait = self.flush_deadline().map_or(interval, |due| due.saturating_duration_since(Instant::now()));
            let outbox = cx.outbox();
            cx.tasks().spawn("publish-transfers", Scope::Background, move |_| async move {
                tokio::time::sleep(wait).await;
                send(&outbox, TransferEvent::PublishDue);
            });
        }
    }

    /// When the throttled snapshot is due, if one is waiting.
    pub fn flush_deadline(&self) -> Option<Instant> {
        if !self.work.transfers_dirty {
            return None;
        }
        self.work.last_progress_publish.map(|published_at| published_at + self.work.publish_interval)
    }

    pub(super) fn publish_due(&mut self, cx: &Context<'_>) {
        self.work.flush_pending = false;
        if self.work.transfers_dirty {
            self.publish_transfers(cx);
        }
    }
}
