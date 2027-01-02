use std::net::IpAddr;

use async_trait::async_trait;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc,
};

use crate::{ErrorKind, ProtocolError};

/// A two-way byte stream; implemented for everything that reads and writes asynchronously.
pub trait AsyncDuplex: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> AsyncDuplex for T {}

/// A forwarded connection.
pub type ForwardStream = Box<dyn AsyncDuplex>;

/// A connection that arrived at a [`RemoteListener`].
pub struct IncomingConnection {
    /// The connection itself.
    pub stream: ForwardStream,
    /// Where it came from, for display.
    pub origin: String,
}

/// Stops the server side of a [`RemoteListener`].
#[async_trait]
pub trait ListenerCloser: Send + Sync {
    /// Stops listening.
    async fn close(&self);
}

/// A port the server listens on for us.
pub struct RemoteListener {
    /// The port actually listening, which the server picks when 0 was asked for.
    pub port: u16,
    /// The connections as they arrive.
    pub incoming: mpsc::Receiver<IncomingConnection>,
    closer: Box<dyn ListenerCloser>,
}

impl RemoteListener {
    /// A listener built by a backend.
    pub fn new(port: u16, incoming: mpsc::Receiver<IncomingConnection>, closer: Box<dyn ListenerCloser>) -> Self {
        Self { port, incoming, closer }
    }

    /// Stops listening.
    pub async fn close(self) {
        self.closer.close().await;
    }
}

/// Opens network connections through the server.
#[async_trait]
pub trait PortForwarder: Send + Sync {
    /// Connects from the server to `host:port`.
    async fn connect(&self, host: &str, port: u16) -> Result<ForwardStream, ProtocolError>;

    /// Asks the server to listen on `bind:port`. The default says it is unsupported.
    async fn listen(&self, _bind: IpAddr, _port: u16) -> Result<RemoteListener, ProtocolError> {
        Err(ProtocolError::new(ErrorKind::Unsupported, "this connection cannot listen for remote forwards"))
    }
}
