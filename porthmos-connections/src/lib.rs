//! Connections without a UI: saved profiles and their labels, the file they are kept in, when each was last used, the connections tree, the secrets that go with them, and importing
//! connections from other programs; and what
//! connecting, testing, watching and retrying a connection need that does not involve the engine.
//!
//! `porthmos-core` re-exports all of this.

use porthmos_i18n as i18n;
use porthmos_storage::{paths::Paths, persist};

pub mod connections_tree;
pub mod health;
pub mod import;
pub mod last_used;
pub mod policy_name;
pub mod profiles;
pub mod reconnect;
pub mod secrets;
pub mod target;
pub mod test_connection;

pub use policy_name::{MAX_POLICY_NAME_CHARS, policy_name};
