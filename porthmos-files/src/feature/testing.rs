//! A stand-in engine: it holds sessions, runs the tasks and answers the feature's calls, nothing more.

use std::{
    any::{Any, TypeId},
    collections::HashMap,
    ops::{Deref, DerefMut},
    sync::Arc,
    time::Duration,
};

use porthmos_kernel::{
    Context, Envelope, Feature, Location, Message, OpenSession, Outbox, PreviewSlot, Services, Session, SessionId,
    Severity, Trail, tasks::Tasks,
};
use porthmos_vfs::{FileSystem, VfsPath, testing::FakeFs};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{EditSetup, Files, Output, RequestId, Setup};
use crate::edit::{EditChoice, EditorExit};

pub(super) type Event = Output;

/// The engine commands the feature serves, so a test reads as what the user asked for.
pub(super) enum Command {
    List { location: Location, path: Option<VfsPath> },
    Reveal { location: Location, path: VfsPath },
    Navigate { location: Location, from: VfsPath, to: VfsPath },
    GoToPath { location: Location, from: VfsPath, text: String },
    CompletePath { location: Location, from: VfsPath, text: String },
    CreateDir { location: Location, path: VfsPath },
    Rename { location: Location, from: VfsPath, to: VfsPath },
    Delete { location: Location, paths: Vec<VfsPath> },
    SetPermissions { location: Location, paths: Vec<VfsPath>, mode: u32, recursive: bool },
    Search { request_id: RequestId, location: Location, root: VfsPath, pattern: String },
    CancelSearch,
    Preview { request_id: RequestId, location: Location, path: VfsPath },
    PreviewHint { request_id: RequestId, location: Location, path: VfsPath },
    CancelPreview { slot: PreviewSlot },
    CountContents { request_id: RequestId, location: Location, folders: Vec<VfsPath> },
    CancelCount,
    Measure { request_id: RequestId, location: Location, paths: Vec<VfsPath> },
    Checksum { request_id: RequestId, location: Location, paths: Vec<VfsPath> },
    CancelProperties { request_id: RequestId },
    AddBookmark { label: String, location: Location, path: VfsPath },
    RemoveBookmark { index: usize },
    EditFile { location: Location, path: VfsPath },
    FinishEdit { edit_id: u64, exit: EditorExit },
    ResolveEdit { edit_id: u64, choice: EditChoice },
    ShowEditDiff { edit_id: u64 },
    CancelEditDownloads,
    Disconnect { session: SessionId },
}

struct Host {
    sessions: HashMap<SessionId, (String, Arc<dyn FileSystem>)>,
    tasks: Tasks,
    events: UnboundedSender<Event>,
    internal: UnboundedSender<Envelope>,
}

impl Services for Host {
    fn report(&self, severity: Severity, message: Message) {
        let _ = self.events.send(Event::Notice { severity, message });
    }

    fn info(&self, message: Message) {
        self.report(Severity::Info, message);
    }

    fn announce(&self, severity: Severity, message: Message) {
        self.report(severity, message);
    }

    fn location_changed(&self, location: Location) {
        let _ = self.events.send(Event::LocationChanged { location });
    }

    fn trail(&self, _session: SessionId) -> Trail {
        Box::new(|_, _, _| {})
    }

    fn record_history(&self, _entry: Box<dyn Any + Send>) {
        unimplemented!("browsing records no history")
    }

    fn emit(&self, _event: Envelope) {
        unimplemented!("the feature has its own event channel")
    }

    fn outbox(&self) -> Outbox {
        let internal = self.internal.clone();
        Arc::new(move |envelope| {
            let _ = internal.send(envelope);
        })
    }

    fn tasks(&self) -> &Tasks {
        &self.tasks
    }

    fn session_for(&self, _connection: &str) -> Option<SessionId> {
        unimplemented!("browsing names sessions by id")
    }

    fn usable_session_for(&self, _connection: &str) -> Option<SessionId> {
        unimplemented!("browsing names sessions by id")
    }

    fn session(&self, session: SessionId) -> Option<Session> {
        self.sessions.get(&session).map(|(connection, _)| Session {
            connection: connection.clone(),
            container: false,
            open: Some(OpenSession { host: String::new(), lost: false }),
        })
    }

    fn reserve_session(&self, _connection: &str) -> SessionId {
        unimplemented!("browsing restores nothing")
    }

    fn capability(&self, session: SessionId, wanted: TypeId) -> Option<Box<dyn Any + Send>> {
        let (_, fs) = self.sessions.get(&session)?;
        (wanted == TypeId::of::<Arc<dyn FileSystem>>()).then(|| Box::new(fs.clone()) as Box<dyn Any + Send>)
    }
}

pub(super) struct StandIn {
    files: Files<Event>,
    host: Host,
    pub(super) tasks: Tasks,
    next_session: SessionId,
}

impl Deref for StandIn {
    type Target = Files<Event>;

    fn deref(&self) -> &Self::Target {
        &self.files
    }
}

impl DerefMut for StandIn {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.files
    }
}

impl StandIn {
    pub(super) fn call<R>(&mut self, call: impl FnOnce(&mut Files<Event>, &Context<'_>) -> R) -> R {
        call(&mut self.files, &Context::new(&self.host))
    }

    pub(super) fn handle_command(&mut self, command: Command) {
        let files = &mut self.files;
        let cx = &Context::new(&self.host);
        match command {
            Command::List { location, path } => files.list(cx, location, path),
            Command::Reveal { location, path } => files.reveal(cx, location, path),
            Command::Navigate { location, from, to } => files.navigate(cx, location, &from, to),
            Command::GoToPath { location, from, text } => files.go_to_path(cx, location, from, text),
            Command::CompletePath { location, from, text } => files.complete_path(cx, location, from, text),
            Command::CreateDir { location, path } => files.create_dir(cx, location, path),
            Command::Rename { location, from, to } => files.rename(cx, location, from, to),
            Command::Delete { location, paths } => files.delete(cx, location, paths),
            Command::SetPermissions { location, paths, mode, recursive } => {
                files.set_permissions(cx, location, paths, mode, recursive)
            }
            Command::Search { request_id, location, root, pattern } => {
                files.search(cx, request_id, location, root, pattern)
            }
            Command::CancelSearch => files.cancel_search(cx),
            Command::Preview { request_id, location, path } => files.preview_now(cx, request_id, location, path),
            Command::PreviewHint { request_id, location, path } => files.hint_preview(cx, request_id, location, path),
            Command::CancelPreview { slot } => files.cancel_preview(cx, slot),
            Command::CountContents { request_id, location, folders } => {
                files.count_contents(cx, request_id, location, folders)
            }
            Command::CancelCount => files.cancel_count(cx),
            Command::Measure { request_id, location, paths } => files.measure(cx, request_id, location, paths),
            Command::Checksum { request_id, location, paths } => files.checksum(cx, request_id, location, paths),
            Command::CancelProperties { request_id } => files.cancel_properties(cx, request_id),
            Command::AddBookmark { label, location, path } => files.add_bookmark(cx, label, location, path),
            Command::RemoveBookmark { index } => files.remove_bookmark(cx, index),
            Command::EditFile { location, path } => files.edit_file(cx, location, path),
            Command::FinishEdit { edit_id, exit } => files.finish_edit(cx, edit_id, exit),
            Command::ResolveEdit { edit_id, choice } => files.resolve_edit(cx, edit_id, choice),
            Command::ShowEditDiff { edit_id } => files.show_edit_diff(cx, edit_id),
            Command::CancelEditDownloads => files.cancel_edit_downloads(cx),
            Command::Disconnect { session } => {
                self.host.sessions.remove(&session);
                files.session_closed(&Context::new(&self.host), session);
            }
        }
        self.call(|files, cx| files.after_command(cx));
    }

    pub(super) fn handle_internal(&mut self, envelope: Envelope) {
        self.files.handle_command(&Context::new(&self.host), envelope);
        self.call(|files, cx| files.after_command(cx));
    }
}

pub(super) struct TestEngine {
    pub(super) engine: StandIn,
    pub(super) events: UnboundedReceiver<Event>,
    pub(super) internal: UnboundedReceiver<Envelope>,
    pub(super) dir: tempfile::TempDir,
}

pub(super) fn test_engine() -> TestEngine {
    let dir = tempfile::tempdir().unwrap();
    let (events_tx, events) = unbounded_channel();
    let (internal_tx, internal) = unbounded_channel();
    let tasks = Tasks::new(|name, _, message| panic!("the {name} task panicked: {message}"));
    let files = Files::new(Setup {
        local_fs: Arc::new(porthmos_lfs::LocalFs::new(dir.path().to_path_buf())),
        events: events_tx.clone(),
        folder_shown: Arc::new(|_, _| {}),
        search_max_depth: 16,
        search_max_results: 1000,
        bookmarks: Default::default(),
        bookmarks_file: dir.path().join("config").join("bookmarks.toml"),
        edit: EditSetup {
            settings: Default::default(),
            env: Default::default(),
            dir: dir.path().join("state").join("edit"),
            clock: chrono::Utc::now,
            local_offset: || chrono::FixedOffset::east_opt(0).unwrap(),
        },
    });
    let host = Host { sessions: HashMap::new(), tasks: tasks.clone(), events: events_tx, internal: internal_tx };
    TestEngine { engine: StandIn { files, host, tasks, next_session: 0 }, events, internal, dir }
}

impl TestEngine {
    pub(super) fn add_session(&mut self, name: &str) -> (SessionId, FakeFs) {
        let fs = FakeFs::new();
        let id = self.add_session_with(name, Arc::new(fs.clone()));
        (id, fs)
    }

    pub(super) fn add_session_with(&mut self, name: &str, fs: Arc<dyn FileSystem>) -> SessionId {
        self.engine.next_session += 1;
        let id = self.engine.next_session;
        self.engine.host.sessions.insert(id, (name.to_string(), fs));
        id
    }

    pub(super) fn drain(&mut self) -> Vec<Event> {
        std::iter::from_fn(|| self.events.try_recv().ok()).collect()
    }

    pub(super) async fn next_event(&mut self) -> Event {
        tokio::time::timeout(Duration::from_secs(2), self.events.recv())
            .await
            .expect("an event within two seconds")
            .expect("the event channel is open")
    }

    pub(super) async fn run_internal(&mut self) {
        let done = tokio::time::timeout(Duration::from_secs(2), self.internal.recv())
            .await
            .expect("an internal event within two seconds")
            .expect("the internal channel is open");
        self.engine.handle_internal(done);
    }

    pub(super) async fn settle(&mut self) {
        const QUIET: std::time::Duration = std::time::Duration::from_millis(300);
        while let Ok(Some(done)) = tokio::time::timeout(QUIET, self.internal.recv()).await {
            self.engine.handle_internal(done);
        }
    }
}
