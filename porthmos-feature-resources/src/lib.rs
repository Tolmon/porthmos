//! Resources, engine half: list what is on a server and compare it with a manifest. Read only: it asks Docker
//! ([`list`]) and reads ports and certificates the way the security score does, and no command here takes a name
//! from the server or from the manifest.

mod drift;
mod feature;
mod list;
mod owner;

use porthmos_kernel::FeatureId;

pub use drift::{Difference, compare};
pub use feature::ResourcesFeature;
pub use list::{Container, MAX_CONTAINERS, Refusal};
pub use owner::certificate_owner;
pub use porthmos_feature_score::{
    Certificate, Expiry, Inventory, Listener, Part, Reason, Refusal as InventoryRefusal, State,
};
pub use porthmos_manifest::{Manifest, ManifestId, Owner, load};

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
