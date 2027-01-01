//! The server tools, plugged into the engine as a feature.
//!
//! The engine sends a [`Request`] for each of the user's commands; results of the feature's own tasks come back
//! the same way. What the desktop should hear of goes out as an [`Output`].

mod checks;
mod containers;
mod docker;
mod logs;
mod monitor;
mod ports;
mod services;
#[cfg(test)]
mod testing;

use std::{
    collections::{HashMap, HashSet},
    fmt,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Message, Outbox, SessionId, Severity};
use porthmos_monitor::{
    Check, CheckOutcome, Container, ContainerDetails, ContainerRef, ContainerStat, ContainerVerb, ContainersSnapshot,
    DockerTask, LogLine, LogSource, Nice, PortsSnapshot, Privilege, ResourceDetails, ResourceKind, ResourceList,
    ResourceRef, ResourceVerb, ServiceVerb, ServicesSnapshot, Signal as ProcessSignal, Snapshot as HealthSnapshot,
};
use porthmos_vfs::FileSystem;
use tokio::time::Instant;

use crate::fetch::Fetches;

pub const ID: FeatureId = FeatureId("server-tools");

pub type LogId = u64;

/// The containers of each session's list on screen. The engine shares it, to answer other features about them.
pub type Listing = Arc<Mutex<HashMap<SessionId, (Vec<Container>, Privilege)>>>;

/// The open container sessions of one session, by name: the capability the engine offers for it.
pub struct ContainerChildren(pub Vec<(String, SessionId)>);

/// Asks the Node of a server for its services, as the listing `parse_services` reads under the token given. `None`:
/// no Node answers with a whole and recent list.
pub type NodeServices = fn(Arc<dyn Exec>, String) -> Pin<Box<dyn Future<Output = Option<String>> + Send>>;

/// Asks the Node of a server for its health: the snapshot and how old it is. `None`: no Node answers with all the
/// probe over the shell would show.
pub type NodeHealth = fn(Arc<dyn Exec>) -> HealthReading;

/// What `NodeHealth` gives once it has asked.
pub type HealthReading = Pin<Box<dyn Future<Output = Option<(HealthSnapshot, Duration)>> + Send>>;

/// A container's files, for the engine to open as a session.
#[derive(Clone)]
pub struct OpenedFiles(pub Arc<dyn FileSystem>);

impl fmt::Debug for OpenedFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("OpenedFiles")
    }
}

/// What the user asks of the server tools.
#[derive(Debug, Clone)]
pub enum Request {
    StartPorts { session: SessionId },
    RefreshPorts { session: SessionId },
    StopPorts { session: SessionId },
    CheckConnectivity { session: SessionId, check: Check },
    StartServices { session: SessionId },
    RefreshServices { session: SessionId },
    StopServices { session: SessionId },
    ServiceAction { session: SessionId, unit: String, verb: ServiceVerb },
    ServiceStatus { session: SessionId, unit: String },
    StartMonitor { session: SessionId },
    RefreshMonitor { session: SessionId, pair: bool },
    StopMonitor { session: SessionId },
    SignalProcess { session: SessionId, pid: u32, name: String, signal: ProcessSignal },
    ReniceProcess { session: SessionId, pid: u32, name: String, nice: Nice },
    StartContainers { session: SessionId },
    RefreshContainers { session: SessionId },
    StopContainers { session: SessionId },
    ContainerAction { session: SessionId, container: ContainerRef, verb: ContainerVerb },
    ContainerDetails { session: SessionId, container: ContainerRef },
    ContainerStats { session: SessionId },
    OpenContainerFiles { session: SessionId, container: ContainerRef },
    ListDocker { session: SessionId, kind: ResourceKind },
    DockerTask { session: SessionId, task: DockerTask },
    DockerAction { session: SessionId, kind: ResourceKind, reference: ResourceRef, verb: ResourceVerb },
    DockerDetails { session: SessionId, kind: ResourceKind, reference: ResourceRef },
    StartLog { id: LogId, session: SessionId, source: LogSource, initial_lines: u32 },
    StopLog { id: LogId },
}

#[derive(Debug, Clone)]
pub enum MonitorState {
    Snapshot(Box<HealthSnapshot>),
    Unavailable(Message),
    Failing(Message),
}

#[derive(Debug, Clone)]
pub enum ContainersState {
    Snapshot(Box<ContainersSnapshot>),
    Unavailable(Message),
    Failing(Message),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LogState {
    Started,
    Lines { lines: Vec<LogLine>, skipped: u64 },
    Ended(Message),
    Unavailable(Message),
}

#[derive(Debug, Clone)]
pub enum PortsState {
    Snapshot(Box<PortsSnapshot>),
    Unavailable(Message),
    Failing(Message),
}

#[derive(Debug, Clone)]
pub enum ServicesState {
    Snapshot(Box<ServicesSnapshot>),
    Unavailable(Message),
    Failing(Message),
}

/// What the feature tells the desktop.
#[derive(Debug, Clone)]
pub enum Output {
    Ports {
        session: SessionId,
        state: PortsState,
    },
    Connectivity {
        session: SessionId,
        check: Check,
        outcome: CheckOutcome,
    },
    Services {
        session: SessionId,
        state: ServicesState,
        /// The server's Node gave this list, not a command on the server.
        node: bool,
    },
    ServiceStatus {
        session: SessionId,
        unit: String,
        text: String,
    },
    Monitor {
        session: SessionId,
        state: MonitorState,
        /// The server's Node gave this snapshot, not a command on the server.
        node: bool,
    },
    ProcessEnded {
        session: SessionId,
        pid: u32,
    },
    Containers {
        session: SessionId,
        state: ContainersState,
    },
    ContainerDetails {
        session: SessionId,
        container: ContainerRef,
        details: Result<Box<ContainerDetails>, Message>,
    },
    ContainerStats {
        session: SessionId,
        stats: Vec<ContainerStat>,
    },
    /// The container's files are read; the engine opens them as a session.
    ContainerFilesReady {
        parent: SessionId,
        name: String,
        files: OpenedFiles,
    },
    /// The container's files were open already, as this session.
    ContainerFilesOpened {
        session: SessionId,
        name: String,
    },
    Docker {
        session: SessionId,
        kind: ResourceKind,
        list: Result<Box<ResourceList>, Message>,
    },
    DockerDetails {
        session: SessionId,
        kind: ResourceKind,
        reference: ResourceRef,
        details: Result<ResourceDetails, Message>,
    },
    Log {
        id: LogId,
        state: LogState,
    },
}

/// What the feature's own tasks report back.
enum TaskEvent {
    Ports {
        session: SessionId,
        generation: u64,
        update: ports::PortsUpdate,
    },
    Connectivity {
        session: SessionId,
        generation: u64,
        check: Check,
        outcome: CheckOutcome,
    },
    Services {
        session: SessionId,
        generation: u64,
        update: services::ServicesUpdate,
        /// Whether the Node's list was used; `None` when it was not asked.
        node: Option<bool>,
    },
    ServiceActed {
        session: SessionId,
        severity: Severity,
        message: Message,
    },
    ServiceStatus {
        session: SessionId,
        unit: String,
        text: String,
    },
    Monitor {
        session: SessionId,
        generation: u64,
        update: monitor::MonitorUpdate,
    },
    /// The Node was asked for a snapshot and gave none.
    WithoutNodeHealth {
        session: SessionId,
        generation: u64,
    },
    ProcessChanged {
        session: SessionId,
        severity: Severity,
        message: Message,
        ended: Option<u32>,
    },
    Containers {
        session: SessionId,
        generation: u64,
        update: containers::ContainersUpdate,
    },
    ContainerActed {
        session: SessionId,
        severity: Severity,
        message: Message,
    },
    ContainerDetails {
        session: SessionId,
        container: ContainerRef,
        details: Result<Box<ContainerDetails>, Message>,
    },
    ContainerStats {
        session: SessionId,
        stats: Vec<ContainerStat>,
    },
    ContainerFiles {
        parent: SessionId,
        name: String,
        opened: Result<OpenedFiles, Message>,
    },
    Docker {
        session: SessionId,
        generation: u64,
        kind: ResourceKind,
        list: Result<Box<ResourceList>, Message>,
    },
    DockerChanged {
        session: SessionId,
        kind: ResourceKind,
        severity: Severity,
        message: Message,
    },
    DockerDetails {
        session: SessionId,
        kind: ResourceKind,
        reference: ResourceRef,
        details: Result<ResourceDetails, Message>,
    },
    Log {
        id: LogId,
        run: u64,
        state: LogState,
    },
    LogEnded {
        id: LogId,
        run: u64,
        state: LogState,
    },
}

fn send(outbox: &Outbox, event: TaskEvent) {
    outbox(Envelope::new(ID, event));
}

fn emit(context: &Context<'_>, output: Output) {
    context.emit(ID, output);
}

/// How commands run on an open session; `None` when its connection cannot run any.
fn runner(context: &Context<'_>, session: SessionId) -> Option<Arc<dyn Exec>> {
    context.capability(session)
}

fn is_open(context: &Context<'_>, session: SessionId) -> bool {
    context.session(session).is_some_and(|found| found.open.is_some())
}

#[derive(Default)]
pub struct ServerTools {
    ports_run: Fetches<()>,
    check_run: Fetches<()>,
    services_run: Fetches<ServicesSnapshot>,
    node_services: Option<NodeServices>,
    /// Sessions whose Node did not answer: not asked again until the list is reopened.
    without_node: HashSet<SessionId>,
    /// When a service was last changed from here; the Node's reading may be from before.
    services_changed: HashMap<SessionId, Instant>,
    monitor_run: monitor::MonitorRun,
    containers_run: Fetches<ContainersSnapshot>,
    listing: Listing,
    listed_containers: HashSet<(SessionId, ContainerRef)>,
    details_waiting: HashMap<SessionId, Option<ContainerRef>>,
    stats_waiting: HashSet<SessionId>,
    docker_run: Fetches<ResourceList>,
    docker_kind: HashMap<SessionId, ResourceKind>,
    listed_projects: HashSet<(SessionId, ContainerRef)>,
    logs_run: logs::LogsRun,
}

impl ServerTools {
    pub fn new(listing: Listing) -> Self {
        Self { listing, ..Self::default() }
    }

    pub fn with_node_health(mut self, node_health: Option<NodeHealth>) -> Self {
        self.monitor_run.node_health = node_health;
        self
    }

    pub fn with_node_services(mut self, node_services: Option<NodeServices>) -> Self {
        self.node_services = node_services;
        self
    }

    fn request(&mut self, context: &Context<'_>, request: Request) {
        match request {
            Request::StartPorts { session } => self.start_ports(context, session),
            Request::RefreshPorts { session } => self.refresh_ports(context, session),
            Request::StopPorts { session } => self.ports_run.stop(session),
            Request::CheckConnectivity { session, check } => self.check_connectivity(context, session, check),
            Request::StartServices { session } => self.start_services(context, session),
            Request::RefreshServices { session } => self.refresh_services(context, session),
            Request::StopServices { session } => self.stop_services(session),
            Request::ServiceAction { session, unit, verb } => self.service_action(context, session, &unit, verb),
            Request::ServiceStatus { session, unit } => self.service_status(context, session, &unit),
            Request::StartMonitor { session } => self.start_monitor(context, session),
            Request::RefreshMonitor { session, pair } => self.refresh_monitor(context, session, pair),
            Request::StopMonitor { session } => self.stop_monitor(session),
            Request::SignalProcess { session, pid, name, signal } => {
                self.signal_process(context, session, pid, &name, signal)
            }
            Request::ReniceProcess { session, pid, name, nice } => {
                self.renice_process(context, session, pid, &name, nice)
            }
            Request::StartContainers { session } => self.start_containers(context, session),
            Request::RefreshContainers { session } => self.refresh_containers(context, session),
            Request::StopContainers { session } => self.stop_containers(session),
            Request::ContainerAction { session, container, verb } => {
                self.container_action(context, session, &container, verb)
            }
            Request::ContainerDetails { session, container } => self.container_details(context, session, &container),
            Request::ContainerStats { session } => self.container_stats(context, session),
            Request::OpenContainerFiles { session, container } => {
                self.open_container_files(context, session, &container)
            }
            Request::ListDocker { session, kind } => self.list_docker(context, session, kind),
            Request::DockerTask { session, task } => self.docker_task(context, session, task),
            Request::DockerAction { session, kind, reference, verb } => {
                self.docker_action(context, session, kind, &reference, verb)
            }
            Request::DockerDetails { session, kind, reference } => {
                self.docker_details(context, session, kind, &reference)
            }
            Request::StartLog { id, session, source, initial_lines } => {
                self.start_log(context, id, session, &source, initial_lines)
            }
            Request::StopLog { id } => self.stop_log(id),
        }
    }

    fn task_result(&mut self, context: &Context<'_>, event: TaskEvent) {
        match event {
            TaskEvent::Ports { session, generation, update } => self.ports_update(context, session, generation, update),
            TaskEvent::Connectivity { session, generation, check, outcome } => {
                self.connectivity_checked(context, session, generation, check, outcome)
            }
            TaskEvent::Services { session, generation, update, node } => {
                self.services_update(context, session, generation, update, node)
            }
            TaskEvent::ServiceActed { session, severity, message } => {
                context.report(severity, message);
                self.service_changed(context, session);
            }
            TaskEvent::ServiceStatus { session, unit, text } => self.service_status_ready(context, session, unit, text),
            TaskEvent::Monitor { session, generation, update } => {
                self.monitor_update(context, session, generation, update)
            }
            TaskEvent::WithoutNodeHealth { session, generation } => self.without_node_health(session, generation),
            TaskEvent::ProcessChanged { session, severity, message, ended } => {
                context.report(severity, message);
                if let Some(pid) = ended {
                    emit(context, Output::ProcessEnded { session, pid });
                }
                self.refresh_monitor(context, session, false);
            }
            TaskEvent::Containers { session, generation, update } => {
                self.containers_update(context, session, generation, update)
            }
            TaskEvent::ContainerActed { session, severity, message } => {
                context.report(severity, message);
                self.containers_changed(context, session);
            }
            TaskEvent::ContainerDetails { session, container, details } => {
                self.container_details_ready(context, session, container, details)
            }
            TaskEvent::ContainerStats { session, stats } => self.container_stats_ready(context, session, stats),
            TaskEvent::ContainerFiles { parent, name, opened } => {
                self.container_files_ready(context, parent, name, opened)
            }
            TaskEvent::Docker { session, generation, kind, list } => {
                self.docker_listed(context, session, generation, kind, list)
            }
            TaskEvent::DockerChanged { session, kind, severity, message } => {
                context.report(severity, message);
                self.docker_changed(context, session, kind);
            }
            TaskEvent::DockerDetails { session, kind, reference, details } => {
                self.docker_details_ready(context, session, kind, reference, details)
            }
            TaskEvent::Log { id, run, state } => self.log_progressed(context, id, run, state),
            TaskEvent::LogEnded { id, run, state } => self.log_ended(context, id, run, state),
        }
    }
}

impl Feature for ServerTools {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        match command.take::<Request>().map_err(Envelope::take::<TaskEvent>) {
            Ok(request) => self.request(context, request),
            Err(Ok(event)) => self.task_result(context, event),
            Err(Err(_)) => {}
        }
    }

    /// Nothing that finishes from now on starts another fetch or is shown; a finished change is still reported.
    fn shutdown(&mut self, _context: &Context<'_>) {
        *self = Self::new(self.listing.clone())
            .with_node_services(self.node_services)
            .with_node_health(self.monitor_run.node_health);
    }

    fn session_closed(&mut self, context: &Context<'_>, session: SessionId) -> usize {
        self.stop_monitor(session);
        self.stop_containers(session);
        self.forget_listed_containers(session);
        self.lose_logs_of(context, session);
        self.ports_run.stop(session);
        self.check_run.stop(session);
        self.stop_services(session);
        0
    }

    fn session_lost(&mut self, context: &Context<'_>, session: SessionId) {
        self.ports_run.stop(session);
        self.stop_services(session);
        self.stop_monitor(session);
        self.stop_containers(session);
        self.lose_logs_of(context, session);
    }
}
