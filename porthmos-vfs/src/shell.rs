use async_trait::async_trait;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::oneshot,
};

use crate::{ErrorKind, ProtocolError};

/// The size of a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellSize {
    /// Width in character cells.
    pub columns: u16,
    /// Height in character cells.
    pub rows: u16,
}

/// An open terminal session.
pub struct ShellStream {
    /// What the terminal prints.
    pub reader: Box<dyn AsyncRead + Send + Unpin>,
    /// What is typed into it.
    pub writer: Box<dyn AsyncWrite + Send + Unpin>,
    /// Tells the other side the new size.
    pub resize: Box<dyn Fn(ShellSize) + Send + Sync>,
    /// Gives the exit status once, `None` if there was none.
    pub exit: oneshot::Receiver<Option<u32>>,
}

/// Terminals on the machine a [`FileSystem`](crate::FileSystem) reads, returned by its `shell` method.
#[async_trait]
pub trait Shell: Send + Sync {
    /// Opens the login shell in a terminal of type `term`, with `env` added to its environment.
    async fn open_shell(&self, term: &str, size: ShellSize, env: &[(&str, &str)])
    -> Result<ShellStream, ProtocolError>;

    /// Runs `command` in a terminal. The default says it is unsupported.
    async fn open_command(&self, _command: &str, _term: &str, _size: ShellSize) -> Result<ShellStream, ProtocolError> {
        Err(ProtocolError::new(ErrorKind::Unsupported, "this connection can't run a command in a terminal"))
    }
}
