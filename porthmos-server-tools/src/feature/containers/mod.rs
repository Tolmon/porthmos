use std::{
    sync::{Arc, PoisonError},
    time::Duration,
};

use porthmos_exec::{Command, CommandOutput, Exec, ExecError};
use porthmos_kernel::{Context, Message, Outbox, SessionId, Severity, tasks::Scope};
use porthmos_monitor::{
    Container, ContainerDetails, ContainerRef, ContainerVerb, ContainersSnapshot, DockerProblem, POLL_TIMEOUT,
    ParsedContainers, ParsedInspect, Privilege, SHELL_COMMAND, SudoFallback, SudoProblem, Token, container_allows,
    container_command, containers_command, inspect_command, parse_containers, parse_inspect, sudo_problem,
};
use porthmos_protocol::exec_failure;
use tokio::time::timeout;

use super::{ContainersState, Output, ServerTools, TaskEvent, emit, is_open, runner, send};
use crate::{
    fetch::{first_line, run_change_within},
    i18n,
};

mod files;

pub(crate) const ACTION_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(super) enum ContainersUpdate {
    Snapshot(Box<ContainersSnapshot>),
    NotLinux(Message),
    Blocked(Message),
    Failed(String),
}

fn judge(
    ran: Result<Result<CommandOutput, ExecError>, tokio::time::error::Elapsed>, token: &Token,
) -> ContainersUpdate {
    let output = match ran {
        Err(_) => return ContainersUpdate::Failed(i18n::text("containers.reason_timeout")),
        Ok(Err(error)) => return ContainersUpdate::Failed(exec_failure(error).to_string()),
        Ok(Ok(output)) => output,
    };
    if output.status != Some(0) {
        return ContainersUpdate::Failed(
            first_line(&output.stderr).unwrap_or_else(|| i18n::text("containers.reason_failed")),
        );
    }
    match parse_containers(&output.stdout, token) {
        ParsedContainers::Linux(snapshot) => ContainersUpdate::Snapshot(snapshot),
        ParsedContainers::Unsupported { os } => ContainersUpdate::NotLinux(not_linux(&os)),
        ParsedContainers::Garbled => ContainersUpdate::Failed(i18n::text("containers.reason_unreadable")),
        problem => ContainersUpdate::Blocked(listing_problem(problem, |_| Message::new(String::new()))),
    }
}

fn not_linux(os: &str) -> Message {
    Message::new(i18n::text_with("containers.unavailable_not_linux", &[("os", os)]))
}

pub(super) fn listing_problem(problem: ParsedContainers, failed: impl Fn(String) -> Message) -> Message {
    let key = match problem {
        ParsedContainers::NoDocker => "containers.unavailable_no_docker",
        ParsedContainers::NotRunning => "containers.unavailable_not_running",
        ParsedContainers::NoAccess(Some(SudoProblem::NeedsPassword)) => "containers.unavailable_needs_password",
        ParsedContainers::NoAccess(Some(SudoProblem::NotAllowed)) => "containers.unavailable_sudo_not_allowed",
        ParsedContainers::NoAccess(Some(SudoProblem::NotInstalled)) => "containers.unavailable_sudo_not_installed",
        ParsedContainers::NoAccess(None) => "containers.unavailable_no_access",
        ParsedContainers::Unsupported { os } => return not_linux(&os),
        ParsedContainers::Linux(_) | ParsedContainers::Garbled => {
            return failed(i18n::text("containers.reason_unreadable"));
        }
    };
    Message::new(i18n::text(key))
}

async fn fetch(runner: Arc<dyn Exec>, session: SessionId, generation: u64, outbox: Outbox) {
    let token = Token::new();
    let script = containers_command(&token, SudoFallback::Allowed);
    let ran = timeout(POLL_TIMEOUT, runner.run_with_input(&Command::shell(SHELL_COMMAND), script.as_bytes())).await;
    send(&outbox, TaskEvent::Containers { session, generation, update: judge(ran, &token) });
}

pub(crate) struct DetailsFailure {
    pub reason: String,
    pub gone: bool,
}

fn unread(reason: String) -> DetailsFailure {
    DetailsFailure { reason, gone: false }
}

async fn inspect(
    runner: Arc<dyn Exec>, container: &ContainerRef, privilege: Privilege,
) -> Result<ContainerDetails, DetailsFailure> {
    let token = Token::new();
    let script = inspect_command(&token, container, privilege);
    let output = timeout(POLL_TIMEOUT, runner.run_with_input(&Command::shell(SHELL_COMMAND), script.as_bytes()))
        .await
        .map_err(|_| unread(i18n::text("containers.reason_timeout")))?
        .map_err(|error| unread(exec_failure(error).to_string()))?;
    let (key, gone) = match parse_inspect(&output.stdout, &token) {
        ParsedInspect::Found(details) => return Ok(*details),
        ParsedInspect::Problem(DockerProblem::NoSuchContainer) => ("containers.reason_gone", true),
        ParsedInspect::Problem(DockerProblem::NoDocker) => ("containers.reason_no_docker", false),
        ParsedInspect::Problem(DockerProblem::NotRunning) => ("containers.reason_not_running", false),
        ParsedInspect::Problem(DockerProblem::NoAccess) => ("containers.reason_no_access", false),
        ParsedInspect::Unsupported | ParsedInspect::Garbled => ("containers.reason_unreadable", false),
    };
    Err(DetailsFailure { reason: i18n::text(key), gone })
}

fn action_failure(name: &str, privilege: Privilege, output: &CommandOutput) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let problem = (privilege == Privilege::Sudo).then(|| sudo_problem(&stderr)).flatten();
    let key = match problem {
        Some(SudoProblem::NeedsPassword) => "containers.needs_password",
        Some(SudoProblem::NotAllowed) => "containers.sudo_not_allowed",
        Some(SudoProblem::NotInstalled) => "containers.sudo_not_installed",
        None => {
            let reason = first_line(&output.stderr).unwrap_or_else(|| i18n::text("containers.reason_failed"));
            return i18n::text_with("containers.failed", &[("name", name), ("reason", &reason)]);
        }
    };
    i18n::text_with(key, &[("name", name)])
}

impl ServerTools {
    pub(super) fn start_containers(&mut self, context: &Context<'_>, session: SessionId) {
        if self.containers_run.has(session) {
            self.replay_containers_unavailable(context, session);
            return;
        }
        self.fetch_containers(context, session);
    }

    pub(super) fn refresh_containers(&mut self, context: &Context<'_>, session: SessionId) {
        if self.containers_run.has(session) {
            self.fetch_containers(context, session);
        }
    }

    pub(super) fn stop_containers(&mut self, session: SessionId) {
        self.containers_run.stop(session);
        self.details_waiting.remove(&session);
        self.stats_waiting.remove(&session);
        self.list_as(session, None);
        self.stop_docker(session);
    }

    /// What another feature may ask about: the containers of the list the desktop shows.
    fn list_as(&self, session: SessionId, listed: Option<(Vec<Container>, Privilege)>) {
        let mut listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        match listed {
            Some(listed) => listing.insert(session, listed),
            None => listing.remove(&session),
        };
    }

    pub(super) fn was_listed(&self, session: SessionId, wanted: &ContainerRef) -> bool {
        self.listed_containers.contains(&(session, wanted.clone()))
    }

    pub(super) fn forget_listed_containers(&mut self, session: SessionId) {
        self.listed_containers.retain(|(listed, _)| *listed != session);
        self.listed_projects.retain(|(listed, _)| *listed != session);
    }

    fn replay_containers_unavailable(&mut self, context: &Context<'_>, session: SessionId) -> bool {
        let unavailable = self.containers_run.slot(session).and_then(|slot| slot.unavailable.clone());
        let replayed = unavailable.is_some();
        if let Some(message) = unavailable {
            emit(context, Output::Containers { session, state: ContainersState::Unavailable(message) });
        }
        replayed
    }

    fn fetch_containers(&mut self, context: &Context<'_>, session: SessionId) {
        if !is_open(context, session) {
            return;
        }
        let runner = runner(context, session);
        if self.replay_containers_unavailable(context, session) {
            return;
        }
        let Some(runner) = runner else {
            let message = Message::new(i18n::text("containers.unavailable_no_runner"));
            emit(context, Output::Containers { session, state: ContainersState::Unavailable(message) });
            return;
        };
        let Some(generation) = self.containers_run.begin(session) else {
            return;
        };
        let outbox = context.outbox();
        context
            .tasks()
            .spawn("containers-fetch", Scope::Session(session), move |_| fetch(runner, session, generation, outbox));
    }

    pub(super) fn containers_update(
        &mut self, context: &Context<'_>, session: SessionId, generation: u64, update: ContainersUpdate,
    ) {
        let Some(slot) = self.containers_run.finish(session, generation) else {
            return;
        };
        let state = match update {
            ContainersUpdate::Snapshot(snapshot) => {
                self.listed_containers.extend(snapshot.containers.iter().map(|entry| (session, entry.id.clone())));
                slot.latest = Some((*snapshot).clone());
                ContainersState::Snapshot(snapshot)
            }
            ContainersUpdate::NotLinux(message) => {
                slot.latest = None;
                slot.unavailable = Some(message.clone());
                ContainersState::Unavailable(message)
            }
            ContainersUpdate::Blocked(message) => {
                slot.latest = None;
                ContainersState::Unavailable(message)
            }
            ContainersUpdate::Failed(reason) => {
                let message = Message::new(i18n::text_with("containers.failing", &[("reason", &reason)]));
                ContainersState::Failing(message)
            }
        };
        let listed = slot.latest.as_ref().map(|latest| (latest.containers.clone(), latest.privilege));
        self.list_as(session, listed);
        let refetch = self.containers_run.take_refetch(session) && !matches!(state, ContainersState::Unavailable(_));
        emit(context, Output::Containers { session, state });
        if refetch {
            self.fetch_containers(context, session);
        }
    }

    pub(super) fn containers_changed(&mut self, context: &Context<'_>, session: SessionId) {
        if self.containers_run.has(session) && !self.containers_run.queue_refetch(session) {
            self.fetch_containers(context, session);
        }
    }

    pub(super) fn find_container(&self, session: SessionId, wanted: &ContainerRef) -> Option<(Container, Privilege)> {
        let snapshot = self.containers_run.slot(session)?.latest.as_ref()?;
        let container = snapshot.containers.iter().find(|container| &container.id == wanted)?;
        Some((container.clone(), snapshot.privilege))
    }

    fn listed_container(
        &mut self, context: &Context<'_>, session: SessionId, wanted: &ContainerRef,
    ) -> Option<(Container, Privilege)> {
        let found = self.find_container(session, wanted);
        if found.is_none() {
            context.report(Severity::Warning, i18n::text("containers.unknown"));
        }
        found
    }

    fn container_runner(&mut self, context: &Context<'_>, session: SessionId) -> Option<Arc<dyn Exec>> {
        let runner = runner(context, session);
        if runner.is_none() {
            context.report(Severity::Warning, i18n::text("containers.unavailable_no_runner"));
        }
        runner
    }

    pub(super) fn container_action(
        &mut self, context: &Context<'_>, session: SessionId, wanted: &ContainerRef, verb: ContainerVerb,
    ) {
        let Some((container, privilege)) = self.listed_container(context, session, wanted) else {
            return;
        };
        let name = container.name;
        if !container_allows(container.state, verb) {
            context.report(Severity::Warning, i18n::text_with("containers.not_possible", &[("name", &name)]));
            return;
        }
        let Some(runner) = self.container_runner(context, session) else {
            return;
        };
        let command = container_command(verb, &container.id, privilege);
        let success_key = match verb {
            ContainerVerb::Start => "containers.started",
            ContainerVerb::Stop => "containers.stopped",
            ContainerVerb::Restart => "containers.restarted",
            ContainerVerb::Remove => "containers.removed",
        };
        let success = i18n::text_with(success_key, &[("name", &name)]);
        let outbox = context.outbox();
        let trail = context.trail(session);
        let summary = command.clone();
        context.tasks().spawn("container-action", Scope::Background, move |_| async move {
            let ran = run_change_within(runner, command, ACTION_TIMEOUT).await;
            trail("container", matches!(&ran, Ok(output) if output.status == Some(0)), &summary);
            let (severity, text) = match ran {
                Ok(output) if output.status == Some(0) => (Severity::Info, success),
                Ok(output) => (Severity::Error, action_failure(&name, privilege, &output)),
                Err(reason) => {
                    (Severity::Error, i18n::text_with("containers.failed", &[("name", &name), ("reason", &reason)]))
                }
            };
            send(&outbox, TaskEvent::ContainerActed { session, severity, message: Message::new(text) });
        });
    }

    pub(super) fn container_details(&mut self, context: &Context<'_>, session: SessionId, wanted: &ContainerRef) {
        let Some((container, privilege)) = self.listed_container(context, session, wanted) else {
            return;
        };
        if let Some(waiting) = self.details_waiting.get_mut(&session) {
            *waiting = Some(container.id);
            return;
        }
        let Some(runner) = self.container_runner(context, session) else {
            return;
        };
        self.details_waiting.insert(session, None);
        let outbox = context.outbox();
        context.tasks().spawn("container-details", Scope::Session(session), move |_| async move {
            let details = inspect(runner, &container.id, privilege).await.map(Box::new).map_err(|failure| {
                let args = [("name", container.name.as_str()), ("reason", failure.reason.as_str())];
                let message = Message::new(i18n::text_with("containers.details_failed", &args));
                if failure.gone {
                    let (severity, message) = (Severity::Warning, message.clone());
                    send(&outbox, TaskEvent::ContainerActed { session, severity, message });
                }
                message
            });
            send(&outbox, TaskEvent::ContainerDetails { session, container: container.id, details });
        });
    }

    pub(super) fn container_details_ready(
        &mut self, context: &Context<'_>, session: SessionId, container: ContainerRef,
        details: Result<Box<ContainerDetails>, Message>,
    ) {
        let next = self.details_waiting.remove(&session).flatten();
        if !self.containers_run.has(session) {
            return;
        }
        emit(context, Output::ContainerDetails { session, container, details });
        if let Some(next) = next
            && self.find_container(session, &next).is_some()
        {
            self.container_details(context, session, &next);
        }
    }
}

#[cfg(test)]
mod tests;
