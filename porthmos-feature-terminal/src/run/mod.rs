use std::sync::Arc;

use porthmos_core::{Handover, ListedContainers, SessionId, ShellSize, TerminalId, failure_report, i18n};
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Message, tasks::Scope};
use porthmos_monitor::{ContainerRef, ContainerState, shell_command};
use porthmos_vfs::FileSystem;

use crate::{ID, TerminalCommand, TerminalReply};

const TERMINAL_TYPE: &str = "xterm-256color";

pub struct TerminalFeature;

fn refuse(context: &Context<'_>, id: TerminalId, text: String) {
    context.emit(ID, TerminalReply::OpenFailed { id, message: Message::from(text) });
}

fn filesystem(context: &Context<'_>, id: TerminalId, session: SessionId) -> Option<Arc<dyn FileSystem>> {
    let found = context.capability::<Arc<dyn FileSystem>>(session);
    if found.is_none() {
        refuse(context, id, i18n::text("common.session_disconnected"));
    }
    found
}

fn start(
    context: &Context<'_>, fs: Arc<dyn FileSystem>, id: TerminalId, session: SessionId, size: ShellSize,
    command: Option<String>,
) {
    let outbox = context.outbox();
    context.tasks().spawn("terminal", Scope::Background, move |_| async move {
        let opened = match (fs.shell(), &command) {
            (Some(shell), Some(command)) => shell.open_command(command, TERMINAL_TYPE, size).await,
            (Some(shell), None) => shell.open_shell(TERMINAL_TYPE, size, &[]).await,
            (None, _) => Err(porthmos_vfs::ProtocolError::new(
                porthmos_vfs::ErrorKind::Unsupported,
                "this connection can't open a terminal",
            )),
        };
        let reply = match opened {
            Ok(stream) => TerminalReply::Opened { id, session, stream: Handover::new(stream) },
            Err(err) => TerminalReply::OpenFailed {
                id,
                message: failure_report(i18n::text("connection.terminal_failed"), &err),
            },
        };
        outbox(Envelope::new(ID, TerminalCommand::Finished(reply)));
    });
}

fn open_container_shell(
    context: &Context<'_>, id: TerminalId, session: SessionId, wanted: &ContainerRef, size: ShellSize,
) {
    let Some(fs) = filesystem(context, id, session) else {
        return;
    };
    let found = context.capability::<ListedContainers>(session).and_then(|(containers, privilege)| {
        containers.into_iter().find(|container| &container.id == wanted).map(|container| (container, privilege))
    });
    let Some((container, privilege)) = found else {
        return refuse(context, id, i18n::text("containers.unknown"));
    };
    if container.state != ContainerState::Running {
        return refuse(context, id, i18n::text_with("containers.not_running", &[("name", &container.name)]));
    }
    start(context, fs, id, session, size, Some(shell_command(&container.id, privilege)));
}

impl Feature for TerminalFeature {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        match command.take::<TerminalCommand>() {
            Ok(TerminalCommand::Open { id, session, size }) => {
                if let Some(fs) = filesystem(context, id, session) {
                    start(context, fs, id, session, size, None);
                }
            }
            Ok(TerminalCommand::OpenContainerShell { id, session, container, size }) => {
                open_container_shell(context, id, session, &container, size)
            }
            Ok(TerminalCommand::Finished(reply)) => context.emit(ID, reply),
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests;
