pub use porthmos_transfers::folder_compare::{FolderMarks, Mark, TIME_TOLERANCE_SECS, compare_folders};

use crate::i18n;

pub trait FolderMarksText {
    fn summary(&self) -> String;
}

impl FolderMarksText for FolderMarks {
    fn summary(&self) -> String {
        match self.difference_count() {
            0 => i18n::text("folders.compare.identical"),
            count => i18n::plural("folders.compare.differences", count),
        }
    }
}

pub fn needs_server_message() -> String {
    i18n::text("folders.compare.needs_server")
}

#[cfg(test)]
mod tests;
