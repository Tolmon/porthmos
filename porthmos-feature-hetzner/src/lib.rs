//! Hetzner Cloud, engine half: the API token kept sealed on this computer, what the project can order and has, one
//! create request for exactly the order its owner was shown, and one delete request for exactly the server whose name
//! they typed. Neither is ever sent twice.
//!
//! Every name, description and message from the API is untrusted text.

mod api;
mod feature;
mod keys;
mod store;

use std::path::PathBuf;

use porthmos_kernel::FeatureId;
use zeroize::Zeroizing;

pub use feature::HetznerFeature;
pub use keys::PublicKey;

pub const ID: FeatureId = FeatureId("hetzner");

const MAX_TOKEN_BYTES: usize = 256;

/// The API token of one project: a credential. It has no `Debug` that shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(Zeroizing<String>);

impl Token {
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        let fits = !text.is_empty() && text.len() <= MAX_TOKEN_BYTES && text.bytes().all(|b| b.is_ascii_graphic());
        fits.then(|| Self(Zeroizing::new(text.to_string())))
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Token(..)")
    }
}

/// A server name Hetzner takes and a connection can carry: one host name label.
pub fn valid_name(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// What the desktop asks the engine half to do. `run` names a request, so a late answer is told apart.
pub enum HetznerCommand {
    /// The kept token, the public keys and what can be ordered.
    Open {
        run: u64,
    },
    /// Keep this token, once the API accepted it.
    SetToken {
        run: u64,
        token: Token,
    },
    ForgetToken {
        run: u64,
    },
    /// Price an order. Nothing is created.
    Quote {
        run: u64,
        order: Order,
    },
    /// Create what the quote of this run showed. Each quote can be used once.
    Create {
        run: u64,
        quote: u64,
    },
    /// Stop remembering a create whose reply was lost.
    Dismiss {
        run: u64,
    },
    /// Ask whether a create whose reply was lost made a server.
    Check {
        run: u64,
        pending: Pending,
    },
    /// Read what deleting this server would destroy and keep. Nothing is deleted.
    PlanDelete {
        run: u64,
        id: u64,
    },
    /// Delete the server the plan of run `plan` showed. Each plan can be used once.
    Delete {
        run: u64,
        plan: u64,
        /// The server name as the user typed it.
        typed: String,
    },
    /// Ask whether a delete whose reply was lost removed the server.
    CheckDelete {
        run: u64,
    },
    /// Stop remembering a delete whose reply was lost.
    DismissDelete {
        run: u64,
    },
    /// The end of a step (sent by the feature to itself).
    Done(Answer),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub name: String,
    pub server_type: String,
    pub location: String,
    pub image: String,
    pub key: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub run: u64,
    pub reply: Reply,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Setup(Setup),
    Quoted(Result<Quote, Refusal>),
    Created(Result<Server, Failure>),
    /// The new server reported it is running, or why that is not known.
    Booted(Result<Server, Refusal>),
    Planned(Result<Deletion, Refusal>),
    /// The name of the server that is gone, or why that is not so.
    Deleted(Result<PendingDelete, DeleteFailure>),
}

/// Exactly what a confirmation deletes, as the API described it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    pub run: u64,
    pub id: u64,
    pub name: String,
    pub ipv4: Option<Address>,
    pub ipv6: Option<Address>,
    /// Automatic backups are on.
    pub backups_on: bool,
    /// Backup images bound to the server; Hetzner deletes them with it.
    pub backups: usize,
    /// Attached volumes; Hetzner only detaches them.
    pub volumes: usize,
    /// Assigned Floating IPs; Hetzner only detaches them.
    pub floating_ips: usize,
}

/// A Primary IP of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub ip: String,
    /// Its `auto_delete` is off, so it stays in the project.
    pub kept: bool,
}

/// A delete that may or may not have happened.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingDelete {
    pub id: u64,
    pub name: String,
    /// The token changed since: a missing server may only mean another project.
    pub token_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteFailure {
    /// The server was not deleted.
    Refused(Refusal),
    /// The reply was lost. The delete is not sent again.
    Unknown(PendingDelete),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    /// `None` when no token is kept; otherwise whether it is on disk.
    pub token: Option<bool>,
    pub keys: Vec<PublicKey>,
    /// `None` without a token.
    pub catalog: Option<Result<Catalog, Refusal>>,
    /// The servers the project has now; `None` without a token.
    pub servers: Option<Result<ServerList, Refusal>>,
    /// A create from earlier whose outcome is still unknown.
    pub pending: Option<Pending>,
    /// A delete from earlier whose outcome is still unknown.
    pub pending_delete: Option<PendingDelete>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerList {
    pub servers: Vec<Server>,
    /// The project has more than are listed.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    pub locations: Vec<Location>,
    pub server_types: Vec<ServerType>,
    pub images: Vec<Image>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub name: String,
    pub city: String,
    pub country: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerType {
    pub name: String,
    pub cores: u32,
    pub memory_gb: String,
    pub disk_gb: u32,
    pub architecture: String,
    /// The locations that take an order for it now.
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub name: String,
    pub description: String,
    pub architecture: String,
}

/// An amount with VAT, as the API writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Price {
    pub hourly: String,
    pub monthly: String,
}

/// Exactly what a confirmation creates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    pub run: u64,
    pub order: Order,
    pub currency: String,
    pub server: Price,
    /// The public IPv4 address is billed on its own.
    pub ipv4: Price,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub id: u64,
    pub name: String,
    pub status: String,
    pub ipv4: String,
    pub server_type: String,
    pub location: String,
    /// The private key beside the public key that was put on it, when there is one.
    pub identity: Option<PathBuf>,
}

/// A create that may or may not have happened.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    pub name: String,
    /// The label the request put on the server, so it is told apart from any other of that name.
    pub marker: String,
    pub identity: Option<PathBuf>,
    /// What the audit log says about the order.
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing was created.
    Refused(Refusal),
    /// The reply was lost. The server may exist, and the create is not sent again.
    Unknown(Pending),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The API did not accept the token.
    BadToken,
    /// The kept token can't be opened or written.
    Locked,
    /// The create could not be noted on this computer, so it was not sent.
    Unsaved,
    /// The public key file can't be read or is not a public key.
    BadKey,
    /// The order names something that can no longer be ordered.
    Unavailable,
    /// The quote was used or replaced.
    StaleQuote,
    /// Hetzner's delete protection is on.
    Protected,
    /// The server is no longer what the delete dialog showed.
    Changed,
    /// An earlier delete still has no answer.
    Unsettled,
    /// Nothing answered.
    Unreachable,
    /// The API's own message.
    Api(String),
    Unreadable,
}
