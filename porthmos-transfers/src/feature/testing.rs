//! A stand-in engine: sessions, events and task results, with the calls the engine makes on the feature.

use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
    time::Duration,
};

use porthmos_kernel::{
    Context, Envelope, Feature, Location, Message, OpenSession, Outbox, Services, Session, SessionId, Severity, Trail,
    tasks::Tasks,
};
use porthmos_vfs::{Entry, FileSystem, VfsPath, testing::FakeFs};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{Output, REMOVE_MOVED_FOLDERS, SavedLoad, SavedStore, Setup, TransferEvent, Transfers};
use crate::{
    Direction, TransferSnapshot,
    conflicts::{ConflictInfo, ConflictPolicy, Resolution},
    history::HistoryEntry,
    plan::DirectoryPlan,
    rows::{RowKind, RowState},
    saved::SavedMove,
    sync::{SyncAction, SyncOptions, SyncPlan},
};

#[derive(Debug, Clone)]
pub enum Event {
    Notice {
        severity: Severity,
        message: Message,
    },
    LocationChanged {
        location: Location,
    },
    TransfersChanged(TransferSnapshot),
    ConflictsFound {
        #[allow(dead_code)]
        batch_id: u64,
        files: Vec<ConflictInfo>,
    },
    ConflictsWithdrawn {
        batch_ids: Vec<u64>,
    },
    SyncPlanReady(Arc<SyncPlan>),
    SyncWithdrawn {
        sync_ids: Vec<u64>,
    },
}

/// The transfer commands of the engine.
#[derive(Debug)]
pub enum Command {
    CancelAllTransfers,
    SetSpeedLimit { bytes_per_second: Option<u64> },
    CancelRow { kind: RowKind },
    PauseRow { kind: RowKind },
    ResumeRow { kind: RowKind },
    ReorderRow { kind: RowKind, earlier: bool },
    RetryRow { kind: RowKind },
    ClearFinished,
    StartSync { session: SessionId, local_dir: VfsPath, remote_dir: VfsPath, options: SyncOptions },
    RunSync { sync_id: u64, choices: Vec<(u32, SyncAction)> },
    CancelSync { sync_id: u64 },
}

struct NoStore;

impl SavedStore for NoStore {
    fn load(&self) -> SavedLoad {
        SavedLoad::Missing
    }
    fn load_moves(&self) -> Vec<SavedMove> {
        Vec::new()
    }
    fn save(&self, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn remove(&self) {}
}

struct Live {
    name: String,
    fs: Arc<dyn FileSystem>,
}

/// The engine's side of [`Services`].
pub struct World {
    sessions: Mutex<BTreeMap<SessionId, Live>>,
    next_session: Mutex<SessionId>,
    events: UnboundedSender<Event>,
    results: UnboundedSender<Envelope>,
    pub tasks: Tasks,
    pub history: Mutex<Vec<HistoryEntry>>,
}

impl World {
    fn allocate_id(&self) -> SessionId {
        let mut next = self.next_session.lock().unwrap();
        *next += 1;
        *next - 1
    }

    fn send_event(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

impl Services for World {
    fn report(&self, severity: Severity, message: Message) {
        match severity {
            Severity::Error => tracing::error!("{message}"),
            Severity::Warning => tracing::warn!("{message}"),
            Severity::Info => tracing::info!("{message}"),
        }
        self.send_event(Event::Notice { severity, message });
    }
    fn info(&self, message: Message) {
        self.send_event(Event::Notice { severity: Severity::Info, message });
    }
    fn announce(&self, severity: Severity, message: Message) {
        self.send_event(Event::Notice { severity, message });
    }
    fn location_changed(&self, location: Location) {
        self.send_event(Event::LocationChanged { location });
    }
    fn trail(&self, _: SessionId) -> Trail {
        Box::new(|_, _, _| {})
    }
    fn record_history(&self, entry: Box<dyn Any + Send>) {
        self.history.lock().unwrap().push(*entry.downcast().expect("a history entry"));
    }
    fn emit(&self, event: Envelope) {
        self.send_event(match event.take::<Output>().expect("an output of the feature") {
            Output::TransfersChanged(snapshot) => Event::TransfersChanged(snapshot),
            Output::ConflictsFound { batch_id, files } => Event::ConflictsFound { batch_id, files },
            Output::ConflictsWithdrawn { batch_ids } => Event::ConflictsWithdrawn { batch_ids },
            Output::SyncPlanReady(plan) => Event::SyncPlanReady(plan),
            Output::SyncWithdrawn { sync_ids } => Event::SyncWithdrawn { sync_ids },
        });
    }
    fn outbox(&self) -> Outbox {
        let results = self.results.clone();
        Arc::new(move |envelope| {
            let _ = results.send(envelope);
        })
    }
    fn tasks(&self) -> &Tasks {
        &self.tasks
    }
    fn session_for(&self, connection: &str) -> Option<SessionId> {
        self.usable_session_for(connection)
    }
    fn usable_session_for(&self, connection: &str) -> Option<SessionId> {
        let sessions = self.sessions.lock().unwrap();
        sessions.iter().rev().find(|(_, live)| live.name == connection).map(|(&id, _)| id)
    }
    fn session(&self, session: SessionId) -> Option<Session> {
        let sessions = self.sessions.lock().unwrap();
        let live = sessions.get(&session)?;
        let open = OpenSession { host: format!("{}.example.com", live.name), lost: false };
        Some(Session { connection: live.name.clone(), container: false, open: Some(open) })
    }
    fn reserve_session(&self, _: &str) -> SessionId {
        self.allocate_id()
    }
    fn capability(&self, session: SessionId, wanted: TypeId) -> Option<Box<dyn Any + Send>> {
        let fs = self.sessions.lock().unwrap().get(&session)?.fs.clone();
        (wanted == TypeId::of::<Arc<dyn FileSystem>>()).then(|| Box::new(fs) as Box<dyn Any + Send>)
    }
}

/// The feature with a world around it. The feature's fields read through; its methods take the world as context.
pub struct Rig {
    feature: Transfers,
    pub world: World,
}

impl Deref for Rig {
    type Target = Transfers;
    fn deref(&self) -> &Transfers {
        &self.feature
    }
}

impl DerefMut for Rig {
    fn deref_mut(&mut self) -> &mut Transfers {
        &mut self.feature
    }
}

impl Rig {
    pub fn snapshot(&self) -> TransferSnapshot {
        self.feature.snapshot(&Context::new(&self.world))
    }

    pub fn publish_transfers(&mut self) {
        self.feature.publish_transfers(&Context::new(&self.world))
    }

    pub fn copy(&mut self, from: Location, entries: Vec<Entry>, to: Location, dest_dir: VfsPath) {
        self.feature.copy(&Context::new(&self.world), from, entries, to, dest_dir)
    }

    pub fn move_entries(&mut self, from: Location, entries: Vec<Entry>, to: Location, dest_dir: VfsPath) {
        self.feature.move_entries(&Context::new(&self.world), from, entries, to, dest_dir)
    }

    pub fn fill_transfer_slots(&mut self) {
        self.feature.fill_transfer_slots(&Context::new(&self.world))
    }

    pub fn handle_transfer_event(&mut self, event: TransferEvent) {
        self.feature.handle_transfer_event(&Context::new(&self.world), event)
    }

    pub fn review_or_apply_plan(&mut self, batch_id: u64, session_id: u64, direction: Direction, plan: DirectoryPlan) {
        self.feature.review_or_apply_plan(&Context::new(&self.world), batch_id, session_id, direction, plan)
    }

    pub fn apply_plan_ready(
        &mut self, batch_id: u64, session_id: u64, direction: Direction, plan: DirectoryPlan, answers: &[Resolution],
        preserve_times: bool,
    ) {
        self.feature.apply_plan_ready(
            &Context::new(&self.world),
            batch_id,
            session_id,
            direction,
            plan,
            answers,
            preserve_times,
        )
    }

    pub fn resolve_conflicts(&mut self, batch_id: u64, answers: Option<Vec<Resolution>>) {
        self.feature.resolve_conflicts(&Context::new(&self.world), batch_id, answers)
    }

    pub fn clear_planning(&mut self, batch_id: u64) {
        self.feature.clear_planning(&Context::new(&self.world), batch_id)
    }

    pub fn cancel_all_copies(&mut self) {
        self.feature.cancel_all_copies(&Context::new(&self.world))
    }

    pub fn cancel_session_transfers(&mut self, session_id: u64) -> usize {
        self.feature.cancel_session_transfers(&Context::new(&self.world), session_id)
    }

    pub fn cancel_row(&mut self, kind: RowKind) {
        self.feature.cancel_row(&Context::new(&self.world), kind)
    }

    pub fn retry_row(&mut self, kind: RowKind) {
        self.feature.retry_row(&Context::new(&self.world), kind)
    }

    pub fn clear_finished_rows(&mut self) {
        self.feature.clear_finished_rows(&Context::new(&self.world))
    }

    pub fn remove_moved_source(&mut self, id: u64) {
        self.feature.remove_moved_source(&Context::new(&self.world), id)
    }

    pub fn sync_failed(&mut self, batch_id: u64, message: Message) {
        self.feature.sync_failed(&Context::new(&self.world), batch_id, message)
    }

    pub fn handle_command(&mut self, command: Command) {
        let (feature, cx) = (&mut self.feature, Context::new(&self.world));
        match command {
            Command::CancelAllTransfers => feature.cancel_all_copies(&cx),
            Command::SetSpeedLimit { bytes_per_second } => feature.set_speed_limit(&cx, bytes_per_second),
            Command::CancelRow { kind } => feature.cancel_row(&cx, kind),
            Command::PauseRow { kind } => feature.pause_row(&cx, kind),
            Command::ResumeRow { kind } => feature.resume_row(&cx, kind),
            Command::ReorderRow { kind, earlier } => feature.reorder_row(&cx, kind, earlier),
            Command::RetryRow { kind } => feature.retry_row(&cx, kind),
            Command::ClearFinished => feature.clear_finished_rows(&cx),
            Command::StartSync { session, local_dir, remote_dir, options } => {
                feature.start_sync(&cx, session, local_dir, remote_dir, options)
            }
            Command::RunSync { sync_id, choices } => feature.run_sync(&cx, sync_id, choices),
            Command::CancelSync { sync_id } => feature.cancel_sync(&cx, sync_id),
        }
        feature.after_command(&cx);
    }

    pub fn handle_internal(&mut self, result: Envelope) {
        let cx = Context::new(&self.world);
        self.feature.handle_command(&cx, result);
        self.feature.after_command(&cx);
    }
}

pub struct TestEngine {
    pub engine: Rig,
    pub events: UnboundedReceiver<Event>,
    pub internal: UnboundedReceiver<Envelope>,
    pub dir: tempfile::TempDir,
}

pub fn test_engine() -> TestEngine {
    let dir = tempfile::tempdir().unwrap();
    let (events_tx, events) = unbounded_channel();
    let (results, internal) = unbounded_channel();
    let feature = Transfers::new(Setup {
        local_fs: Arc::new(porthmos_lfs::LocalFs::new(dir.path().to_path_buf())),
        store: Box::new(NoStore),
        clock: chrono::Utc::now,
        publish_interval: Duration::ZERO,
        max_parallel: 4,
        on_conflict: ConflictPolicy::Ask,
    });
    let world = World {
        sessions: Mutex::default(),
        next_session: Mutex::default(),
        events: events_tx,
        results,
        tasks: Tasks::new(|name, _, message| panic!("task {name} panicked: {message}")),
        history: Mutex::default(),
    };
    TestEngine { engine: Rig { feature, world }, events, internal, dir }
}

impl TestEngine {
    pub fn add_session(&mut self, name: &str) -> (SessionId, FakeFs) {
        let fs = FakeFs::new();
        let id = self.add_session_with(name, Arc::new(fs.clone()));
        (id, fs)
    }

    pub fn add_session_with(&mut self, name: &str, fs: Arc<dyn FileSystem>) -> SessionId {
        let id = self.engine.world.allocate_id();
        self.engine.world.sessions.lock().unwrap().insert(id, Live { name: name.to_string(), fs });
        id
    }

    pub fn drain(&mut self) -> Vec<Event> {
        std::iter::from_fn(|| self.events.try_recv().ok()).collect()
    }

    pub fn notices(&mut self) -> Vec<(Severity, String)> {
        self.drain()
            .into_iter()
            .filter_map(|event| match event {
                Event::Notice { severity, message } => Some((severity, message.to_string())),
                _ => None,
            })
            .collect()
    }

    pub fn first_notice(&mut self) -> Option<(Severity, String)> {
        self.notices().into_iter().next()
    }

    pub async fn run_internal(&mut self) {
        let done = tokio::time::timeout(Duration::from_secs(2), self.internal.recv())
            .await
            .expect("an internal event within two seconds")
            .expect("the internal channel is open");
        self.engine.handle_internal(done);
    }

    pub async fn settle(&mut self) {
        const QUIET: Duration = Duration::from_millis(300);
        const LIMIT: Duration = Duration::from_secs(10);
        let started = std::time::Instant::now();
        loop {
            match tokio::time::timeout(QUIET, self.internal.recv()).await {
                Ok(Some(done)) => self.engine.handle_internal(done),
                Err(_) if self.busy() && started.elapsed() < LIMIT => {}
                Ok(None) | Err(_) => break,
            }
        }
    }

    fn busy(&self) -> bool {
        // a planning scan has no queue row yet, so the rows alone look idle while the scan is still running
        !self.engine.work.planning.is_empty()
            || self
                .engine
                .transfers
                .rows()
                .iter()
                .any(|row| matches!(row.state, RowState::Scanning | RowState::Running | RowState::Queued))
            || self.engine.world.tasks.live_names().contains(&REMOVE_MOVED_FOLDERS)
    }
}
