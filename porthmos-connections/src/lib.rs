//! Connections without a UI: saved profiles and their labels, the connections tree, and the secrets that go with them.
//!
//! Reading and writing `connections.toml` stays in `porthmos-core`, which re-exports all of this.

use porthmos_i18n as i18n;

pub mod connections_tree;
pub mod policy_name;
pub mod profiles;
pub mod secrets;

pub use policy_name::{MAX_POLICY_NAME_CHARS, policy_name};
