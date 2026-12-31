//! The work a sync does outside the queue: scanning into a plan, making folders and mirroring deletions.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use porthmos_i18n as i18n;
use porthmos_kernel::Location;
use porthmos_vfs::{ErrorKind, FileKind, FileSystem, ProtocolError, VfsPath};

use super::{self as sync, SyncAction, SyncDirection, SyncItem, SyncOptions, SyncPlan, scan::scan_both};
use crate::plan::{ExistingFile, PlannedFile, ensure_directory};

const NAMED_UNREADABLE_FOLDERS: usize = 3;

pub struct DeletionReport {
    pub files: usize,
    pub folders: usize,
    pub changed: usize,
    pub failure: Option<(VfsPath, ProtocolError)>,
}

pub fn deleted_summary(report: &DeletionReport, place: &str) -> Option<String> {
    let mut parts = Vec::new();
    if report.files > 0 {
        parts.push(i18n::plural("count.files", report.files));
    }
    if report.folders > 0 {
        parts.push(i18n::plural("count.folders", report.folders));
    }
    let what = match parts.as_slice() {
        [] => return None,
        [only] => only.clone(),
        [first, second] => i18n::text_with("common.and", &[("first", first), ("second", second)]),
        _ => parts.join(", "),
    };
    Some(i18n::plural_with("sync.deleted", report.files + report.folders, &[("what", &what), ("place", place)]))
}

pub async fn is_target_only(source_fs: &dyn FileSystem, source_root: &VfsPath, relative: &VfsPath) -> bool {
    match source_fs.stat(&source_root.join(relative)).await {
        Ok(_) => false,
        Err(err) => err.kind() == ErrorKind::NotFound,
    }
}

pub async fn remove_if_empty(fs: &dyn FileSystem, folder: &VfsPath) -> Result<bool, ProtocolError> {
    match fs.list(folder).await {
        Ok(entries) if entries.is_empty() => {}
        _ => return Ok(false),
    }
    match fs.remove_dir(folder).await {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == ErrorKind::Unsupported => fs.delete(folder).await.map(|()| true),
        Err(err) => Err(err),
    }
}

pub async fn delete_mirrored(pending: &PendingDeletion) -> DeletionReport {
    let mut report = DeletionReport { files: 0, folders: 0, changed: 0, failure: None };
    for relative in &pending.files {
        let path = pending.target_root.join(relative);
        let still_a_target_only_file = match pending.target_fs.stat(&path).await {
            Ok(metadata) => metadata.kind == FileKind::File,
            Err(_) => false,
        } && is_target_only(pending.source_fs.as_ref(), &pending.source_root, relative)
            .await;
        if !still_a_target_only_file {
            report.changed += 1;
            continue;
        }
        if let Err(err) = pending.target_fs.delete(&path).await {
            report.failure = Some((path, err));
            return report;
        }
        report.files += 1;
    }
    let mut candidates: BTreeSet<VfsPath> = pending.folders.iter().cloned().collect();
    for relative in pending.files.iter().chain(&pending.folders) {
        for ancestor in relative.ancestors().skip(1).filter(|ancestor| !ancestor.is_empty()) {
            if !candidates.contains(&ancestor)
                && is_target_only(pending.source_fs.as_ref(), &pending.source_root, &ancestor).await
            {
                candidates.insert(ancestor);
            }
        }
    }
    let mut ordered: Vec<VfsPath> = candidates.into_iter().collect();
    ordered.sort_by_key(|folder| std::cmp::Reverse(folder.segments().count()));
    for relative in ordered {
        let path = pending.target_root.join(&relative);
        match remove_if_empty(pending.target_fs.as_ref(), &path).await {
            Ok(true) => report.folders += 1,
            Ok(false) => {}
            Err(err) => {
                report.failure = Some((path, err));
                return report;
            }
        }
    }
    report
}

pub fn unreadable_folders_notice(folders: &[VfsPath]) -> String {
    let named: Vec<String> = folders.iter().take(NAMED_UNREADABLE_FOLDERS).map(|folder| folder.to_string()).collect();
    let more = folders.len().saturating_sub(NAMED_UNREADABLE_FOLDERS);
    let tail = if more > 0 {
        format!(" {}", i18n::text_with("common.and_more", &[("count", &more.to_string())]))
    } else {
        String::new()
    };
    let names = format!("{}{tail}", named.join(", "));
    i18n::plural_with("sync.unreadable", folders.len(), &[("names", &names)])
}

pub struct PendingDeletion {
    pub location: Location,
    pub place: String,
    pub target_fs: Arc<dyn FileSystem>,
    pub source_fs: Arc<dyn FileSystem>,
    pub target_root: VfsPath,
    pub source_root: VfsPath,
    pub files: Vec<VfsPath>,
    pub folders: Vec<VfsPath>,
}

pub fn planned_file(plan: &SyncPlan, item: &SyncItem, action: SyncAction) -> Option<PlannedFile> {
    let local = plan.local_root.join(&item.path);
    let remote = plan.remote_root.join(&item.path);
    let (source, destination, from, onto) = match action {
        SyncAction::Upload => (local, remote, item.local?, item.remote),
        SyncAction::Download => (remote, local, item.remote?, item.local),
        SyncAction::Skip | SyncAction::Delete => return None,
    };
    Some(PlannedFile {
        source,
        destination,
        display_name: item.path.to_string_lossy().into_owned(),
        size: from.size,
        existing: onto.map(|facts| ExistingFile { size: facts.size, modified: facts.modified, is_dir: false }),
        source_modified: from.modified,
        partial: None,
        resume: false,
    })
}

pub fn empty_folder_destination(plan: &SyncPlan, item: &SyncItem, action: SyncAction) -> Option<VfsPath> {
    match action {
        SyncAction::Upload => Some(plan.remote_root.join(&item.path)),
        SyncAction::Download => Some(plan.local_root.join(&item.path)),
        SyncAction::Skip | SyncAction::Delete => None,
    }
}

pub fn missing_folders(files: &[PlannedFile], empty_folders: &BTreeSet<VfsPath>, root: &VfsPath) -> BTreeSet<VfsPath> {
    let mut folders = BTreeSet::new();
    let below_root = files
        .iter()
        .flat_map(|file| file.destination.ancestors().skip(1))
        .chain(empty_folders.iter().flat_map(|folder| folder.ancestors()));
    for ancestor in below_root {
        if ancestor != *root && ancestor.starts_with(root) {
            folders.insert(ancestor);
        }
    }
    folders
}

pub async fn create_folders(
    fs: &dyn FileSystem, folders: &BTreeSet<VfsPath>, cancel: &AtomicBool,
) -> Result<bool, ProtocolError> {
    for folder in folders {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        ensure_directory(fs, folder).await?;
    }
    Ok(true)
}

/// Scans both folders and lists what a sync between them would do; `None` when the scan was cancelled.
#[allow(clippy::too_many_arguments)]
pub async fn scan_plan(
    sync_id: u64, session: u64, local: &dyn FileSystem, local_dir: VfsPath, remote: &dyn FileSystem,
    remote_dir: VfsPath, options: SyncOptions, cancel: &AtomicBool,
) -> Result<Option<SyncPlan>, ProtocolError> {
    let (local_rules, remote_rules) = (local.name_rules(), remote.name_rules());
    let tolerance = local.time_resolution().max(remote.time_resolution()).as_secs();
    let target_keeps_times = match options.direction {
        SyncDirection::LocalToRemote => remote.can_set_modified(),
        SyncDirection::RemoteToLocal => local.can_set_modified(),
        SyncDirection::Both => true,
    };
    let Some((mut local_scan, mut remote_scan)) =
        scan_both(local, &local_dir, remote, &remote_dir, options.subfolders, cancel).await?
    else {
        return Ok(None);
    };
    let mut case_clashes = 0;
    let mut unstorable = 0;
    if options.direction != SyncDirection::RemoteToLocal {
        unstorable += if options.mirror {
            sync::drop_unstorable_with_counterparts(&mut local_scan.tree, &mut remote_scan.tree, remote_rules)
        } else {
            sync::drop_unstorable(&mut local_scan.tree, remote_rules)
        };
        case_clashes += sync::drop_case_clashes(&mut local_scan.tree, &mut remote_scan.tree, remote_rules);
    }
    if options.direction != SyncDirection::LocalToRemote {
        unstorable += if options.mirror {
            sync::drop_unstorable_with_counterparts(&mut remote_scan.tree, &mut local_scan.tree, local_rules)
        } else {
            sync::drop_unstorable(&mut remote_scan.tree, local_rules)
        };
        case_clashes += sync::drop_case_clashes(&mut remote_scan.tree, &mut local_scan.tree, local_rules);
    }
    let source_tree = match options.direction {
        SyncDirection::RemoteToLocal => &remote_scan.tree,
        _ => &local_scan.tree,
    };
    let mirror_skipped_empty_source = options.mirror && !sync::has_content(source_tree);
    Ok(Some(SyncPlan {
        sync_id,
        session,
        local_root: local_dir,
        remote_root: remote_dir,
        options,
        items: sync::compare(&local_scan.tree, &remote_scan.tree, options, tolerance, target_keeps_times),
        skipped_symlinks: local_scan.skipped_symlinks + remote_scan.skipped_symlinks,
        unreadable_folders: local_scan.unreadable,
        case_clashes,
        unstorable,
        mirror_skipped_empty_source,
    }))
}
