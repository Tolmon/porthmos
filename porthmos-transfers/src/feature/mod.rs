//! The transfer queue and everything that drives it, plugged into the engine as a feature.
//!
//! The engine calls the methods for the user's commands; results of the feature's own tasks come back through
//! [`Feature::handle_command`]. What the desktop should hear of goes out as an [`Output`].

mod copy;
mod moves;
mod pause;
mod publish;
mod record;
mod reorder;
mod syncing;
#[cfg(test)]
mod testing;
mod unfinished;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Outbox, SessionId, tasks::Scope};
use porthmos_vfs::FileSystem;

pub use moves::{MoveBatch, REMOVE_MOVED_FOLDERS};
pub use syncing::SyncState;
pub use unfinished::{SavedLoad, SavedStore, UNFINISHED_PROGRESS_SAVE, UnfinishedSaves, interrupted_reason};

use crate::{
    Direction, JobStatus, Message, TransferOutcome, TransferQueue, TransferSnapshot,
    conflicts::{ConflictInfo, ConflictPolicy},
    limit::SpeedLimit,
    plan::DirectoryPlan,
    sync::SyncPlan,
};

pub const ID: FeatureId = FeatureId("transfers");

/// What the feature tells the desktop.
#[derive(Debug, Clone)]
pub enum Output {
    TransfersChanged(TransferSnapshot),
    ConflictsFound { batch_id: u64, files: Vec<ConflictInfo> },
    ConflictsWithdrawn { batch_ids: Vec<u64> },
    SyncPlanReady(Arc<SyncPlan>),
    SyncWithdrawn { sync_ids: Vec<u64> },
}

/// What the feature's own tasks report back.
pub enum TransferEvent {
    Progress {
        id: u64,
        transferred: u64,
    },
    Finished {
        id: u64,
        outcome: TransferOutcome,
    },
    Failed {
        id: u64,
        message: Message,
    },
    PlanReady {
        batch_id: u64,
        session_id: u64,
        direction: Direction,
        plan: DirectoryPlan,
    },
    PlanFailed {
        batch_id: u64,
        message: Message,
    },
    PlanCancelled {
        batch_id: u64,
        session_id: u64,
        direction: Direction,
    },
    PartialsRemoved {
        session_id: u64,
    },
    TimesNotKept {
        id: u64,
    },
    PermissionsNotKept {
        id: u64,
    },
    SourceRemoved {
        id: u64,
    },
    SourceRemovalFailed {
        id: u64,
        message: Message,
    },
    SourceRemovalCancelled {
        id: u64,
    },
    MovedFoldersRemoved {
        session_id: u64,
        direction: Direction,
        removed: usize,
    },
    SyncPlanReady {
        batch_id: u64,
        plan: SyncPlan,
    },
    SyncCancelled {
        batch_id: u64,
    },
    SyncFailed {
        batch_id: u64,
        message: Message,
    },
    SyncFoldersReady {
        batch_id: u64,
        session_id: u64,
        direction: Direction,
        plan: DirectoryPlan,
    },
    SyncDeleted(syncing::Deleted),
    /// The pause between two published snapshots is over.
    PublishDue,
}

fn send(outbox: &Outbox, event: TransferEvent) {
    outbox(Envelope::new(ID, event));
}

pub struct PlanningScan {
    pub batch_id: u64,
    pub session_id: u64,
    pub direction: Direction,
    pub display_name: String,
}

pub struct ConflictReview {
    pub batch_id: u64,
    pub session_id: u64,
    pub direction: Direction,
    pub plan: DirectoryPlan,
}

pub struct TransferWork {
    pub planning: Vec<PlanningScan>,
    pub moves: HashMap<u64, MoveBatch>,
    pub reviews: VecDeque<ConflictReview>,
    pub pause_stops: HashSet<u64>,
    pub source_removals: HashSet<u64>,
    pub speed_limit: SpeedLimit,
    pub published: TransferSnapshot,
    pub last_progress_publish: Option<Instant>,
    pub publish_interval: Duration,
    pub transfers_dirty: bool,
    pub flush_pending: bool,
    pub max_parallel: usize,
    pub on_conflict: ConflictPolicy,
}

/// What the feature is built from.
pub struct Setup {
    pub local_fs: Arc<dyn FileSystem>,
    pub store: Box<dyn SavedStore>,
    pub clock: fn() -> DateTime<Utc>,
    pub publish_interval: Duration,
    pub max_parallel: usize,
    pub on_conflict: ConflictPolicy,
}

pub struct Host {
    pub local_fs: Arc<dyn FileSystem>,
    pub store: Box<dyn SavedStore>,
    pub clock: fn() -> DateTime<Utc>,
}

pub struct Transfers {
    pub transfers: TransferQueue,
    pub work: TransferWork,
    pub sync: SyncState,
    pub unfinished_saves: UnfinishedSaves,
    pub host: Host,
    recorded: record::Recorded,
    shut_down: bool,
}

impl Transfers {
    pub fn new(setup: Setup) -> Self {
        Self {
            transfers: TransferQueue::new(),
            work: TransferWork {
                planning: Vec::new(),
                moves: HashMap::new(),
                reviews: VecDeque::new(),
                pause_stops: HashSet::new(),
                source_removals: HashSet::new(),
                speed_limit: SpeedLimit::new(),
                published: TransferSnapshot::default(),
                last_progress_publish: None,
                publish_interval: setup.publish_interval,
                transfers_dirty: false,
                flush_pending: false,
                max_parallel: setup.max_parallel,
                on_conflict: setup.on_conflict,
            },
            sync: SyncState::default(),
            unfinished_saves: UnfinishedSaves::default(),
            host: Host { local_fs: setup.local_fs, store: setup.store, clock: setup.clock },
            recorded: record::Recorded::default(),
            shut_down: false,
        }
    }

    pub fn set_speed_limit(&mut self, cx: &Context<'_>, limit: Option<u64>) {
        self.work.speed_limit.set(limit);
        self.publish_transfers(cx);
    }

    fn session_name(cx: &Context<'_>, session: SessionId) -> String {
        cx.session(session).map(|found| found.connection).unwrap_or_else(|| "unknown".to_string())
    }

    fn has_session(cx: &Context<'_>, session: SessionId) -> bool {
        cx.session(session).is_some_and(|found| found.open.is_some())
    }

    fn file_system(cx: &Context<'_>, session: SessionId) -> Option<Arc<dyn FileSystem>> {
        cx.capability::<Arc<dyn FileSystem>>(session)
    }
}

impl Feature for Transfers {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, cx: &Context<'_>, command: Envelope) {
        match command.take::<TransferEvent>() {
            Ok(event) => self.handle_transfer_event(cx, event),
            Err(other) => tracing::warn!("the transfers feature cannot read {other:?}"),
        }
    }

    fn after_command(&mut self, cx: &Context<'_>) {
        self.process_row_changes(cx);
        self.request_publish(cx);
    }

    fn shutdown(&mut self, cx: &Context<'_>) {
        if !self.shut_down {
            self.shut_down = true;
            if self.work.transfers_dirty {
                self.publish_transfers(cx);
            }
            self.save_unfinished_transfers(cx);
            self.cancel_all_work(cx);
        }
        self.record_interrupted(cx);
    }

    fn session_closed(&mut self, cx: &Context<'_>, session: SessionId) -> usize {
        let disconnected = Message::from(porthmos_i18n::text("common.session_disconnected"));
        let affected = self.transfers.fail_queued_for_session(session, &disconnected)
            + self.cancel_session_transfers(cx, session)
            + self.drop_conflict_reviews(cx, |review| review.session_id == session);
        self.drop_sync_plans(cx, |plan| plan.session == session);
        self.finish_move_batches_of(cx, session);
        affected
    }

    fn task_panicked(&mut self, cx: &Context<'_>, name: &'static str, scope: Scope) -> bool {
        let failed = || Message::from(porthmos_i18n::text_with("engine.task_failed", &[("name", name)]));
        match scope {
            Scope::Transfer(id) if self.transfers.get(id).is_some_and(|job| job.status == JobStatus::InProgress) => {
                self.handle_transfer_event(cx, TransferEvent::Failed { id, message: failed() });
            }
            Scope::Planning(batch_id) if self.sync.is_scanning(batch_id) => self.sync_failed(cx, batch_id, failed()),
            Scope::Planning(batch_id) if self.work.planning.iter().any(|scan| scan.batch_id == batch_id) => {
                self.handle_transfer_event(cx, TransferEvent::PlanFailed { batch_id, message: failed() });
            }
            _ => return false,
        }
        true
    }
}
