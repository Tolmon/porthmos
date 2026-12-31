//! Resources, engine half: list what is on a server and compare it with a manifest. Read only: the one command
//! this crate runs ([`list`]) asks Docker and changes nothing, and no command here takes a name from the server
//! or from the manifest.

mod drift;
mod feature;
mod list;

use porthmos_kernel::FeatureId;

pub use drift::{Difference, compare};
pub use feature::ResourcesFeature;
pub use list::{Container, MAX_CONTAINERS, Refusal};
pub use porthmos_manifest::{Manifest, ManifestId, Owner, load};

pub const ID: FeatureId = FeatureId("resources");

/// What the desktop asks the engine half to do.
pub enum ResourcesCommand {
    /// List the containers of a connection. `run` names the request, so a late answer is told apart.
    List { run: u64, connection: String },
    /// The end of a listing (sent by the feature to itself).
    Listed(Listing),
}

/// The answer to [`ResourcesCommand::List`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub run: u64,
    pub result: Result<Vec<Container>, Refusal>,
}
