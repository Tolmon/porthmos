use porthmos_exec::{Command, CommandOutput, Exec, ExecError};
use porthmos_kernel::{Context, Message, Outbox, SessionId, Severity, tasks::Scope};
use porthmos_monitor::{
    InitSystem, POLL_TIMEOUT, ParsedServices, Privilege, SHELL_COMMAND, ServiceVerb, ServicesSnapshot, SudoProblem,
    Token, Unit, UnitName, hides_or_reorders_text, parse_services, service_command, services_command, status_command,
    sudo_problem, verb_allowed,
};
use porthmos_protocol::exec_failure;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{Instant, timeout};

use super::{NodeServices, Output, ServerTools, ServicesState, TaskEvent, emit, is_open, runner, send};
use crate::{
    fetch::{FAILURES_BEFORE_NOTICE, first_line, run_change},
    i18n,
};

const STATUS_LIMIT: usize = 16 * 1024;
const SHOWN_NAME_LIMIT: usize = 100;
/// How long the Node may take before the server is asked itself.
const NODE_TIMEOUT: Duration = Duration::from_secs(5);
/// After a change the server itself is asked for this long, until the Node has read it again.
const NODE_SETTLES: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub(super) enum ServicesUpdate {
    Snapshot(Box<ServicesSnapshot>),
    Unavailable(Message),
    Failed(String),
}

fn judge(ran: Result<Result<CommandOutput, ExecError>, tokio::time::error::Elapsed>, token: &Token) -> ServicesUpdate {
    let output = match ran {
        Err(_) => return ServicesUpdate::Failed(i18n::text("services.reason_timeout")),
        Ok(Err(error)) => return ServicesUpdate::Failed(exec_failure(error).to_string()),
        Ok(Ok(output)) => output,
    };
    if output.status != Some(0) {
        return ServicesUpdate::Failed(
            first_line(&output.stderr).unwrap_or_else(|| i18n::text("services.reason_failed")),
        );
    }
    match parse_services(&output.stdout, token) {
        ParsedServices::Linux(snapshot) => ServicesUpdate::Snapshot(snapshot),
        ParsedServices::NoInit => ServicesUpdate::Unavailable(Message::new(i18n::text("services.unavailable_no_init"))),
        ParsedServices::Unsupported { os } => {
            ServicesUpdate::Unavailable(Message::new(i18n::text_with("services.unavailable_not_linux", &[("os", &os)])))
        }
        ParsedServices::Garbled => ServicesUpdate::Failed(i18n::text("services.reason_unreadable")),
    }
}

async fn from_node(node_services: NodeServices, runner: Arc<dyn Exec>) -> Option<ServicesUpdate> {
    let token = Token::new();
    let listing = timeout(NODE_TIMEOUT, node_services(runner, token.as_str().to_string())).await.ok()??;
    match parse_services(listing.as_bytes(), &token) {
        ParsedServices::Linux(snapshot) if !snapshot.units.is_empty() => Some(ServicesUpdate::Snapshot(snapshot)),
        _ => None,
    }
}

async fn fetch(
    runner: Arc<dyn Exec>, node_services: Option<NodeServices>, session: SessionId, generation: u64, outbox: Outbox,
) {
    let mut node = None;
    if let Some(node_services) = node_services {
        let update = from_node(node_services, runner.clone()).await;
        node = Some(update.is_some());
        if let Some(update) = update {
            return send(&outbox, TaskEvent::Services { session, generation, update, node });
        }
    }
    let token = Token::new();
    let ran = timeout(
        POLL_TIMEOUT,
        runner.run_with_input(&Command::shell(SHELL_COMMAND), services_command(&token).as_bytes()),
    )
    .await;
    send(&outbox, TaskEvent::Services { session, generation, update: judge(ran, &token), node });
}

fn clean_status(bytes: &[u8]) -> String {
    let mut text = String::new();
    for character in String::from_utf8_lossy(bytes).chars().filter(|character| {
        (!character.is_control() || matches!(character, '\n' | '\t')) && !hides_or_reorders_text(*character)
    }) {
        if text.len() + character.len_utf8() > STATUS_LIMIT {
            break;
        }
        text.push(character);
    }
    text
}

fn shown_name(name: &str) -> String {
    name.chars()
        .filter(|character| !character.is_control() && !hides_or_reorders_text(*character))
        .take(SHOWN_NAME_LIMIT)
        .collect()
}

fn action_failure(name: &str, privilege: Privilege, output: &CommandOutput) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let problem = (privilege == Privilege::Sudo).then(|| sudo_problem(&stderr)).flatten();
    let key = match problem {
        Some(SudoProblem::NeedsPassword) => "services.needs_password",
        Some(SudoProblem::NotAllowed) => "services.sudo_not_allowed",
        Some(SudoProblem::NotInstalled) => "services.sudo_not_installed",
        None => {
            let reason = first_line(&output.stderr).unwrap_or_else(|| i18n::text("services.reason_failed"));
            return i18n::text_with("services.failed", &[("name", name), ("reason", &reason)]);
        }
    };
    i18n::text_with(key, &[("name", name)])
}

impl ServerTools {
    pub(super) fn start_services(&mut self, context: &Context<'_>, session: SessionId) {
        if self.services_run.has(session) {
            self.replay_services_unavailable(context, session);
            return;
        }
        self.fetch_services(context, session);
    }

    pub(super) fn refresh_services(&mut self, context: &Context<'_>, session: SessionId) {
        if self.services_run.has(session) {
            self.fetch_services(context, session);
        }
    }

    pub(super) fn stop_services(&mut self, session: SessionId) {
        self.services_run.stop(session);
        self.without_node.remove(&session);
        self.services_changed.remove(&session);
    }

    fn replay_services_unavailable(&mut self, context: &Context<'_>, session: SessionId) -> bool {
        let unavailable = self.services_run.slot(session).and_then(|slot| slot.unavailable.clone());
        let replayed = unavailable.is_some();
        if let Some(message) = unavailable {
            emit(context, Output::Services { session, state: ServicesState::Unavailable(message), node: false });
        }
        replayed
    }

    fn fetch_services(&mut self, context: &Context<'_>, session: SessionId) {
        if !is_open(context, session) {
            return;
        }
        let runner = runner(context, session);
        if self.replay_services_unavailable(context, session) {
            return;
        }
        let Some(runner) = runner else {
            let message = Message::new(i18n::text("services.unavailable_no_runner"));
            emit(context, Output::Services { session, state: ServicesState::Unavailable(message), node: false });
            return;
        };
        let Some(generation) = self.services_run.begin(session) else {
            return;
        };
        let outbox = context.outbox();
        let settled = self.services_changed.get(&session).is_none_or(|changed| changed.elapsed() >= NODE_SETTLES);
        let node_services = self.node_services.filter(|_| settled && !self.without_node.contains(&session));
        context.tasks().spawn("services-fetch", Scope::Session(session), move |_| {
            fetch(runner, node_services, session, generation, outbox)
        });
    }

    pub(super) fn services_update(
        &mut self, context: &Context<'_>, session: SessionId, generation: u64, update: ServicesUpdate,
        node: Option<bool>,
    ) {
        let Some(slot) = self.services_run.finish(session, generation) else {
            return;
        };
        let from_node = node == Some(true);
        let (state, notice) = match update {
            ServicesUpdate::Snapshot(snapshot) => {
                slot.failures = 0;
                slot.latest = Some((*snapshot).clone());
                (ServicesState::Snapshot(snapshot), None)
            }
            ServicesUpdate::Unavailable(message) => {
                slot.failures = 0;
                slot.latest = None;
                slot.unavailable = Some(message.clone());
                (ServicesState::Unavailable(message), None)
            }
            ServicesUpdate::Failed(reason) => {
                slot.failures += 1;
                let message = Message::new(i18n::text_with("services.failing", &[("reason", &reason)]));
                let notice = (slot.failures == FAILURES_BEFORE_NOTICE).then(|| message.clone());
                (ServicesState::Failing(message), notice)
            }
        };
        let refetch = self.services_run.take_refetch(session) && !matches!(state, ServicesState::Unavailable(_));
        if let Some(message) = notice {
            context.report(Severity::Warning, message);
        }
        if node == Some(false) {
            self.without_node.insert(session);
        }
        emit(context, Output::Services { session, state, node: from_node });
        if refetch {
            self.fetch_services(context, session);
        }
    }

    pub(super) fn service_changed(&mut self, context: &Context<'_>, session: SessionId) {
        if !self.services_run.has(session) {
            return;
        }
        self.services_changed.insert(session, Instant::now());
        if !self.services_run.queue_refetch(session) {
            self.fetch_services(context, session);
        }
    }

    fn listed_unit(
        &mut self, context: &Context<'_>, session: SessionId, name: &str,
    ) -> Option<(Unit, u32, UnitName, InitSystem)> {
        let snapshot = self.services_run.slot(session).and_then(|slot| slot.latest.as_ref());
        let shown = shown_name(name);
        let Some((unit, uid, init)) = snapshot.and_then(|snapshot| {
            snapshot.units.iter().find(|unit| unit.name == name).map(|u| (u.clone(), snapshot.uid, snapshot.init))
        }) else {
            context.report(Severity::Warning, i18n::text_with("services.unknown_unit", &[("name", &shown)]));
            return None;
        };
        let Some(checked) = UnitName::for_init(init, &unit.name) else {
            context.report(Severity::Warning, i18n::text_with("services.unsafe_name", &[("name", &shown)]));
            return None;
        };
        Some((unit, uid, checked, init))
    }

    pub(super) fn service_action(&mut self, context: &Context<'_>, session: SessionId, name: &str, verb: ServiceVerb) {
        let Some((unit, uid, checked, init)) = self.listed_unit(context, session, name) else {
            return;
        };
        if !verb_allowed(&unit, verb) {
            context.report(Severity::Warning, i18n::text_with("services.not_possible", &[("name", name)]));
            return;
        }
        let Some(runner) = runner(context, session) else {
            context.report(Severity::Warning, i18n::text("services.unavailable_no_runner"));
            return;
        };
        let privilege = Privilege::for_uid(uid);
        let command = service_command(init, verb, &checked, privilege);
        let success_key = match verb {
            ServiceVerb::Start => "services.started",
            ServiceVerb::Stop => "services.stopped",
            ServiceVerb::Restart => "services.restarted",
            ServiceVerb::Reload => "services.reloaded",
            ServiceVerb::Enable => "services.enabled",
            ServiceVerb::Disable => "services.disabled",
        };
        let name = name.to_string();
        let success = i18n::text_with(success_key, &[("name", &name)]);
        let outbox = context.outbox();
        let trail = context.trail(session);
        let summary = command.clone();
        context.tasks().spawn("service-action", Scope::Background, move |_| async move {
            let ran = run_change(runner, command).await;
            trail("service", matches!(&ran, Ok(output) if output.status == Some(0)), &summary);
            let (severity, text) = match ran {
                Ok(output) if output.status == Some(0) => (Severity::Info, success),
                Ok(output) => (Severity::Error, action_failure(&name, privilege, &output)),
                Err(reason) => {
                    (Severity::Error, i18n::text_with("services.failed", &[("name", &name), ("reason", &reason)]))
                }
            };
            send(&outbox, TaskEvent::ServiceActed { session, severity, message: Message::new(text) });
        });
    }

    pub(super) fn service_status(&mut self, context: &Context<'_>, session: SessionId, name: &str) {
        let Some((_, _, checked, init)) = self.listed_unit(context, session, name) else {
            return;
        };
        let Some(runner) = runner(context, session) else {
            context.report(Severity::Warning, i18n::text("services.unavailable_no_runner"));
            return;
        };
        let command = status_command(init, &checked);
        let name = name.to_string();
        let outbox = context.outbox();
        context.tasks().spawn("service-status", Scope::Session(session), move |_| async move {
            let text = match run_change(runner, command).await {
                Ok(output) => {
                    let text = clean_status(&output.stdout);
                    if text.trim().is_empty() { clean_status(&output.stderr) } else { text }
                }
                Err(reason) => i18n::text_with("services.status_failed", &[("name", &name), ("reason", &reason)]),
            };
            send(&outbox, TaskEvent::ServiceStatus { session, unit: name, text });
        });
    }

    pub(super) fn service_status_ready(
        &mut self, context: &Context<'_>, session: SessionId, unit: String, text: String,
    ) {
        if self.services_run.has(session) {
            emit(context, Output::ServiceStatus { session, unit, text });
        }
    }
}

#[cfg(test)]
mod tests;
