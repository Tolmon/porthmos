pub use porthmos_transfers::folder_compare::{
    FolderMarks, FolderMarksText, Mark, TIME_TOLERANCE_SECS, compare_folders,
};

use crate::i18n;

pub fn needs_server_message() -> String {
    i18n::text("folders.compare.needs_server")
}

#[cfg(test)]
mod tests;
