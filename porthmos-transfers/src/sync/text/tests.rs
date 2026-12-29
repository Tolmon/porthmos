use super::{
    super::{SyncBy, SyncDirection},
    *,
};
use SyncBy::{Size, Time};
use SyncDirection::{Both, LocalToRemote, RemoteToLocal};

fn options(direction: SyncDirection, by: SyncBy) -> SyncOptions {
    SyncOptions { direction, by, subfolders: true, mirror: false }
}

fn mirrored(direction: SyncDirection) -> SyncOptions {
    SyncOptions { mirror: true, ..options(direction, Time) }
}

#[test]
fn both_cannot_compare_by_size() {
    assert!(options(Both, Size).validate().is_err());
    assert!(options(Both, Time).validate().is_ok());
    assert!(options(LocalToRemote, Size).validate().is_ok());
    assert!(options(RemoteToLocal, Size).validate().is_ok());
}

#[test]
fn mirror_with_both_is_refused_with_its_own_message() {
    let message = mirrored(Both).validate().unwrap_err();

    assert!(message.starts_with("Mirror needs a direction"), "{message}");
    assert!(mirrored(LocalToRemote).validate().is_ok());
    assert!(mirrored(RemoteToLocal).validate().is_ok());
}

#[test]
fn the_delete_prompt_names_the_counts_and_the_place() {
    assert_eq!(
        mirror_delete_prompt(4, 1, "prod"),
        "Delete 4 files and 1 empty folder from prod? Folders left empty are removed too. This can't be undone."
    );
    assert_eq!(
        mirror_delete_prompt(1, 0, "This computer"),
        "Delete 1 file from This computer? Folders left empty are removed too. This can't be undone."
    );
    assert_eq!(
        mirror_delete_prompt(0, 2, "prod"),
        "Delete 2 empty folders from prod? Folders left empty are removed too. This can't be undone."
    );
}

#[test]
fn every_reason_reads_as_a_short_english_phrase() {
    let phrases = [
        (SyncReason::OnlyLocal, "new locally"),
        (SyncReason::OnlyRemote, "new on remote"),
        (SyncReason::LocalNewer, "local is newer"),
        (SyncReason::RemoteNewer, "remote is newer"),
        (SyncReason::TargetNewer, "target is newer"),
        (SyncReason::SameTimeDifferentSize, "same time, other size"),
        (SyncReason::SizeDiffers, "size differs"),
        (SyncReason::SizeDiffersTimeUnknown, "size differs, no time"),
        (SyncReason::KindMismatch, "file vs folder"),
        (SyncReason::EmptyFolder, "new empty folder"),
        (SyncReason::OnlyOnTarget, "only on the target"),
    ];
    for (reason, phrase) in phrases {
        assert_eq!(reason.text(), phrase);
    }
}
