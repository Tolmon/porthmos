//! The Node, engine half: ask the Porthmos Node of a server what it can do, and whether that server can run
//! virtual machines. It asks through `porthmos-node bridge` on the SSH connection that is already open, so no port is
//! opened; the one change it can make is silencing a check. Everything that comes back is untrusted.

mod apps;
mod changes;
mod checks;
mod feature;
mod health;
mod history;
mod probe;
mod services;
mod silence;

use porthmos_kernel::FeatureId;

pub use apps::{App, AppChange, AppEntry, AppPort, AppProject, AppSpec, Apps, apps};
pub use changes::{Announced, HeldRoute, Routes, events, routes};
pub use checks::{Checks, checks};
pub use feature::NodeFeature;
pub use health::health;
pub use history::{Figures, History, Point, Range, Usage, history};
pub use porthmos_api::Event;
pub use porthmos_api::checks::{Check, Report, State as CheckState};
pub use porthmos_api::discovery::Virtualization;
pub use probe::{Host, Node, Part, probe};
pub use services::services;
pub use silence::{Failure, Length, Silence, silence};

pub const ID: FeatureId = FeatureId("node");

/// What the desktop asks the engine half to do.
pub enum NodeCommand {
    /// Ask the Node of a connection. `run` names the request, so a late answer is told apart.
    Ask { run: u64, connection: String },
    /// The end of a question (sent by the feature to itself).
    Asked(Answered),
    /// Ask for the figures of a connection over `range`.
    History { run: u64, connection: String, range: Range },
    /// The end of that question (sent by the feature to itself).
    Recalled(Recalled),
    /// Ask for the apps the Node of a connection deploys.
    Apps { run: u64, connection: String },
    /// The end of that question (sent by the feature to itself).
    Listed(Listed),
    /// Ask how the checks of a connection stand.
    Checks { run: u64, connection: String },
    /// The end of that question (sent by the feature to itself).
    Checked(Checked),
    /// Silence the checks `names` of a connection, which are failing in `group`.
    Silence { run: u64, connection: String, group: String, names: Vec<String>, length: Length },
    /// The end of that (sent by the feature to itself).
    Hushed(Hushed),
}

/// The answer to [`NodeCommand::Ask`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    pub run: u64,
    /// `None` when the server is not connected.
    pub node: Option<Node>,
}

/// The answer to [`NodeCommand::History`].
#[derive(Debug, Clone, PartialEq)]
pub struct Recalled {
    pub run: u64,
    /// `None` when the server is not connected.
    pub history: Option<History>,
}

/// The answer to [`NodeCommand::Apps`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub run: u64,
    /// `None` when the server is not connected.
    pub apps: Option<Apps>,
}

/// The answer to [`NodeCommand::Checks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub run: u64,
    pub connection: String,
    /// `None` when the server is not connected.
    pub checks: Option<Checks>,
}

/// The answer to [`NodeCommand::Silence`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hushed {
    pub run: u64,
    pub connection: String,
    pub group: String,
    /// `None` when the server is not connected.
    pub silence: Option<Silence>,
}
