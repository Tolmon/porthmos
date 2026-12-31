//! The Node, engine half: ask the Porthmos Node of a server what it can do, and whether that server can run
//! virtual machines. It asks through `porthmos-node bridge` on the SSH connection that is already open, so no port is
//! opened and nothing is changed. Everything that comes back is untrusted.

mod feature;
mod probe;

use porthmos_kernel::FeatureId;

pub use feature::NodeFeature;
pub use porthmos_api::discovery::Virtualization;
pub use probe::{Host, Node, Part, probe};

pub const ID: FeatureId = FeatureId("node");

/// What the desktop asks the engine half to do.
pub enum NodeCommand {
    /// Ask the Node of a connection. `run` names the request, so a late answer is told apart.
    Ask { run: u64, connection: String },
    /// The end of a question (sent by the feature to itself).
    Asked(Answered),
}

/// The answer to [`NodeCommand::Ask`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    pub run: u64,
    /// `None` when the server is not connected.
    pub node: Option<Node>,
}
