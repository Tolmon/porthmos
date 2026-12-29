use std::{sync::Arc, time::Duration};

use porthmos_exec::{Command, CommandOutput, Exec};
use porthmos_kernel::{Context, Message, SessionId, Severity, tasks::Scope};
use porthmos_monitor::{
    ContainerRef, DockerProblem, DockerTask, POLL_TIMEOUT, Privilege, Resource, ResourceDetails, ResourceKind,
    ResourceList, ResourceRef, ResourceVerb, SHELL_COMMAND, SudoProblem, Token, docker_task_command,
    parse_resource_inspect, parse_resources, resource_allows, resource_command, resource_inspect_command,
    resources_command, sudo_problem,
};
use porthmos_protocol::exec_failure;
use tokio::time::timeout;

use super::{Output, ServerTools, TaskEvent, containers::listing_problem, emit, is_open, runner, send};
use crate::{
    fetch::{first_line, run_change_within},
    i18n,
};

pub(super) const RESOURCE_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const SLOW_TIMEOUT: Duration = Duration::from_secs(20 * 60);

async fn list(runner: Arc<dyn Exec>, kind: ResourceKind) -> Result<Box<ResourceList>, Message> {
    let token = Token::new();
    let script = resources_command(&token, kind);
    let failed = |reason: String| Message::new(i18n::text_with("containers.resources_failing", &[("reason", &reason)]));
    let output = timeout(POLL_TIMEOUT, runner.run_with_input(&Command::shell(SHELL_COMMAND), script.as_bytes()))
        .await
        .map_err(|_| failed(i18n::text("containers.reason_timeout")))?
        .map_err(|error| failed(exec_failure(error).to_string()))?;
    if output.status.is_some_and(|status| status > 1) {
        return Err(failed(first_line(&output.stderr).unwrap_or_else(|| i18n::text("containers.reason_failed"))));
    }
    parse_resources(&output.stdout, &token, kind).map_err(|problem| listing_problem(problem, failed))
}

async fn inspect(runner: Arc<dyn Exec>, script: String, token: Token) -> Result<ResourceDetails, String> {
    let output = timeout(POLL_TIMEOUT, runner.run_with_input(&Command::shell(SHELL_COMMAND), script.as_bytes()))
        .await
        .map_err(|_| i18n::text("containers.reason_timeout"))?
        .map_err(|error| exec_failure(error).to_string())?;
    parse_resource_inspect(&output.stdout, &token).map_err(|problem| {
        i18n::text(match problem {
            Some(DockerProblem::NoSuchContainer) => "containers.reason_gone",
            Some(DockerProblem::NoDocker) => "containers.reason_no_docker",
            Some(DockerProblem::NotRunning) => "containers.reason_not_running",
            Some(DockerProblem::NoAccess) => "containers.reason_no_access",
            None => "containers.reason_unreadable",
        })
    })
}

fn said(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines = || text.lines().filter(|line| !line.trim().is_empty());
    let line = lines().find(|line| line.contains("Error") || line.contains("error")).or_else(|| lines().next_back());
    line.and_then(|line| first_line(line.as_bytes())).unwrap_or_else(|| i18n::text("containers.reason_failed"))
}

fn reclaimed(stdout: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stdout);
    let line = text.lines().find(|line| line.starts_with("Total reclaimed space:"))?;
    first_line(line.as_bytes())
}

fn action_failure(name: &str, privilege: Privilege, output: &CommandOutput) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let key = match (privilege == Privilege::Sudo).then(|| sudo_problem(&stderr)).flatten() {
        Some(SudoProblem::NeedsPassword) => "containers.needs_password",
        Some(SudoProblem::NotAllowed) => "containers.sudo_not_allowed",
        Some(SudoProblem::NotInstalled) => "containers.sudo_not_installed",
        None => {
            return i18n::text_with("containers.failed", &[("name", name), ("reason", &said(&output.stderr))]);
        }
    };
    i18n::text_with(key, &[("name", name)])
}

impl ServerTools {
    pub(super) fn list_docker(&mut self, context: &Context<'_>, session: SessionId, kind: ResourceKind) {
        if !is_open(context, session) {
            return;
        }
        let Some(runner) = runner(context, session) else {
            let message = Message::new(i18n::text("containers.unavailable_no_runner"));
            emit(context, Output::Docker { session, kind, list: Err(message) });
            return;
        };
        self.docker_run.stop(session);
        let Some(generation) = self.docker_run.begin(session) else {
            return;
        };
        self.docker_kind.insert(session, kind);
        let outbox = context.outbox();
        context.tasks().spawn("docker-list", Scope::Session(session), move |_| async move {
            let list = list(runner, kind).await;
            send(&outbox, TaskEvent::Docker { session, generation, kind, list });
        });
    }

    pub(super) fn docker_listed(
        &mut self, context: &Context<'_>, session: SessionId, generation: u64, kind: ResourceKind,
        list: Result<Box<ResourceList>, Message>,
    ) {
        let Some(slot) = self.docker_run.finish(session, generation) else {
            return;
        };
        slot.latest = list.as_ref().ok().map(|list| (**list).clone());
        if kind == ResourceKind::Projects
            && let Ok(list) = &list
        {
            let names = list.rows.iter().filter_map(|row| ContainerRef::new(row.reference.as_str()));
            self.listed_projects.extend(names.map(|name| (session, name)));
        }
        emit(context, Output::Docker { session, kind, list });
    }

    pub(super) fn stop_docker(&mut self, session: SessionId) {
        self.docker_run.stop(session);
        self.docker_kind.remove(&session);
    }

    pub(super) fn docker_changed(&mut self, context: &Context<'_>, session: SessionId, kind: ResourceKind) {
        if self.docker_kind.get(&session) == Some(&kind) {
            self.list_docker(context, session, kind);
        }
    }

    pub(super) fn project_was_listed(&self, session: SessionId, project: &ContainerRef) -> bool {
        self.listed_projects.contains(&(session, project.clone()))
    }

    fn listed_resource(
        &mut self, context: &Context<'_>, session: SessionId, kind: ResourceKind, reference: &ResourceRef,
    ) -> Option<(Resource, Privilege, Arc<dyn Exec>)> {
        let found = self
            .docker_run
            .slot(session)
            .and_then(|slot| slot.latest.as_ref())
            .filter(|list| list.kind == kind)
            .and_then(|list| {
                let row = list.rows.iter().find(|row| &row.reference == reference)?;
                Some((row.clone(), list.privilege))
            });
        let runner = runner(context, session);
        match (found, runner) {
            (Some((row, privilege)), Some(runner)) => Some((row, privilege, runner)),
            _ => {
                context.report(Severity::Warning, i18n::text("containers.unknown_resource"));
                None
            }
        }
    }

    pub(super) fn docker_action(
        &mut self, context: &Context<'_>, session: SessionId, kind: ResourceKind, reference: &ResourceRef,
        verb: ResourceVerb,
    ) {
        let Some((row, privilege, runner)) = self.listed_resource(context, session, kind, reference) else {
            return;
        };
        let name = row.name.clone();
        let command =
            resource_command(kind, &row.reference, verb, privilege).filter(|_| resource_allows(kind, &row, verb));
        let Some(command) = command else {
            context.report(Severity::Warning, i18n::text_with("containers.not_possible", &[("name", &name)]));
            return;
        };
        let key = match verb {
            ResourceVerb::Remove => "containers.removed",
            ResourceVerb::Start => "containers.started",
            ResourceVerb::Stop => "containers.stopped",
            ResourceVerb::Restart => "containers.restarted",
            ResourceVerb::Down => "containers.taken_down",
            ResourceVerb::Up => "containers.brought_up",
            ResourceVerb::Pull => "containers.pulled",
        };
        let slow = matches!(verb, ResourceVerb::Up | ResourceVerb::Pull);
        self.run_docker_change(context, session, kind, name, command, privilege, key, runner, slow);
    }

    pub(super) fn docker_task(&mut self, context: &Context<'_>, session: SessionId, task: DockerTask) {
        let (kind, name, key) = match &task {
            DockerTask::Prune(kind) => {
                let noun = match kind {
                    ResourceKind::Images => "containers.unused_images",
                    ResourceKind::Volumes => "containers.unused_volumes",
                    ResourceKind::Networks => "containers.unused_networks",
                    ResourceKind::Projects => return,
                };
                (*kind, i18n::text(noun), "containers.removed")
            }
            DockerTask::Pull(image) => (ResourceKind::Images, image.as_str().to_string(), "containers.pulled"),
            DockerTask::UpFile(path) => (ResourceKind::Projects, path.clone(), "containers.brought_up"),
        };
        let privilege = self
            .docker_run
            .slot(session)
            .and_then(|slot| slot.latest.as_ref())
            .filter(|list| list.kind == kind)
            .map(|list| list.privilege);
        let runner = runner(context, session);
        let command = privilege.and_then(|privilege| Some((privilege, docker_task_command(&task, privilege)?)));
        let (Some((privilege, command)), Some(runner)) = (command, runner) else {
            context.report(Severity::Warning, i18n::text("containers.unknown_resource"));
            return;
        };
        let slow = !matches!(task, DockerTask::Prune(_));
        self.run_docker_change(context, session, kind, name, command, privilege, key, runner, slow);
    }

    #[allow(clippy::too_many_arguments)]
    fn run_docker_change(
        &mut self, context: &Context<'_>, session: SessionId, kind: ResourceKind, name: String, command: String,
        privilege: Privilege, key: &'static str, runner: Arc<dyn Exec>, slow: bool,
    ) {
        if slow {
            context.report(Severity::Info, i18n::text_with("containers.working", &[("name", &name)]));
        }
        let limit = if slow { SLOW_TIMEOUT } else { RESOURCE_TIMEOUT };
        let success = i18n::text_with(key, &[("name", &name)]);
        let outbox = context.outbox();
        let trail = context.trail(session);
        let summary = command.clone();
        context.tasks().spawn("docker-action", Scope::Background, move |_| async move {
            let ran = run_change_within(runner, command, limit).await;
            trail("docker", matches!(&ran, Ok(output) if output.status == Some(0)), &summary);
            let (severity, text) = match ran {
                Ok(output) if output.status == Some(0) => match reclaimed(&output.stdout) {
                    Some(space) => (Severity::Info, format!("{success}. {space}")),
                    None => (Severity::Info, success),
                },
                Ok(output) => (Severity::Error, action_failure(&name, privilege, &output)),
                Err(reason) => {
                    (Severity::Error, i18n::text_with("containers.failed", &[("name", &name), ("reason", &reason)]))
                }
            };
            send(&outbox, TaskEvent::DockerChanged { session, kind, severity, message: Message::new(text) });
        });
    }

    pub(super) fn docker_details(
        &mut self, context: &Context<'_>, session: SessionId, kind: ResourceKind, reference: &ResourceRef,
    ) {
        let Some((row, privilege, runner)) = self.listed_resource(context, session, kind, reference) else {
            return;
        };
        let token = Token::new();
        let Some(script) = resource_inspect_command(&token, kind, &row.reference, privilege) else {
            return;
        };
        let outbox = context.outbox();
        context.tasks().spawn("docker-details", Scope::Session(session), move |_| async move {
            let details = inspect(runner, script, token).await.map_err(|reason| {
                let args = [("name", row.name.as_str()), ("reason", reason.as_str())];
                Message::new(i18n::text_with("containers.details_failed", &args))
            });
            send(&outbox, TaskEvent::DockerDetails { session, kind, reference: row.reference, details });
        });
    }

    pub(super) fn docker_details_ready(
        &mut self, context: &Context<'_>, session: SessionId, kind: ResourceKind, reference: ResourceRef,
        details: Result<ResourceDetails, Message>,
    ) {
        if self.docker_run.has(session) {
            emit(context, Output::DockerDetails { session, kind, reference, details });
        }
    }
}

#[cfg(test)]
mod tests;
