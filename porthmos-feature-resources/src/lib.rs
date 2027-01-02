//! Resources, engine half: list what is on a server and compare it with a manifest. Read only: it asks Docker
//! ([`list`]), systemd ([`services`]) and the server's Porthmos Node for its apps, routes and what it announced, and
//! reads ports and certificates
//! the way the security score does. No command here takes a name from the manifest, and the only server names
//! passed on are unit files, which stay in the server's own shell.

mod drift;
mod feature;
mod list;
mod owner;
mod services;

use porthmos_kernel::FeatureId;

pub use drift::{Difference, compare, compare_certificates, compare_ports, compare_routes};
pub use feature::ResourcesFeature;
pub use list::{Container, MAX_CONTAINERS, Refusal};
pub use owner::{app_owner, certificate_owner};
pub use porthmos_feature_node::{Announced, App, AppEntry, Apps, Event, HeldRoute, Routes};
pub use porthmos_feature_score::{
    Certificate, Expiry, Inventory, Listener, Part, Reason, Refusal as InventoryRefusal, State,
};
pub use porthmos_manifest::{Manifest, ManifestId, Owner, load};
pub use services::{MAX_SERVICES, Service, ServiceRefusal};

pub const ID: FeatureId = FeatureId("resources");

/// What the desktop asks the engine half to do.
pub enum ResourcesCommand {
    /// List the containers of a connection. `run` names the request, so a late answer is told apart.
    List { run: u64, connection: String },
    /// The end of a listing (sent by the feature to itself).
    Listed(Listing),
    /// Read the listening ports and certificates of a connection; `run` as for `List`.
    Inspect { run: u64, connection: String },
    /// The end of that (sent by the feature to itself).
    Inspected(Box<Inspected>),
    /// Read the services and the Node's apps of a connection; `run` as for `List`.
    Workloads { run: u64, connection: String },
    /// The end of that (sent by the feature to itself).
    Worked(Box<Worked>),
    /// Read the routes a connection's Node holds and what it announced; `run` as for `List`. Each is answered alone.
    AskNode { run: u64, connection: String },
    /// The end of the routes (sent by the feature to itself).
    Routed(Box<Routed>),
    /// The end of the announcements (sent by the feature to itself).
    Told(Box<Told>),
}

/// The routes of [`ResourcesCommand::AskNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    pub run: u64,
    /// `None` when the server is not connected.
    pub found: Option<Result<Routes, Apps>>,
}

/// The announcements of [`ResourcesCommand::AskNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub run: u64,
    /// `None` when the server is not connected.
    pub found: Option<Result<Announced, Apps>>,
}

/// The answer to [`ResourcesCommand::Workloads`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worked {
    pub run: u64,
    /// `None` when the server is not connected.
    pub found: Option<Workloads>,
}

/// What runs on a server besides containers. The two are read apart, so one may fail alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workloads {
    pub services: Result<Vec<Service>, ServiceRefusal>,
    pub apps: Apps,
}

/// The answer to [`ResourcesCommand::Inspect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspected {
    pub run: u64,
    pub result: Result<Inventory, InventoryRefusal>,
}

/// The answer to [`ResourcesCommand::List`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub run: u64,
    pub result: Result<Vec<Container>, Refusal>,
}
