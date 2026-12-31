pub mod drawer;
mod error_codes;
pub mod launch;
mod message;
mod run;

use porthmos_kernel::FeatureId;

pub use message::{TerminalCommand, TerminalReply};
pub use run::TerminalFeature;

pub const ID: FeatureId = FeatureId("terminal");
