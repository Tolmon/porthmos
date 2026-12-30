#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

mod copy;
mod runtime;
mod socks;
mod spec;
mod stats;

/// What a forwarder implements, from `porthmos-vfs`, so that implementing one needs no other import.
pub use porthmos_vfs::{
    ErrorKind, ForwardStream, IncomingConnection, ListenerCloser, PortForwarder, ProtocolError, RemoteListener,
    async_trait,
};
pub use runtime::{RunningTunnel, StartError};
pub use spec::{DEFAULT_MAX_CONNECTIONS, Endpoint, Kind, Listen, SpecError, TunnelSpec};
pub use stats::StatsSnapshot;
