//! File browsing without the engine or a UI: what a panel lists, what a file looks like when
//! previewed, compared or edited, and what is said before deleting or about its properties.

use porthmos_i18n as i18n;

pub mod delete_prompt;
pub mod diff;
pub mod edit;
pub mod listing;
pub mod permission_tree;
pub mod permissions;
pub mod preview;
pub mod properties;
pub mod size_text;

pub use size_text::size_text;
