//! A stand-in engine: sessions, events and task results, with the calls the engine makes on the feature.

use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
};

use porthmos_exec::Exec;
use porthmos_kernel::{
    Context, Envelope, Feature, Location, Message, OpenSession, Outbox, Services, Session, SessionId, Severity, Trail,
    tasks::Tasks,
};
use porthmos_monitor::{CheckOutcome, ContainerDetails, ContainerStat, ResourceList};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{
    ContainersState, ID, LogId, LogState, MonitorState, Output, PortsState, Request, ServerTools, ServicesState,
    TaskEvent,
};

#[derive(Debug, Clone)]
pub enum Event {
    Notice { severity: Severity, message: Message },
    Ports { state: PortsState },
    Connectivity { outcome: CheckOutcome },
    Services { state: ServicesState, node: bool },
    ServiceStatus { unit: String, text: String },
    Monitor { state: MonitorState },
    ProcessEnded,
    Containers { state: ContainersState },
    ContainerDetails { container: porthmos_monitor::ContainerRef, details: Result<Box<ContainerDetails>, Message> },
    ContainerStats { stats: Vec<ContainerStat> },
    ContainerFiles,
    Docker { list: Result<Box<ResourceList>, Message> },
    DockerDetails,
    Log { id: LogId, state: LogState },
}

struct Live {
    name: String,
    exec: Option<Arc<dyn Exec>>,
}

/// The engine's side of [`Services`].
struct World {
    sessions: Mutex<BTreeMap<SessionId, Live>>,
    events: UnboundedSender<Event>,
    results: UnboundedSender<Envelope>,
    tasks: Tasks,
}

impl World {
    fn send_event(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

impl Services for World {
    fn report(&self, severity: Severity, message: Message) {
        self.send_event(Event::Notice { severity, message });
    }
    fn info(&self, message: Message) {
        self.send_event(Event::Notice { severity: Severity::Info, message });
    }
    fn announce(&self, severity: Severity, message: Message) {
        self.send_event(Event::Notice { severity, message });
    }
    fn location_changed(&self, _: Location) {}
    fn trail(&self, _: SessionId) -> Trail {
        Box::new(|_, _, _| {})
    }
    fn record_history(&self, _: Box<dyn Any + Send>) {}
    fn emit(&self, event: Envelope) {
        self.send_event(match event.take::<Output>().expect("an output of the feature") {
            Output::Ports { state, .. } => Event::Ports { state },
            Output::Connectivity { outcome, .. } => Event::Connectivity { outcome },
            Output::Services { state, node, .. } => Event::Services { state, node },
            Output::ServiceStatus { unit, text, .. } => Event::ServiceStatus { unit, text },
            Output::Monitor { state, .. } => Event::Monitor { state },
            Output::ProcessEnded { .. } => Event::ProcessEnded,
            Output::Containers { state, .. } => Event::Containers { state },
            Output::ContainerDetails { container, details, .. } => Event::ContainerDetails { container, details },
            Output::ContainerStats { stats, .. } => Event::ContainerStats { stats },
            Output::ContainerFilesReady { .. } | Output::ContainerFilesOpened { .. } => Event::ContainerFiles,
            Output::Docker { list, .. } => Event::Docker { list },
            Output::DockerDetails { .. } => Event::DockerDetails,
            Output::Log { id, state } => Event::Log { id, state },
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
        unreachable!("the server tools reserve no sessions")
    }
    fn capability(&self, session: SessionId, wanted: TypeId) -> Option<Box<dyn Any + Send>> {
        let exec = self.sessions.lock().unwrap().get(&session)?.exec.clone()?;
        (wanted == TypeId::of::<Arc<dyn Exec>>()).then(|| Box::new(exec) as Box<dyn Any + Send>)
    }
}

impl From<TaskEvent> for Envelope {
    fn from(event: TaskEvent) -> Self {
        Envelope::new(ID, event)
    }
}

/// The feature with a world around it. The feature's fields read through.
pub struct Engine {
    feature: ServerTools,
    world: World,
    pub tasks: Tasks,
}

impl Deref for Engine {
    type Target = ServerTools;
    fn deref(&self) -> &ServerTools {
        &self.feature
    }
}

impl DerefMut for Engine {
    fn deref_mut(&mut self) -> &mut ServerTools {
        &mut self.feature
    }
}

impl Engine {
    pub fn handle_command(&mut self, request: Request) {
        self.handle_internal(Envelope::new(ID, request));
    }

    pub fn handle_internal(&mut self, result: impl Into<Envelope>) {
        self.feature.handle_command(&Context::new(&self.world), result.into());
    }

    pub fn shutdown(&mut self) {
        self.feature.shutdown(&Context::new(&self.world));
    }

    pub fn lose(&mut self, session: SessionId) {
        self.feature.session_lost(&Context::new(&self.world), session);
    }

    pub fn disconnect(&mut self, session: SessionId) {
        self.world.sessions.lock().unwrap().remove(&session);
        self.feature.session_closed(&Context::new(&self.world), session);
    }
}

pub struct TestEngine {
    pub engine: Engine,
    pub events: UnboundedReceiver<Event>,
    pub internal: UnboundedReceiver<Envelope>,
}

pub fn test_engine() -> TestEngine {
    let (events_tx, events) = unbounded_channel();
    let (results, internal) = unbounded_channel();
    let tasks = Tasks::new(|_, _, _| {});
    let world = World { sessions: Default::default(), events: events_tx, results, tasks: tasks.clone() };
    TestEngine { engine: Engine { feature: ServerTools::default(), world, tasks }, events, internal }
}

impl TestEngine {
    fn open(&mut self, name: &str, exec: Option<Arc<dyn Exec>>) -> SessionId {
        let mut sessions = self.engine.world.sessions.lock().unwrap();
        let id = sessions.keys().next_back().map_or(0, |last| last + 1);
        sessions.insert(id, Live { name: name.to_string(), exec });
        id
    }

    /// A session whose connection cannot run commands.
    pub fn add_session(&mut self, name: &str) -> SessionId {
        self.open(name, None)
    }

    pub fn add_exec_session(&mut self, name: &str, exec: Arc<dyn Exec>) -> SessionId {
        self.open(name, Some(exec))
    }

    pub fn notices(&mut self) -> Vec<(Severity, String)> {
        let notice = |event| match event {
            Event::Notice { severity, message } => Some((severity, message.to_string())),
            _ => None,
        };
        self.drain().into_iter().filter_map(notice).collect()
    }

    pub fn drain(&mut self) -> Vec<Event> {
        std::iter::from_fn(|| self.events.try_recv().ok()).collect()
    }
}
