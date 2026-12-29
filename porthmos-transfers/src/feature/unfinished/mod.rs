use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use anyhow::Result;
use porthmos_i18n as i18n;
use porthmos_kernel::{Context, Message, Severity};
use porthmos_vfs::VfsPath;
use tokio::time::Instant;

use super::{MoveBatch, Transfers};
use crate::{
    JobStatus,
    saved::{SavedJob, SavedMove, render_with_moves, unfinished},
};

pub const UNFINISHED_PROGRESS_SAVE: Duration = Duration::from_secs(5);

/// What reading the unfinished-transfers file found.
pub enum SavedLoad {
    Missing,
    Ready(Vec<SavedJob>),
    /// The file could not be read; `protected` means it is still there and must not be overwritten.
    SetAside { warning: String, protected: bool },
}

/// Where the unfinished transfers are kept.
pub trait SavedStore: Send {
    fn load(&self) -> SavedLoad;
    fn load_moves(&self) -> Vec<SavedMove>;
    fn save(&self, text: &str) -> Result<()>;
    fn remove(&self);
}

pub fn interrupted_reason() -> Message {
    Message::from(i18n::text("transfer.interrupted"))
}

#[derive(Default)]
pub struct UnfinishedSaves {
    ready: bool,
    pub protected: bool,
    shape: Vec<SavedJob>,
    moves: Vec<SavedMove>,
    transferred: u64,
    saved_at: Option<Instant>,
}

fn joined_with_or(names: &BTreeSet<String>) -> String {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    match names.as_slice() {
        [] => String::new(),
        [only] => (*only).to_string(),
        [rest @ .., last] => i18n::text_with("common.or", &[("rest", &rest.join(", ")), ("last", last)]),
    }
}

fn restored_notice(count: usize, connections: &BTreeSet<String>) -> String {
    let names = joined_with_or(connections);
    i18n::plural_with("transfers.restored", count, &[("names", &names)])
}

impl Transfers {
    fn saved_moves(&self, cx: &Context<'_>, jobs: &[SavedJob]) -> Vec<SavedMove> {
        let mut moves: Vec<SavedMove> = self
            .work
            .moves
            .iter()
            .filter(|(batch, moved)| !moved.roots.is_empty() && jobs.iter().any(|job| job.batch == Some(**batch)))
            .map(|(batch, moved)| SavedMove {
                batch: *batch,
                connection: Self::session_name(cx, moved.session_id),
                direction: moved.direction,
                roots: moved.roots.iter().map(|root| root.to_string_lossy().into_owned()).collect(),
            })
            .collect();
        moves.sort_by_key(|moved| moved.batch);
        moves
    }

    fn resumable_transfers(&self, cx: &Context<'_>) -> Vec<SavedJob> {
        let containers = RefCell::new(BTreeSet::new());
        let mut jobs = unfinished(&self.transfers, |session_id| {
            let Some(found) = cx.session(session_id) else {
                return "unknown".to_string();
            };
            if found.container {
                containers.borrow_mut().insert(found.connection.clone());
            }
            found.connection
        });
        let containers = containers.into_inner();
        jobs.retain(|job| !containers.contains(&job.connection));
        jobs
    }

    pub fn save_unfinished_transfers(&mut self, cx: &Context<'_>) {
        if self.unfinished_saves.protected {
            return;
        }
        let jobs = self.resumable_transfers(cx);
        if jobs.is_empty() {
            self.host.store.remove();
            return;
        }
        let moves = self.saved_moves(cx, &jobs);
        let written =
            render_with_moves(&jobs, &moves).and_then(|text| self.host.store.save(&text));
        if let Err(err) = written {
            cx.report(Severity::Warning, i18n::text_with("transfers.save_failed", &[("cause", &format!("{err:#}"))]));
        }
    }

    pub fn save_unfinished_when_changed(&mut self, cx: &Context<'_>) {
        if !self.unfinished_saves.ready || self.unfinished_saves.protected {
            return;
        }
        let jobs = self.resumable_transfers(cx);
        let transferred: u64 = jobs.iter().map(|job| job.transferred_bytes).sum();
        let shape: Vec<SavedJob> = jobs.iter().map(|job| SavedJob { transferred_bytes: 0, ..job.clone() }).collect();
        let moves = self.saved_moves(cx, &jobs);
        let saves = &self.unfinished_saves;
        let changed = shape != saves.shape || moves != saves.moves;
        let progressed = transferred != saves.transferred
            && saves.saved_at.is_none_or(|saved_at| saved_at.elapsed() >= UNFINISHED_PROGRESS_SAVE);
        if !changed && !progressed {
            return;
        }
        self.unfinished_saves.shape = shape;
        self.unfinished_saves.moves = moves;
        self.unfinished_saves.transferred = transferred;
        self.unfinished_saves.saved_at = Some(Instant::now());
        self.save_unfinished_transfers(cx);
    }

    pub fn restore_unfinished_transfers(&mut self, cx: &Context<'_>) {
        self.restore_saved_jobs(cx);
        self.unfinished_saves.ready = true;
    }

    fn restore_saved_jobs(&mut self, cx: &Context<'_>) {
        let jobs = match self.host.store.load() {
            SavedLoad::Missing => return,
            SavedLoad::SetAside { warning, protected } => {
                self.unfinished_saves.protected = protected;
                cx.report(Severity::Warning, warning);
                return;
            }
            SavedLoad::Ready(jobs) => jobs,
        };
        if jobs.is_empty() {
            return;
        }
        let mut sessions: HashMap<String, u64> = HashMap::new();
        let mut batches: HashMap<u64, u64> = HashMap::new();
        for saved in &jobs {
            let session_id = match sessions.get(&saved.connection) {
                Some(id) => *id,
                None => {
                    let id = cx.reserve_session(&saved.connection);
                    sessions.insert(saved.connection.clone(), id);
                    id
                }
            };
            let batch_id = saved.batch.map(|old| {
                *batches.entry(old).or_insert_with(|| {
                    self.transfers.start_batch(saved.label.clone().unwrap_or_else(|| saved.display_name.clone()))
                })
            });
            self.enqueue_restored(session_id, batch_id, saved);
        }
        for moved in self.host.store.load_moves() {
            let (Some(batch_id), Some(session_id)) = (batches.get(&moved.batch), sessions.get(&moved.connection))
            else {
                continue;
            };
            let roots = moved.roots.iter().map(|root| VfsPath::new(root)).collect();
            self.work.moves.insert(*batch_id, MoveBatch { session_id: *session_id, direction: moved.direction, roots });
        }
        for row in self.transfers.rows() {
            self.skip_recording(row.kind);
        }
        self.process_row_changes(cx);
        let connections: BTreeSet<String> = jobs.iter().map(|saved| saved.connection.clone()).collect();
        cx.info(restored_notice(jobs.len(), &connections));
        self.work.transfers_dirty = true;
        self.publish_transfers(cx);
    }

    fn enqueue_restored(&mut self, session_id: u64, batch_id: Option<u64>, saved: &SavedJob) {
        let id = self.transfers.enqueue(
            session_id,
            saved.direction,
            VfsPath::new(&saved.local_path),
            saved.remote_path.clone(),
            saved.display_name.clone(),
            saved.total_bytes,
            batch_id,
        );
        let Some(mut job) = self.transfers.get_mut(id) else {
            return;
        };
        job.status = JobStatus::Failed(
            saved
                .failure
                .as_deref()
                .map(Message::from_display)
                .unwrap_or_else(interrupted_reason),
        );
        job.attempts = 1;
        job.resume = true;
        job.transferred_bytes = saved.transferred_bytes;
        job.remove_source = saved.remove_source;
        job.modified = saved.modified;
    }
}

#[cfg(test)]
mod tests;
