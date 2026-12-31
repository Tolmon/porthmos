//! Browsing and editing files in a session or on this computer, plugged into the engine as a feature.
//!
//! The engine calls the methods for the user's commands. Results go out as [`Output`]s on the event channel the
//! feature is built with; reads that must come back first arrive through [`Feature::handle_command`].

mod bookmarks;
mod count;
mod edit;
mod fs;
mod preview;
mod properties;
mod search;
#[cfg(test)]
mod testing;

use std::{
    fmt::Display,
    path::PathBuf,
    sync::{Arc, atomic::AtomicU64},
};

use porthmos_kernel::{
    Context, Envelope, Feature, FeatureId, Location, Message, Notice, PreviewSlot, Reporter, SessionId, Severity,
    tasks::Scope,
};
use porthmos_vfs::{Entry, FileSystem, VfsPath};
use tokio::sync::mpsc::UnboundedSender;

pub use edit::{EditSetup, is_upload_result};
pub use fs::StartFolder;

use crate::{
    bookmarks::{Bookmark, Bookmarks},
    delete_prompt::count::Contents,
    diff::DiffOutcome,
    edit::{EditQuestionKind, EditorCommand},
    path_completion::Completion,
    preview::Preview,
    properties::{Digest, Measured},
};

pub const ID: FeatureId = FeatureId("files");

pub type RequestId = u64;

/// Told of every folder a listing opened, from the listing's task and before the listing is sent.
pub type FolderShownSink = Arc<dyn Fn(Location, VfsPath) + Send + Sync>;

/// What the feature tells the desktop.
#[derive(Debug, Clone)]
pub enum Output {
    Listed { location: Location, path: VfsPath, entries: Vec<Entry> },
    Revealed { location: Location, folder: VfsPath, name: String },
    FreeSpace { location: Location, path: VfsPath, bytes: Option<u64> },
    PathCompleted { location: Location, text: String, completion: Completion },
    PathOpened { location: Location },
    PathRejected { location: Location },
    LocationChanged { location: Location },
    SearchFound { request_id: RequestId, entry: Entry },
    SearchDone { request_id: RequestId, truncated: bool, unreadable: usize },
    SearchFailed { request_id: RequestId, message: Message },
    PreviewReady { request_id: RequestId, name: String, result: Result<Arc<Preview>, Message> },
    ContentsCounted { request_id: RequestId, contents: Contents },
    MeasureProgress { request_id: RequestId, measured: Measured },
    Measured { request_id: RequestId, result: Result<Measured, Message> },
    ChecksumProgress { request_id: RequestId, path: VfsPath, bytes_done: u64, bytes_total: u64 },
    Checksummed { request_id: RequestId, path: VfsPath, result: Result<Digest, Message> },
    Bookmarks(Vec<Bookmark>),
    EditReady { edit_id: u64, file: PathBuf, editor: EditorCommand },
    EditQuestion { edit_id: u64, name: String, kind: EditQuestionKind },
    EditDiff { edit_id: u64, result: Result<Arc<DiffOutcome>, Message> },
    EditsBusy(bool),
    Notice { severity: Severity, message: Message },
}

impl Notice for Output {
    fn notice(severity: Severity, message: Message) -> Self {
        Self::Notice { severity, message }
    }
}

/// The engine's event type: it can carry everything the feature says.
pub trait FilesEvents: From<Output> + Notice + Send + Sync + 'static {}

impl<E: From<Output> + Notice + Send + Sync + 'static> FilesEvents for E {}

/// What the feature's own tasks report back.
enum Internal {
    Edit(edit::EditEvent),
    Preview { slot: PreviewSlot, request_id: RequestId, name: String, result: Result<Preview, Message> },
    PreviewRested { request_id: RequestId, location: Location, path: VfsPath },
}

struct SearchState {
    generation: Arc<AtomicU64>,
    max_depth: usize,
    max_results: usize,
}

/// What the feature is built from.
pub struct Setup<E> {
    pub local_fs: Arc<dyn FileSystem>,
    pub events: UnboundedSender<E>,
    pub folder_shown: FolderShownSink,
    pub search_max_depth: usize,
    pub search_max_results: usize,
    pub bookmarks: Bookmarks,
    pub bookmarks_file: PathBuf,
    pub edit: EditSetup,
}

pub struct Files<E> {
    local_fs: Arc<dyn FileSystem>,
    events: UnboundedSender<E>,
    reporter: Reporter<E>,
    folder_shown: FolderShownSink,
    search: SearchState,
    bookmarks: Bookmarks,
    bookmarks_file: PathBuf,
    previews: preview::PreviewSlots,
    properties: properties::PropertiesState,
    edit: edit::EditState,
}

impl<E: FilesEvents> Files<E> {
    pub fn new(setup: Setup<E>) -> Self {
        Self {
            local_fs: setup.local_fs,
            reporter: Reporter::new(setup.events.clone()),
            events: setup.events,
            folder_shown: setup.folder_shown,
            search: SearchState {
                generation: Arc::new(AtomicU64::new(0)),
                max_depth: setup.search_max_depth,
                max_results: setup.search_max_results,
            },
            bookmarks: setup.bookmarks,
            bookmarks_file: setup.bookmarks_file,
            previews: Default::default(),
            properties: Default::default(),
            edit: edit::EditState::new(setup.edit),
        }
    }

    fn emit(&self, output: Output) {
        let _ = self.events.send(E::from(output));
    }

    fn fs_for(&self, cx: &Context<'_>, location: Location) -> Option<Arc<dyn FileSystem>> {
        match location {
            Location::Local => Some(self.local_fs.clone()),
            Location::Session(session) => cx.capability::<Arc<dyn FileSystem>>(session),
        }
    }
}

impl<E: FilesEvents> Feature for Files<E> {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, cx: &Context<'_>, command: Envelope) {
        match command.take::<Internal>() {
            Ok(Internal::Edit(event)) => self.handle_edit_event(cx, event),
            Ok(Internal::Preview { slot, request_id, name, result }) => {
                self.finish_preview(cx, slot, request_id, name, result)
            }
            Ok(Internal::PreviewRested { request_id, location, path }) => {
                self.preview_rested(cx, request_id, location, path)
            }
            Err(other) => tracing::warn!("the files feature cannot read {other:?}"),
        }
    }

    fn after_command(&mut self, _cx: &Context<'_>) {
        self.publish_edit_busy();
    }

    fn task_panicked(&mut self, cx: &Context<'_>, name: &'static str, scope: Scope) -> bool {
        self.edit_task_panicked(cx, name, scope)
    }

    fn session_closed(&mut self, cx: &Context<'_>, session: SessionId) -> usize {
        self.stop_properties_of(cx, session);
        0
    }
}

fn failure_report(context: impl AsRef<str>, err: &dyn Display) -> Message {
    Message::with_cause(context.as_ref(), err)
}

fn failure_message(location: Location, context: impl AsRef<str>, err: &dyn Display) -> Message {
    match location {
        Location::Local => Message::new(err.to_string()),
        Location::Session(_) => failure_report(context, err),
    }
}
