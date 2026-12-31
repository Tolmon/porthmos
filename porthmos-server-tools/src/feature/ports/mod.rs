use porthmos_exec::{Command, CommandOutput, Exec, ExecError};
use porthmos_kernel::{Context, Message, Outbox, SessionId, Severity, tasks::Scope};
use porthmos_monitor::{POLL_TIMEOUT, ParsedPorts, PortsSnapshot, SHELL_COMMAND, Token, parse_ports, ports_command};
use porthmos_protocol::exec_failure;
use std::sync::Arc;
use tokio::time::timeout;

use super::{Output, PortsState, ServerTools, TaskEvent, emit, is_open, runner, send};
use crate::{
    fetch::{FAILURES_BEFORE_NOTICE, first_line},
    i18n,
};

#[derive(Debug)]
pub(super) enum PortsUpdate {
    Snapshot(Box<PortsSnapshot>),
    Unavailable(Message),
    Failed(String),
}

fn judge(ran: Result<Result<CommandOutput, ExecError>, tokio::time::error::Elapsed>, token: &Token) -> PortsUpdate {
    let output = match ran {
        Err(_) => return PortsUpdate::Failed(i18n::text("ports.reason_timeout")),
        Ok(Err(error)) => return PortsUpdate::Failed(exec_failure(error).to_string()),
        Ok(Ok(output)) => output,
    };
    if output.status != Some(0) {
        return PortsUpdate::Failed(first_line(&output.stderr).unwrap_or_else(|| i18n::text("ports.reason_failed")));
    }
    match parse_ports(&output.stdout, token) {
        ParsedPorts::Linux(snapshot) => PortsUpdate::Snapshot(snapshot),
        ParsedPorts::Unsupported { os } => {
            PortsUpdate::Unavailable(Message::new(i18n::text_with("ports.unavailable_not_linux", &[("os", &os)])))
        }
        ParsedPorts::Garbled => PortsUpdate::Failed(i18n::text("ports.reason_unreadable")),
    }
}

async fn fetch(runner: Arc<dyn Exec>, session: SessionId, generation: u64, outbox: Outbox) {
    let token = Token::new();
    let ran =
        timeout(POLL_TIMEOUT, runner.run_with_input(&Command::shell(SHELL_COMMAND), ports_command(&token).as_bytes()))
            .await;
    send(&outbox, TaskEvent::Ports { session, generation, update: judge(ran, &token) });
}

impl ServerTools {
    pub(super) fn start_ports(&mut self, context: &Context<'_>, session: SessionId) {
        if self.ports_run.has(session) {
            self.replay_ports_unavailable(context, session);
            return;
        }
        self.fetch_ports(context, session);
    }

    pub(super) fn refresh_ports(&mut self, context: &Context<'_>, session: SessionId) {
        if self.ports_run.has(session) {
            self.fetch_ports(context, session);
        }
    }

    fn replay_ports_unavailable(&mut self, context: &Context<'_>, session: SessionId) -> bool {
        let unavailable = self.ports_run.slot(session).and_then(|slot| slot.unavailable.clone());
        let replayed = unavailable.is_some();
        if let Some(message) = unavailable {
            emit(context, Output::Ports { session, state: PortsState::Unavailable(message) });
        }
        replayed
    }

    fn fetch_ports(&mut self, context: &Context<'_>, session: SessionId) {
        if !is_open(context, session) {
            return;
        }
        let runner = runner(context, session);
        if self.replay_ports_unavailable(context, session) {
            return;
        }
        let Some(runner) = runner else {
            let message = Message::new(i18n::text("ports.unavailable_no_runner"));
            emit(context, Output::Ports { session, state: PortsState::Unavailable(message) });
            return;
        };
        let Some(generation) = self.ports_run.begin(session) else {
            return;
        };
        let outbox = context.outbox();
        context
            .tasks()
            .spawn("ports-fetch", Scope::Session(session), move |_| fetch(runner, session, generation, outbox));
    }

    pub(super) fn ports_update(
        &mut self, context: &Context<'_>, session: SessionId, generation: u64, update: PortsUpdate,
    ) {
        let Some(slot) = self.ports_run.finish(session, generation) else {
            return;
        };
        let (state, notice) = match update {
            PortsUpdate::Snapshot(snapshot) => {
                slot.failures = 0;
                (PortsState::Snapshot(snapshot), None)
            }
            PortsUpdate::Unavailable(message) => {
                slot.failures = 0;
                slot.unavailable = Some(message.clone());
                (PortsState::Unavailable(message), None)
            }
            PortsUpdate::Failed(reason) => {
                slot.failures += 1;
                let message = Message::new(i18n::text_with("ports.failing", &[("reason", &reason)]));
                let notice = (slot.failures == FAILURES_BEFORE_NOTICE).then(|| message.clone());
                (PortsState::Failing(message), notice)
            }
        };
        if let Some(message) = notice {
            context.report(Severity::Warning, message);
        }
        emit(context, Output::Ports { session, state });
    }
}

#[cfg(test)]
mod tests;
