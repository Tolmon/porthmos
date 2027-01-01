//! The certificate authority feature, engine half: the owner's CA key, the certificate this desktop logs in with
//! and the setup of servers that trust the CA.
//!
//! The CA key is unlocked for one operation at a time: nothing keeps it in memory.

mod run;
pub mod store;
pub mod trust;

use std::time::SystemTime;

use porthmos_core::Passphrase;
use porthmos_kernel::FeatureId;

pub use run::CaFeature;

pub const ID: FeatureId = FeatureId("ca");

/// What the desktop asks the engine half to do; also its own task results.
pub enum CaCommand {
    Create {
        passphrase: Passphrase,
    },
    Issue {
        passphrase: Passphrase,
        holder: store::Holder,
        roles: Vec<String>,
        hours: u64,
    },
    Trust(Box<TrustRequest>),
    /// Stop issuing to a user, or one of their devices, and send their serials to the trusted servers. Sent again,
    /// it reaches the servers that were not reached before.
    Revoke {
        passphrase: Passphrase,
        user: String,
        device: Option<String>,
    },
    /// A task finished (sent by the feature to itself): the notice to show, or why it failed.
    Finished(Result<Done, String>),
}

/// What a task that succeeded brings back.
pub struct Done {
    pub notice: String,
    pub handed: Option<HandedCertificate>,
    pub revocation: Option<Revocation>,
}

/// Where one revocation arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revocation {
    /// The revoked user, or `user/device`.
    pub who: String,
    pub servers: Vec<ServerResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerResult {
    pub server: String,
    /// Why it was not reached; `None` when the server now refuses the certificates.
    pub problem: Option<String>,
    /// What else was done there, and what was deliberately left.
    pub done: Vec<String>,
    /// Why ending sessions and removing access failed on a server that was reached.
    pub unfinished: Option<String>,
}

/// A certificate for someone else's key, to give back to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandedCertificate {
    pub user: String,
    pub certificate: String,
}

/// Make one account of the server behind a connection accept these users' certificates.
pub struct TrustRequest {
    pub connection: String,
    pub account: String,
    /// Everyone who may log in to the account: the whole list, not an addition.
    pub users: Vec<String>,
    /// The public half of the offline recovery key, already in root's `authorized_keys` on the server.
    pub recovery_key: String,
    pub passphrase: Passphrase,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedCertificate {
    pub serial: u64,
    pub roles: Vec<String>,
    pub expires: SystemTime,
}

/// What the engine half tells the desktop.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaState {
    /// The CA's public key line; `None` until the CA is created.
    pub public_key: Option<String>,
    /// The certificate in [`CaState::certificate_file`].
    pub certificate: Option<IssuedCertificate>,
    /// What a connection's "Identity file" and "Certificate file" are set to, to log in with the certificate.
    pub identity_file: String,
    pub certificate_file: String,
    /// The last certificate issued for someone else's key.
    pub handed: Option<HandedCertificate>,
    pub busy: bool,
    /// The revoked users (`anna`) and devices (`bob/laptop`).
    pub revoked: Vec<String>,
    /// The servers a revocation is sent to, as `connection (host)`.
    pub servers: Vec<String>,
    pub revocation: Option<Revocation>,
    /// Why the last operation failed. It may quote the server's output, so it is shown and never logged.
    pub problem: Option<String>,
}
