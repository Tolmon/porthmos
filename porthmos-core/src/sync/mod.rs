use porthmos_transfers::sync::OptionsConflict;
pub use porthmos_transfers::sync::{
    SyncAction, SyncBy, SyncDirection, SyncFacts, SyncItem, SyncOptions, SyncPlan, SyncReason, Tree, TreeEntry,
    TreeKind, compare, scan,
};
pub(crate) use porthmos_transfers::sync::{
    drop_case_clashes, drop_unstorable, drop_unstorable_with_counterparts, has_content,
};

use crate::i18n;

/// The translated side of [`SyncOptions`], which lives below the translations.
pub trait SyncOptionsText {
    fn validate(&self) -> Result<(), String>;
}

impl SyncOptionsText for SyncOptions {
    fn validate(&self) -> Result<(), String> {
        match self.conflict() {
            Some(OptionsConflict::SizeBothWays) => Err(i18n::text("sync.size_both")),
            Some(OptionsConflict::MirrorBothWays) => Err(i18n::text("sync.mirror_needs_direction")),
            None => Ok(()),
        }
    }
}

pub trait SyncReasonText {
    fn text(self) -> String;
}

impl SyncReasonText for SyncReason {
    fn text(self) -> String {
        i18n::text(match self {
            SyncReason::OnlyLocal => "sync.reason.only_local",
            SyncReason::OnlyRemote => "sync.reason.only_remote",
            SyncReason::LocalNewer => "sync.reason.local_newer",
            SyncReason::RemoteNewer => "sync.reason.remote_newer",
            SyncReason::TargetNewer => "sync.reason.target_newer",
            SyncReason::SameTimeDifferentSize => "sync.reason.same_time_other_size",
            SyncReason::SizeDiffers => "sync.reason.size_differs",
            SyncReason::SizeDiffersTimeUnknown => "sync.reason.size_differs_no_time",
            SyncReason::KindMismatch => "sync.reason.kind_mismatch",
            SyncReason::EmptyFolder => "sync.reason.empty_folder",
            SyncReason::OnlyOnTarget => "sync.reason.only_on_target",
        })
    }
}

pub fn mirror_delete_prompt(files: usize, folders: usize, place: &str) -> String {
    let files_text = i18n::plural("count.files", files);
    let folders_text = i18n::plural("count.empty_folders", folders);
    let what = match (files, folders) {
        (_, 0) => files_text,
        (0, _) => folders_text,
        _ => i18n::text_with("common.and", &[("first", &files_text), ("second", &folders_text)]),
    };
    i18n::text_with("sync.mirror_prompt", &[("what", &what), ("place", place)])
}

#[cfg(test)]
mod tests;
