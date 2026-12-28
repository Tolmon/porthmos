use porthmos_core::{Command, ContainerRef, Envelope, SessionId, ShellSize, TerminalId};
use porthmos_feature_terminal::ID;

pub use porthmos_feature_terminal::TerminalCommand;

pub use porthmos_feature_terminal::{TerminalReply, launch};

pub fn open(id: TerminalId, session: SessionId, size: ShellSize) -> Command {
    Command::Feature(Envelope::new(ID, TerminalCommand::Open { id, session, size }))
}

pub fn open_container_shell(id: TerminalId, session: SessionId, container: ContainerRef, size: ShellSize) -> Command {
    Command::Feature(Envelope::new(ID, TerminalCommand::OpenContainerShell { id, session, container, size }))
}

pub fn reply(event: &Envelope) -> Option<&TerminalReply> {
    if event.to() == ID { event.payload() } else { None }
}

#[cfg(test)]
pub fn requested(command: &Command) -> Option<TerminalCommand> {
    match command {
        Command::Feature(envelope) => envelope.payload().cloned(),
        _ => None,
    }
}

#[cfg(test)]
pub fn replied(reply: TerminalReply) -> porthmos_core::Event {
    porthmos_core::Event::Feature(Envelope::new(ID, reply))
}
