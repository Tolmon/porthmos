//! File browsing without a UI: the engine feature that serves a panel, its bookmarks, what a file looks like when
//! previewed, compared or edited, how two folders differ, and what is said before deleting or about its properties.

use porthmos_i18n as i18n;

pub mod bookmarks;
pub mod delete_prompt;
pub mod diff;
pub mod edit;
pub mod feature;
pub mod folder_compare;
pub mod listing;
pub mod path_completion;
pub mod path_text;
pub mod permission_tree;
pub mod permissions;
pub mod preview;
pub mod properties;
pub mod size_text;

pub use size_text::size_text;
