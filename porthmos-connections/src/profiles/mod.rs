pub mod draft;
pub mod environment;
pub mod labels;
pub mod profile;

use std::sync::Arc;

pub use draft::{DraftProblem, ProfileDraft, SecretEdit};
pub use environment::{EnvironmentTier, ServerColor};
pub use labels::Labels;
use porthmos_protocol::Protocol;
pub use profile::{ConnectionEntry, ConnectionProfile, ConnectionSource, DEFAULT_PROTOCOL};

const FALLBACK_PORT: u16 = 22;
pub const PASSWORD_MARKER: &str = "password";

pub fn default_port_for(protocols: &[Arc<dyn Protocol>], protocol_id: &str) -> u16 {
    protocols
        .iter()
        .find(|protocol| protocol.id() == protocol_id)
        .map_or(FALLBACK_PORT, |protocol| protocol.default_port())
}
