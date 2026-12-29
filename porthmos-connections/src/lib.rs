//! Connections without a UI: saved profiles and their labels, the file they are kept in, when each was last used, the connections tree, and the secrets that go with them.
//!
//! `porthmos-core` re-exports all of this.

use porthmos_i18n as i18n;
use porthmos_storage::{paths::Paths, persist};

pub mod connections_tree;
pub mod last_used;
pub mod policy_name;
pub mod profiles;
pub mod secrets;

pub use policy_name::{MAX_POLICY_NAME_CHARS, policy_name};
