//! Where the engine meets the features plugged into it: routing, the session broadcast and what they may use.

use std::{
    any::{Any, TypeId},
    sync::{Arc, PoisonError},
};

use porthmos_audit::Outcome;
use porthmos_connections::import::feature as import;
use porthmos_exec::Exec;
use porthmos_files::feature::{self as files, Files};
use porthmos_kernel::{
    AppTrail, Context, Envelope, Feature, Features, OpenSession, Outbox, Services, Session, Step, Trail,
};
use porthmos_monitor::{Container, Privilege};
use porthmos_protocol::Target;
use porthmos_server_tools::{self as server_tools, ContainerChildren, Request};
use porthmos_transfers::feature::{self as transfers, Output, Transfers};
use porthmos_vfs::{FileSystem, PortForwarder};

use super::{Engine, Event, Internal, Location, SessionId};
use crate::{
    Message, Severity,
    history::HistoryEntry,
    tasks::{Scope, Tasks},
};

fn transfer_event(output: Output) -> Event {
    match output {
        Output::TransfersChanged(snapshot) => Event::TransfersChanged(snapshot),
        Output::ConflictsFound { batch_id, files } => Event::ConflictsFound { batch_id, files },
        Output::ConflictsWithdrawn { batch_ids } => Event::ConflictsWithdrawn { batch_ids },
        Output::SyncPlanReady(plan) => Event::SyncPlanReady(plan),
        Output::SyncWithdrawn { sync_ids } => Event::SyncWithdrawn { sync_ids },
    }
}

fn server_tools_event(output: server_tools::Output) -> Event {
    use server_tools::Output;
    match output {
        Output::Ports { session, state } => Event::Ports { session, state },
        Output::Connectivity { session, check, outcome } => Event::Connectivity { session, check, outcome },
        Output::Services { session, state, node } => Event::Services { session, state, node },
        Output::ServiceStatus { session, unit, text } => Event::ServiceStatus { session, unit, text },
        Output::Monitor { session, state, node } => Event::Monitor { session, state, node },
        Output::ProcessEnded { session, pid } => Event::ProcessEnded { session, pid },
        Output::Containers { session, state } => Event::Containers { session, state },
        Output::ContainerDetails { session, container, details } => {
            Event::ContainerDetails { session, container, details }
        }
        Output::ContainerStats { session, stats } => Event::ContainerStats { session, stats },
        Output::Docker { session, kind, list } => Event::Docker { session, kind, list },
        Output::DockerDetails { session, kind, reference, details } => {
            Event::DockerDetails { session, kind, reference, details }
        }
        Output::Log { id, state } => Event::Log { id, state },
        Output::ContainerFilesOpened { session, .. } => Event::ContainerFilesOpened { session },
        Output::ContainerFilesReady { .. } => unreachable!("the engine takes it before"),
    }
}

impl From<files::Output> for Event {
    fn from(output: files::Output) -> Self {
        use files::Output;
        match output {
            Output::Listed { location, path, entries } => Event::Listed { location, path, entries },
            Output::Revealed { location, folder, name } => Event::Revealed { location, folder, name },
            Output::FreeSpace { location, path, bytes } => Event::FreeSpace { location, path, bytes },
            Output::PathCompleted { location, text, completion } => Event::PathCompleted { location, text, completion },
            Output::PathOpened { location } => Event::PathOpened { location },
            Output::PathRejected { location } => Event::PathRejected { location },
            Output::LocationChanged { location } => Event::LocationChanged { location },
            Output::SearchFound { request_id, entry } => Event::SearchFound { request_id, entry },
            Output::SearchDone { request_id, truncated, unreadable } => {
                Event::SearchDone { request_id, truncated, unreadable }
            }
            Output::SearchFailed { request_id, message } => Event::SearchFailed { request_id, message },
            Output::PreviewReady { request_id, name, result } => Event::PreviewReady { request_id, name, result },
            Output::ContentsCounted { request_id, contents } => Event::ContentsCounted { request_id, contents },
            Output::MeasureProgress { request_id, measured } => Event::MeasureProgress { request_id, measured },
            Output::Measured { request_id, result } => Event::Measured { request_id, result },
            Output::ChecksumProgress { request_id, path, bytes_done, bytes_total } => {
                Event::ChecksumProgress { request_id, path, bytes_done, bytes_total }
            }
            Output::Checksummed { request_id, path, result } => Event::Checksummed { request_id, path, result },
            Output::Bookmarks(bookmarks) => Event::Bookmarks(bookmarks),
            Output::EditReady { edit_id, file, editor } => Event::EditReady { edit_id, file, editor },
            Output::EditQuestion { edit_id, name, kind } => Event::EditQuestion { edit_id, name, kind },
            Output::EditDiff { edit_id, result } => Event::EditDiff { edit_id, result },
            Output::EditsBusy(busy) => Event::EditsBusy(busy),
            Output::Notice { severity, message } => porthmos_kernel::Notice::notice(severity, message),
        }
    }
}

pub type ListedContainers = (Vec<Container>, Privilege);

impl Services for Engine {
    #[track_caller]
    fn report(&self, severity: Severity, message: Message) {
        self.reporter.report(severity, message);
    }

    fn info(&self, message: Message) {
        Engine::info(self, message);
    }

    fn announce(&self, severity: Severity, message: Message) {
        Engine::announce(self, severity, message);
    }

    fn location_changed(&self, location: Location) {
        Engine::emit(self, Event::LocationChanged { location });
    }

    fn trail(&self, session: SessionId) -> Trail {
        let trail = self.trail_of(session);
        Box::new(move |action, succeeded, summary| {
            trail.record(action, if succeeded { Outcome::Ok } else { Outcome::Failed }, summary);
        })
    }

    fn app_trail(&self) -> AppTrail {
        let trail = Engine::trail(self, String::new());
        Box::new(move |action, step, summary| {
            let outcome = match step {
                Step::Requested => Outcome::Requested,
                Step::Done => Outcome::Ok,
                Step::Failed => Outcome::Failed,
            };
            trail.record(action, outcome, summary);
        })
    }

    fn record_history(&self, entry: Box<dyn Any + Send>) {
        self.feature_history.lock().unwrap_or_else(PoisonError::into_inner).push(entry);
    }

    fn emit(&self, event: Envelope) {
        let event = match event.to() {
            transfers::ID => match event.take::<Output>() {
                Ok(output) => transfer_event(output),
                Err(event) => Event::Feature(event),
            },
            server_tools::ID => match event.take::<server_tools::Output>() {
                // the session is opened by the engine itself, which only lends itself here
                Ok(server_tools::Output::ContainerFilesReady { parent, name, files }) => {
                    let _ = self.internal.send(Internal::ContainerFiles { parent, name, fs: files.0 });
                    return;
                }
                Ok(server_tools::Output::ContainerFilesOpened { session, name }) => {
                    Engine::emit(self, Event::Connected { session, name: name.clone(), shell_available: false });
                    server_tools_event(server_tools::Output::ContainerFilesOpened { session, name })
                }
                Ok(output) => server_tools_event(output),
                Err(event) => Event::Feature(event),
            },
            import::ID => match event.take::<import::Output>() {
                Ok(output) => output.into(),
                Err(event) => Event::Feature(event),
            },
            _ => Event::Feature(event),
        };
        Engine::emit(self, event);
    }

    fn outbox(&self) -> Outbox {
        let internal = self.internal.clone();
        Arc::new(move |envelope| {
            let _ = internal.send(Internal::Feature(envelope));
        })
    }

    fn tasks(&self) -> &Tasks {
        &self.tasks
    }

    fn session_for(&self, connection: &str) -> Option<SessionId> {
        Engine::session_for(self, connection)
    }

    fn usable_session_for(&self, connection: &str) -> Option<SessionId> {
        let up = |id: &SessionId| !self.book.lost_sessions.contains(id);
        self.book.sessions.iter().rev().find(|(id, live)| live.name == connection && up(id)).map(|(&id, _)| id)
    }

    fn session(&self, session: SessionId) -> Option<Session> {
        let live = self.book.sessions.get(&session);
        let connection = live.map(|live| live.name.clone()).or_else(|| self.history.remembered(session))?;
        Some(Session {
            container: self.book.container_names.contains(&connection),
            open: live.map(|live| OpenSession {
                host: live.entry.host.clone(),
                lost: self.book.lost_sessions.contains(&session),
            }),
            connection,
        })
    }

    fn reserve_session(&self, connection: &str) -> SessionId {
        let id = self.book.allocate_id();
        self.history.remember_session(id, connection.to_string());
        id
    }

    fn capability(&self, session: SessionId, wanted: TypeId) -> Option<Box<dyn Any + Send>> {
        let live = self.book.sessions.get(&session)?;
        if wanted == TypeId::of::<ContainerChildren>() {
            let children = self.book.container_sessions.iter().filter(|(_, parent)| **parent == session);
            let open = children.filter_map(|(id, _)| Some((self.book.sessions.get(id)?.name.clone(), *id)));
            return Some(Box::new(ContainerChildren(open.collect())));
        }
        if wanted == TypeId::of::<Arc<dyn PortForwarder>>() {
            return live.fs.forwarder().map(|forwarder| Box::new(forwarder) as Box<dyn Any + Send>);
        }
        if wanted == TypeId::of::<Arc<dyn FileSystem>>() {
            return Some(Box::new(live.fs.clone()));
        }
        if wanted == TypeId::of::<Arc<dyn Exec>>() {
            return live.exec.clone().map(|exec| Box::new(exec) as Box<dyn Any + Send>);
        }
        // without saved secrets: a feature that logs in again gets none
        if wanted == TypeId::of::<Target>() {
            return Some(Box::new(live.entry.target()));
        }
        if wanted == TypeId::of::<ListedContainers>() {
            let listed = self.listed_containers.lock().unwrap_or_else(PoisonError::into_inner);
            return listed.get(&session).map(|listed| Box::new(listed.clone()) as Box<dyn Any + Send>);
        }
        None
    }
}

impl Engine {
    pub(crate) fn session_for(&self, connection: &str) -> Option<SessionId> {
        self.book.sessions.iter().rev().find(|(_, live)| live.name == connection).map(|(&id, _)| id)
    }

    /// Lends the feature list out for one call, because a feature gets the engine as its context.
    fn with_features<R>(&mut self, call: impl FnOnce(&mut Features, &Context<'_>) -> R) -> R {
        let mut features = std::mem::take(&mut self.features);
        let result = call(&mut features, &Context::new(&*self));
        self.features = features;
        self.store_feature_history();
        result
    }

    /// Lends the transfers feature out for one call, the same way as the other features.
    pub(crate) fn with_transfers<R>(&mut self, call: impl FnOnce(&mut Transfers, &Context<'_>) -> R) -> R {
        let mut transfer = self.transfer.take().expect("the transfers feature is not already lent out");
        let result = call(&mut transfer, &Context::new(&*self));
        self.transfer = Some(transfer);
        self.store_feature_history();
        result
    }

    /// Lends the files feature out for one call, the same way.
    pub(crate) fn with_files<R>(&mut self, call: impl FnOnce(&mut Files<Event>, &Context<'_>) -> R) -> R {
        let mut files = self.files.take().expect("the files feature is not already lent out");
        let result = call(&mut files, &Context::new(&*self));
        self.files = Some(files);
        self.store_feature_history();
        result
    }

    /// `Services` only lends the engine, so what features record waits here until their call returns.
    fn store_feature_history(&mut self) {
        let recorded = std::mem::take(self.feature_history.get_mut().unwrap_or_else(PoisonError::into_inner));
        if recorded.is_empty() {
            return;
        }
        for entry in recorded {
            match entry.downcast::<HistoryEntry>() {
                Ok(entry) => self.store_entry(*entry),
                Err(_) => tracing::warn!("a feature recorded something that is not a history entry"),
            }
        }
        self.publish_history();
    }

    pub(crate) fn route_to_feature(&mut self, envelope: Envelope) {
        let feature = envelope.to();
        if feature == transfers::ID {
            return self.with_transfers(|t, cx| t.handle_command(cx, envelope));
        }
        if feature == files::ID {
            return self.with_files(|f, cx| f.handle_command(cx, envelope));
        }
        if feature == import::ID {
            return self.with_import(|i, cx, _| i.handle_command(cx, envelope));
        }
        if !self.with_features(|features, context| features.route(context, envelope)) {
            tracing::warn!(feature = feature.0, "a message names a feature that is not plugged in");
        }
    }

    pub(crate) fn ask_server_tools(&mut self, request: Request) {
        self.route_to_feature(Envelope::new(server_tools::ID, request));
    }

    pub(crate) fn start_features(&mut self) {
        self.broadcast(|feature, context| feature.started(context));
    }

    pub(crate) fn after_command(&mut self) {
        self.broadcast(|feature, context| feature.after_command(context));
    }

    pub(crate) fn shutdown_features(&mut self) {
        self.broadcast(|feature, context| feature.shutdown(context));
    }

    pub(crate) fn session_connected(&mut self, session: SessionId, connection: &str) {
        self.broadcast(|feature, context| feature.session_connected(context, session, connection));
    }

    /// How many transfers the features cancelled.
    pub(crate) fn session_closed(&mut self, session: SessionId) -> usize {
        let mut cancelled = 0;
        self.broadcast(|feature, context| cancelled += feature.session_closed(context, session));
        cancelled
    }

    /// Whether a feature took the panic over.
    pub(crate) fn task_panicked(&mut self, name: &'static str, scope: Scope) -> bool {
        let mut taken = false;
        self.broadcast(|feature, context| taken |= feature.task_panicked(context, name, scope));
        taken
    }

    pub(crate) fn session_lost(&mut self, session: SessionId) {
        self.broadcast(|feature, context| feature.session_lost(context, session));
    }

    pub(crate) fn connection_renamed(&mut self, old: &str, new: &str) {
        self.broadcast(|feature, context| feature.connection_renamed(context, old, new));
    }

    pub(crate) fn connection_deleted(&mut self, connection: &str) {
        self.broadcast(|feature, context| feature.connection_deleted(context, connection));
    }

    fn broadcast(&mut self, mut call: impl FnMut(&mut dyn Feature, &Context<'_>)) {
        // a panic while the feature was lent out loses it; the engine's drop must not panic again
        if self.transfer.is_some() {
            self.with_transfers(|transfer, context| call(transfer, context));
        }
        if self.files.is_some() {
            self.with_files(|files, context| call(files, context));
        }
        self.with_features(|features, context| features.each(|feature| call(feature, context)));
    }
}

#[cfg(test)]
mod tests;
