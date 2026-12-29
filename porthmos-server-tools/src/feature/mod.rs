//! The server tools, plugged into the engine as a feature.
//!
//! The engine sends a [`Request`] for each of the user's commands; results of the feature's own tasks come back
//! the same way. What the desktop should hear of goes out as an [`Output`].

mod checks;
mod ports;
mod services;
#[cfg(test)]
mod testing;

use std::sync::Arc;

use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Message, Outbox, SessionId};
use porthmos_monitor::{Check, CheckOutcome, PortsSnapshot, ServiceVerb, ServicesSnapshot};

use crate::fetch::Fetches;

pub const ID: FeatureId = FeatureId("server-tools");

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
    Ports { session: SessionId, state: PortsState },
    Connectivity { session: SessionId, check: Check, outcome: CheckOutcome },
    Services { session: SessionId, state: ServicesState },
    ServiceStatus { session: SessionId, unit: String, text: String },
}

/// What the feature's own tasks report back.
enum TaskEvent {
    Ports { session: SessionId, generation: u64, update: ports::PortsUpdate },
    Connectivity { session: SessionId, generation: u64, check: Check, outcome: CheckOutcome },
    Services { session: SessionId, generation: u64, update: services::ServicesUpdate },
    ServiceActed { session: SessionId, severity: porthmos_kernel::Severity, message: Message },
    ServiceStatus { session: SessionId, unit: String, text: String },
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
}

impl ServerTools {
    fn request(&mut self, context: &Context<'_>, request: Request) {
        match request {
            Request::StartPorts { session } => self.start_ports(context, session),
            Request::RefreshPorts { session } => self.refresh_ports(context, session),
            Request::StopPorts { session } => self.ports_run.stop(session),
            Request::CheckConnectivity { session, check } => self.check_connectivity(context, session, check),
            Request::StartServices { session } => self.start_services(context, session),
            Request::RefreshServices { session } => self.refresh_services(context, session),
            Request::StopServices { session } => self.services_run.stop(session),
            Request::ServiceAction { session, unit, verb } => self.service_action(context, session, &unit, verb),
            Request::ServiceStatus { session, unit } => self.service_status(context, session, &unit),
        }
    }

    fn task_result(&mut self, context: &Context<'_>, event: TaskEvent) {
        match event {
            TaskEvent::Ports { session, generation, update } => self.ports_update(context, session, generation, update),
            TaskEvent::Connectivity { session, generation, check, outcome } => {
                self.connectivity_checked(context, session, generation, check, outcome)
            }
            TaskEvent::Services { session, generation, update } => {
                self.services_update(context, session, generation, update)
            }
            TaskEvent::ServiceActed { session, severity, message } => {
                context.report(severity, message);
                self.service_changed(context, session);
            }
            TaskEvent::ServiceStatus { session, unit, text } => self.service_status_ready(context, session, unit, text),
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

    /// Nothing that finishes from now on starts another fetch or is shown; a finished service action is still
    /// reported.
    fn shutdown(&mut self, _context: &Context<'_>) {
        *self = Self::default();
    }

    fn session_closed(&mut self, _context: &Context<'_>, session: SessionId) -> usize {
        self.ports_run.stop(session);
        self.check_run.stop(session);
        self.services_run.stop(session);
        0
    }

    fn session_lost(&mut self, _context: &Context<'_>, session: SessionId) {
        self.ports_run.stop(session);
        self.services_run.stop(session);
    }
}
