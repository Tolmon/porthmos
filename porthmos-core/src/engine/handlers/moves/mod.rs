use crate::i18n;
use std::{collections::HashSet, sync::atomic::Ordering};

use porthmos_transfers::moves::{case_collisions, is_loopback, remove_copied_source, remove_emptied_directories};
use porthmos_vfs::{Entry, VfsPath};

use super::super::{Engine, Internal, Location, TransferEvent};
use crate::{
    Message, Severity,
    engine::REMOVE_MOVED_FOLDERS,
    tasks::Scope,
    transfer::{self, Direction, JobStatus, plan::PlannedFile, rows::RowKind},
};

pub(crate) struct MoveBatch {
    pub(crate) session_id: u64,
    pub(crate) direction: Direction,
    pub(crate) roots: Vec<VfsPath>,
}

impl Engine {
    pub(crate) fn move_entries(&mut self, from: Location, entries: Vec<Entry>, to: Location, dest_dir: VfsPath) {
        self.copy_or_move(from, entries, to, dest_dir, true);
    }

    pub(crate) fn vet_move(&self, session_id: u64, files: Vec<PlannedFile>) -> (Vec<PlannedFile>, HashSet<VfsPath>) {
        let on_this_computer =
            self.book.sessions.get(&session_id).is_some_and(|session| is_loopback(&session.entry.host));
        let (onto_themselves, files): (Vec<PlannedFile>, Vec<PlannedFile>) = if on_this_computer {
            files.into_iter().partition(|file| file.source == file.destination)
        } else {
            (Vec::new(), files)
        };
        if !onto_themselves.is_empty() {
            self.report(Severity::Warning, i18n::plural("moves.onto_itself", onto_themselves.len()));
        }
        let colliding = case_collisions(&files);
        if !colliding.is_empty() {
            self.report(
                Severity::Warning,
                i18n::text_with("moves.case_collision", &[("count", &colliding.len().to_string())]),
            );
        }
        (files, colliding)
    }

    pub(crate) fn forget_batch(&mut self, batch_id: u64) {
        self.transfers.forget_batch_if_empty(batch_id);
        if self.transfers.batch_label(batch_id).is_none() {
            self.work.moves.remove(&batch_id);
        }
    }

    pub(crate) fn verb_of(&self, batch_id: u64) -> &'static str {
        if self.work.moves.contains_key(&batch_id) { "move" } else { "copy" }
    }

    pub(crate) fn removes_source(&self, id: u64) -> bool {
        self.transfers.get(id).is_some_and(|job| job.remove_source)
    }

    pub(crate) fn remove_moved_source(&mut self, id: u64) {
        let Some(job) = self.transfers.get(id) else {
            return;
        };
        let (session_id, direction) = (job.session_id, job.direction);
        let (source_path, destination_path) = job.source_and_destination();
        let Some((source, destination)) = self.filesystems_for(session_id, direction) else {
            return self.source_removal_failed(id, Message::new(i18n::text("moves.session_gone")));
        };
        self.work.source_removals.insert(id);
        let trail = (direction == Direction::Download).then(|| self.trail_of(session_id));
        let internal = self.internal.clone();
        self.tasks.spawn("remove-source", Scope::Transfer(id), move |cancel| async move {
            let event = if cancel.load(Ordering::Relaxed) {
                TransferEvent::SourceRemovalCancelled { id }
            } else {
                let outcome =
                    remove_copied_source(source.as_ref(), &source_path, destination.as_ref(), &destination_path).await;
                if let Some(trail) = &trail {
                    trail.result("delete_after_move", &source_path.to_string(), &outcome);
                }
                match outcome {
                    Ok(()) => TransferEvent::SourceRemoved { id },
                    Err(message) => TransferEvent::SourceRemovalFailed { id, message },
                }
            };
            let _ = internal.send(Internal::Transfer(event));
        });
    }

    pub(crate) fn source_removed(&mut self, id: u64) {
        self.tasks.forget(Scope::Transfer(id));
        self.work.source_removals.remove(&id);
        self.work.pause_stops.remove(&id);
        if let Some(mut job) = self.transfers.get_mut(id) {
            job.status = JobStatus::Completed;
            job.paused = false;
        }
        self.moved_job_settled(id);
    }

    pub(crate) fn source_removal_cancelled(&mut self, id: u64) {
        self.tasks.forget(Scope::Transfer(id));
        self.work.source_removals.remove(&id);
        if self.requeue_stopped(id) {
            return;
        }
        if let Some(mut job) = self.transfers.get_mut(id) {
            job.status = JobStatus::Cancelled;
        }
        self.moved_job_settled(id);
    }

    pub(crate) fn source_removal_failed(&mut self, id: u64, message: Message) {
        self.tasks.forget(Scope::Transfer(id));
        self.work.source_removals.remove(&id);
        self.work.pause_stops.remove(&id);
        let Some(mut job) = self.transfers.get_mut(id) else {
            return;
        };
        job.paused = false;
        let name = job.display_name.clone();
        let cause = message.to_string();
        job.status =
            JobStatus::Failed(Message::new(i18n::text_with("moves.original_kept_status", &[("cause", &cause)])));
        drop(job);
        self.announce(
            Severity::Error,
            i18n::text_with("moves.original_kept_notice", &[("name", &name), ("cause", &cause)]),
        );
        self.moved_job_settled(id);
    }

    fn moved_job_settled(&mut self, id: u64) {
        self.refresh_transfer_destination(id);
        if let Some(job) = self.transfers.get(id) {
            let (session_id, direction) = (job.session_id, job.direction);
            if !self.transfers.has_pending(session_id, direction) {
                self.refresh_source(session_id, direction);
            }
        }
        self.fill_transfer_slots();
        self.finish_move_batch_of(id);
    }

    pub(crate) fn refresh_source(&self, session_id: u64, direction: Direction) {
        transfer::session::refresh_source(&porthmos_kernel::Context::new(self), session_id, direction);
    }

    pub(crate) fn finish_move_batch_of(&mut self, id: u64) {
        if let Some(batch_id) = self.transfers.get(id).and_then(|job| job.batch_id) {
            self.finish_move_batch(batch_id);
        }
    }

    pub(crate) fn finish_move_batch(&mut self, batch_id: u64) {
        let Some(batch) = self.work.moves.get(&batch_id) else {
            return;
        };
        if batch.roots.is_empty() {
            return;
        }
        let unfinished = self
            .transfers
            .jobs_of(RowKind::Batch(batch_id))
            .iter()
            .any(|job| matches!(job.status, JobStatus::Queued | JobStatus::InProgress));
        if unfinished {
            return;
        }
        let (session_id, direction, roots) = (batch.session_id, batch.direction, batch.roots.clone());
        let source = match direction {
            Direction::Upload => self.host.local_fs.clone(),
            Direction::Download => match self.book.sessions.get(&session_id) {
                Some(session) => session.fs.clone(),
                None => return,
            },
        };
        let internal = self.internal.clone();
        self.tasks.spawn(REMOVE_MOVED_FOLDERS, Scope::Background, move |_| async move {
            let removed = remove_emptied_directories(source.as_ref(), &roots).await;
            let _ = internal.send(Internal::Transfer(TransferEvent::MovedFoldersRemoved {
                session_id,
                direction,
                removed,
            }));
        });
    }

    pub(crate) fn finish_all_move_batches(&mut self) {
        let batches: Vec<u64> = self.work.moves.keys().copied().collect();
        for batch_id in batches {
            self.finish_move_batch(batch_id);
        }
    }

    pub(crate) fn finish_move_batches_of(&mut self, session_id: u64) {
        let batches: Vec<u64> =
            self.work.moves.iter().filter(|(_, batch)| batch.session_id == session_id).map(|(id, _)| *id).collect();
        for batch_id in batches {
            self.finish_move_batch(batch_id);
        }
    }

    pub(crate) fn forget_cleared_moves(&mut self) {
        let transfers = &self.transfers;
        self.work.moves.retain(|batch_id, _| transfers.batch_label(*batch_id).is_some());
    }
}

#[cfg(test)]
mod tests;
