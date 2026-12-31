use porthmos_core::{Handover, Message, SessionId, ShellSize, ShellStream, TerminalId};
use porthmos_monitor::ContainerRef;

#[derive(Debug, Clone)]
pub enum TerminalCommand {
    Open { id: TerminalId, session: SessionId, size: ShellSize },
    OpenContainerShell { id: TerminalId, session: SessionId, container: ContainerRef, size: ShellSize },
    Finished(TerminalReply),
}

#[derive(Debug, Clone)]
pub enum TerminalReply {
    Opened { id: TerminalId, session: SessionId, stream: Handover<ShellStream> },
    OpenFailed { id: TerminalId, message: Message },
}
