use std::{sync::Arc, time::Duration};

use porthmos_exec::{Command, Exec};
use porthmos_kernel::{Context, Message, SessionId, Severity, tasks::Scope};
use porthmos_monitor::{
    ContainerRef, ContainerStat, ContainerState, POLL_TIMEOUT, Privilege, parse_stats, stats_command,
};
use porthmos_vfs::FileSystem;
use tokio::time::timeout;

use super::super::{ContainerChildren, OpenedFiles, Output, ServerTools, TaskEvent, emit, is_open, runner, send};
use crate::{containerfs::ContainerFs, i18n};

const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

async fn stats(runner: Arc<dyn Exec>, privilege: Privilege) -> Vec<ContainerStat> {
    match timeout(POLL_TIMEOUT, runner.run(&Command::shell(stats_command(privilege)))).await {
        Ok(Ok(output)) if output.status == Some(0) => parse_stats(&output.stdout),
        _ => Vec::new(),
    }
}

impl ServerTools {
    pub(in crate::feature) fn container_stats(&mut self, context: &Context<'_>, session: SessionId) {
        let privilege = self.containers_run.slot(session).and_then(|slot| slot.latest.as_ref()).map(|at| at.privilege);
        let runner = runner(context, session);
        let (Some(privilege), Some(runner)) = (privilege, runner) else {
            return;
        };
        if !self.stats_waiting.insert(session) {
            return;
        }
        let outbox = context.outbox();
        context.tasks().spawn("container-stats", Scope::Session(session), move |_| async move {
            let stats = stats(runner, privilege).await;
            send(&outbox, TaskEvent::ContainerStats { session, stats });
        });
    }

    pub(in crate::feature) fn container_stats_ready(
        &mut self, context: &Context<'_>, session: SessionId, stats: Vec<ContainerStat>,
    ) {
        self.stats_waiting.remove(&session);
        if self.containers_run.has(session) {
            emit(context, Output::ContainerStats { session, stats });
        }
    }

    pub(in crate::feature) fn open_container_files(
        &mut self, context: &Context<'_>, session: SessionId, wanted: &ContainerRef,
    ) {
        let found = self.find_container(session, wanted);
        let parent = context.session(session).filter(|found| found.open.is_some());
        let runner = runner(context, session);
        let (Some((container, privilege)), Some(parent), Some(runner)) = (found, parent, runner) else {
            context.report(Severity::Warning, i18n::text("containers.unknown"));
            return;
        };
        if container.state != ContainerState::Running {
            let name = [("name", container.name.as_str())];
            context.report(Severity::Warning, i18n::text_with("containers.not_possible", &name));
            return;
        }
        let name = format!("{} @ {}", container.name, parent.connection);
        let children = context.capability::<ContainerChildren>(session).map(|children| children.0).unwrap_or_default();
        if let Some((_, child)) = children.into_iter().find(|(open, _)| *open == name) {
            emit(context, Output::ContainerFilesOpened { session: child, name });
            return;
        }
        let fs = ContainerFs::new(runner, container.id, privilege);
        let outbox = context.outbox();
        context.tasks().spawn("container-files", Scope::Session(session), move |_| async move {
            let opened = match timeout(PROBE_TIMEOUT, fs.probe()).await {
                Ok(Ok(())) => Ok(OpenedFiles(Arc::new(fs) as Arc<dyn FileSystem>)),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err(i18n::text("containers.reason_timeout")),
            };
            let opened = opened.map_err(|reason| {
                let args = [("name", container.name.as_str()), ("reason", reason.as_str())];
                Message::new(i18n::text_with("containers.files_failed", &args))
            });
            send(&outbox, TaskEvent::ContainerFiles { parent: session, name, opened });
        });
    }

    pub(in crate::feature) fn container_files_ready(
        &mut self, context: &Context<'_>, parent: SessionId, name: String, opened: Result<OpenedFiles, Message>,
    ) {
        if !is_open(context, parent) {
            return;
        }
        match opened {
            Ok(files) => emit(context, Output::ContainerFilesReady { parent, name, files }),
            Err(message) => context.report(Severity::Error, message),
        }
    }
}
