use std::{
    fmt,
    net::{IpAddr, SocketAddr},
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use porthmos_vfs::{ErrorKind, ForwardStream, PortForwarder, RemoteListener, async_trait};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::oneshot,
    task::{JoinHandle, JoinSet},
};

use crate::{
    copy::pipe,
    socks::{self, Reply, Request},
    spec::{Endpoint, Kind, SpecError, TunnelSpec},
    stats::{Stats, StatsSnapshot},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const ACCEPT_RETRY: Duration = Duration::from_millis(50);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Why a tunnel did not start.
#[derive(Debug)]
#[non_exhaustive]
pub enum StartError {
    /// The spec did not validate.
    Invalid(SpecError),
    /// The local listener could not be opened.
    Bind {
        /// The address asked for.
        address: String,
        /// The system's message.
        reason: String,
    },
    /// The far side would not listen.
    RemoteListen {
        /// The address asked for.
        address: String,
        /// The forwarder's message.
        reason: String,
    },
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Invalid(error) => error.fmt(formatter),
            StartError::Bind { address, reason } => write!(formatter, "could not listen on {address}: {reason}"),
            StartError::RemoteListen { address, reason } => {
                write!(formatter, "the far side could not listen on {address}: {reason}")
            }
        }
    }
}

impl std::error::Error for StartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StartError::Invalid(error) => Some(error),
            StartError::Bind { .. } | StartError::RemoteListen { .. } => None,
        }
    }
}

/// A started tunnel. Dropping it closes the listener and its connections; [`stop`](Self::stop) also waits for that.
pub struct RunningTunnel {
    local: SocketAddr,
    stats: Stats,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl RunningTunnel {
    /// Validates the spec, opens the listener and serves it on the current Tokio runtime.
    ///
    /// # Errors
    ///
    /// [`StartError`] when the spec is invalid or nothing can listen.
    pub async fn start(spec: &TunnelSpec, forwarder: Arc<dyn PortForwarder>) -> Result<Self, StartError> {
        spec.validate().map_err(StartError::Invalid)?;
        if let Kind::Remote { listen, target } = &spec.kind {
            let listener = forwarder
                .listen(listen.address, listen.port)
                .await
                .map_err(|err| StartError::RemoteListen { address: listen.to_string(), reason: err.to_string() })?;
            let (dialler, limit) = (Arc::new(TcpDialler), spec.max_connections);
            return Ok(serve_remote(listener, listen.address, target.clone(), dialler, limit));
        }
        let listen = spec.kind.listen();
        let listener = TcpListener::bind(SocketAddr::new(listen.address, listen.port))
            .await
            .map_err(|err| StartError::Bind { address: listen.to_string(), reason: err.to_string() })?;
        Ok(serve(listener, spec.kind.clone(), forwarder, spec.max_connections))
    }

    /// The listening address: the local one, or the bind address and granted port on the far side.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// The counters now.
    pub fn stats(&self) -> StatsSnapshot {
        self.stats.snapshot()
    }

    /// Stops listening, closes the connections and waits until that is done.
    pub async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = (&mut self.task).await;
    }
}

pub(crate) fn serve(
    listener: TcpListener, kind: Kind, forwarder: Arc<dyn PortForwarder>, limit: usize,
) -> RunningTunnel {
    let local = listener.local_addr().unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], 0)));
    let stats = Stats::default();
    let (stop, stopped) = oneshot::channel();
    let task = tokio::spawn(accept_loop(listener, kind, forwarder, limit, stats.clone(), stopped));
    RunningTunnel { local, stats, stop: Some(stop), task }
}

#[async_trait]
pub(crate) trait Dialler: Send + Sync {
    async fn dial(&self, host: &str, port: u16) -> std::io::Result<TcpStream>;
}

struct TcpDialler;

#[async_trait]
impl Dialler for TcpDialler {
    async fn dial(&self, host: &str, port: u16) -> std::io::Result<TcpStream> {
        TcpStream::connect((host, port)).await
    }
}

pub(crate) fn serve_remote(
    listener: RemoteListener, bind: IpAddr, target: Endpoint, dialler: Arc<dyn Dialler>, limit: usize,
) -> RunningTunnel {
    let local = SocketAddr::new(bind, listener.port);
    let stats = Stats::default();
    let (stop, stopped) = oneshot::channel();
    let task = tokio::spawn(remote_loop(listener, target, dialler, limit, stats.clone(), stopped));
    RunningTunnel { local, stats, stop: Some(stop), task }
}

async fn remote_loop(
    mut listener: RemoteListener, target: Endpoint, dialler: Arc<dyn Dialler>, limit: usize, stats: Stats,
    mut stopped: oneshot::Receiver<()>,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            incoming = listener.incoming.recv() => match incoming {
                Some(incoming) => {
                    if stats.active.load(Ordering::Relaxed) >= limit {
                        stats.refused.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let guard = stats.open();
                    let (target, dialler, stats) = (target.clone(), dialler.clone(), stats.clone());
                    connections.spawn(async move {
                        let _guard = guard;
                        carry(incoming.stream, &target, dialler.as_ref(), &stats).await;
                    });
                }
                None => break,
            },
        }
    }
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, listener.close()).await;
    connections.shutdown().await;
}

async fn carry(incoming: ForwardStream, target: &Endpoint, dialler: &dyn Dialler, stats: &Stats) {
    match tokio::time::timeout(CONNECT_TIMEOUT, dialler.dial(&target.host, target.port)).await {
        Ok(Ok(local)) => {
            let _ = pipe(local, incoming, stats).await;
        }
        _ => {
            stats.errors.fetch_add(1, Ordering::Relaxed);
        }
    }
}

async fn accept_loop(
    listener: TcpListener, kind: Kind, forwarder: Arc<dyn PortForwarder>, limit: usize, stats: Stats,
    mut stopped: oneshot::Receiver<()>,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => match accepted {
                Ok((client, _)) => {
                    if stats.active.load(Ordering::Relaxed) >= limit {
                        stats.refused.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let guard = stats.open();
                    let (kind, forwarder, stats) = (kind.clone(), forwarder.clone(), stats.clone());
                    connections.spawn(async move {
                        let _guard = guard;
                        handle(client, &kind, forwarder, &stats).await;
                    });
                }
                Err(_) => tokio::time::sleep(ACCEPT_RETRY).await,
            },
        }
    }
    connections.shutdown().await;
}

async fn open(forwarder: &dyn PortForwarder, host: &str, port: u16) -> Result<ForwardStream, Reply> {
    match tokio::time::timeout(CONNECT_TIMEOUT, forwarder.connect(host, port)).await {
        Ok(Ok(remote)) => Ok(remote),
        Ok(Err(err)) => Err(match err.kind() {
            ErrorKind::Connect => Reply::ConnectionRefused,
            ErrorKind::Unsupported => Reply::ConnectionNotAllowed,
            _ => Reply::GeneralFailure,
        }),
        Err(_) => Err(Reply::GeneralFailure),
    }
}

async fn handle(mut client: TcpStream, kind: &Kind, forwarder: Arc<dyn PortForwarder>, stats: &Stats) {
    let opened = match kind {
        Kind::Local { target, .. } => open(forwarder.as_ref(), &target.host, target.port).await,
        Kind::Remote { .. } => Err(Reply::GeneralFailure),
        Kind::Dynamic { .. } => {
            let Ok(Request::Connect(endpoint)) = socks::handshake(&mut client).await else {
                stats.errors.fetch_add(1, Ordering::Relaxed);
                return;
            };
            let opened = open(forwarder.as_ref(), &endpoint.host, endpoint.port).await;
            socks::reply(&mut client, opened.as_ref().err().copied().unwrap_or(Reply::Succeeded)).await;
            opened
        }
    };
    match opened {
        Ok(remote) => {
            let _ = pipe(client, remote, stats).await;
        }
        Err(_) => {
            stats.errors.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests;
