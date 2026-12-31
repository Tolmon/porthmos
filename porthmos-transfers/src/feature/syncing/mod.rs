use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use porthmos_i18n as i18n;
use porthmos_kernel::{Context, Location, Message, Severity, tasks::Scope};
use porthmos_vfs::VfsPath;

use super::{ID, Output, PlanningScan, TransferEvent, Transfers, send};
use crate::{
    Direction,
    conflicts::Resolution,
    plan::{DirectoryPlan, PlannedFile},
    rows::RowKind,
    sync::{
        OptionsConflict, SyncAction, SyncDirection, SyncOptions, SyncPlan, SyncReason,
        run::{
            DeletionReport, PendingDeletion, create_folders, delete_mirrored, deleted_summary,
            empty_folder_destination, missing_folders, planned_file, scan_plan, unreadable_folders_notice,
        },
    },
};

#[derive(Default)]
pub struct SyncState {
    pub plans: HashMap<u64, Arc<SyncPlan>>,
    pub scanning: HashSet<u64>,
    pub pending_deletions: HashMap<u64, PendingDeletion>,
}

impl SyncState {
    pub fn is_scanning(&self, batch_id: u64) -> bool {
        self.scanning.contains(&batch_id)
    }
}

/// How a mirror delete ended.
pub struct Deleted {
    location: Location,
    place: String,
    report: DeletionReport,
}

impl Transfers {
    pub fn start_sync(
        &mut self, cx: &Context<'_>, session_id: u64, local_dir: VfsPath, remote_dir: VfsPath, options: SyncOptions,
    ) {
        if let Some(conflict) = options.conflict() {
            let key = match conflict {
                OptionsConflict::SizeBothWays => "sync.size_both",
                OptionsConflict::MirrorBothWays => "sync.mirror_needs_direction",
            };
            cx.report(Severity::Warning, i18n::text(key));
            return;
        }
        let Some(remote) = Self::file_system(cx, session_id) else {
            cx.report(Severity::Warning, i18n::text("sync.session_gone"));
            return;
        };
        let name = Self::session_name(cx, session_id);
        let local = self.host.local_fs.clone();
        if options.direction == SyncDirection::Both && !(local.can_set_modified() && remote.can_set_modified()) {
            cx.report(Severity::Warning, i18n::text_with("sync.both_unsupported", &[("name", &name)]));
            return;
        }
        let display_name = i18n::text_with("sync.title_local", &[("path", &local_dir.to_string())]);
        let batch_id = self.transfers.start_batch(display_name.clone());
        self.work.planning.push(PlanningScan { batch_id, session_id, direction: Direction::Upload, display_name });
        self.sync.scanning.insert(batch_id);

        let internal = cx.outbox();
        cx.tasks().spawn("sync-scan", Scope::Planning(batch_id), move |cancel| async move {
            let scanned = scan_plan(
                batch_id,
                session_id,
                local.as_ref(),
                local_dir,
                remote.as_ref(),
                remote_dir,
                options,
                &cancel,
            )
            .await;
            let event = match scanned {
                Ok(Some(plan)) => TransferEvent::SyncPlanReady { batch_id, plan },
                Ok(None) => TransferEvent::SyncCancelled { batch_id },
                Err(err) => {
                    tracing::debug!("{err:?}");
                    TransferEvent::SyncFailed {
                        batch_id,
                        message: Message::with_cause(i18n::text("sync.failed"), &err),
                    }
                }
            };
            send(&internal, event);
        });
    }

    pub fn sync_plan_ready(&mut self, cx: &Context<'_>, batch_id: u64, plan: SyncPlan) {
        if cx.tasks().take_cancelled(Scope::Planning(batch_id)) {
            self.sync_cancelled(cx, batch_id);
            return;
        }
        self.sync.scanning.remove(&batch_id);
        self.clear_planning(cx, batch_id);
        self.transfers.forget_batch_if_empty(batch_id);
        if !Self::has_session(cx, plan.session) {
            cx.report(Severity::Error, i18n::text("sync.session_gone"));
            return;
        }
        if plan.skipped_symlinks > 0 {
            cx.report(Severity::Warning, i18n::plural("transfer.skipped_symlinks", plan.skipped_symlinks));
        }
        if plan.unstorable > 0 {
            cx.report(Severity::Warning, i18n::plural("sync.unstorable", plan.unstorable));
        }
        if plan.case_clashes > 0 {
            cx.report(Severity::Warning, i18n::plural("sync.case_clash", plan.case_clashes));
        }
        if !plan.unreadable_folders.is_empty() {
            cx.report(Severity::Warning, unreadable_folders_notice(&plan.unreadable_folders));
        }
        if plan.mirror_skipped_empty_source {
            cx.report(Severity::Warning, i18n::text("sync.mirror_skipped"));
        }
        if plan.items.is_empty() {
            if !plan.mirror_skipped_empty_source {
                cx.info(i18n::text("sync.in_sync"));
            }
            return;
        }
        let plan = Arc::new(plan);
        self.sync.plans.insert(batch_id, plan.clone());
        cx.emit(ID, Output::SyncPlanReady(plan));
    }

    pub fn run_sync(&mut self, cx: &Context<'_>, sync_id: u64, choices: Vec<(u32, SyncAction)>) {
        let Some(plan) = self.sync.plans.remove(&sync_id) else {
            cx.report(Severity::Warning, i18n::text("sync.plan_gone"));
            return;
        };
        if !Self::has_session(cx, plan.session) {
            cx.report(Severity::Error, i18n::text("sync.session_gone"));
            return;
        }
        let mut uploads = Vec::new();
        let mut downloads = Vec::new();
        let mut delete_files = Vec::new();
        let mut delete_folders = Vec::new();
        let mut upload_folders = BTreeSet::new();
        let mut download_folders = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut refused = 0;
        for (id, action) in choices {
            let Some(item) = plan.items.get(id as usize).filter(|item| item.id == id) else {
                refused += 1;
                continue;
            };
            if !seen.insert(id) {
                refused += 1;
                continue;
            }
            if action == SyncAction::Skip {
                continue;
            }
            let unchanged = action == item.action;
            if !item.allows(action, plan.options.direction) || !(unchanged || item.flippable) {
                refused += 1;
                continue;
            }
            if action == SyncAction::Delete {
                if item.reason == SyncReason::EmptyFolder {
                    delete_folders.push(item.path.clone());
                } else {
                    delete_files.push(item.path.clone());
                }
                continue;
            }
            if item.reason == SyncReason::EmptyFolder {
                match empty_folder_destination(&plan, item, action) {
                    Some(folder) if action == SyncAction::Upload => upload_folders.insert(folder),
                    Some(folder) => download_folders.insert(folder),
                    None => {
                        refused += 1;
                        false
                    }
                };
                continue;
            }
            match planned_file(&plan, item, action) {
                Some(file) if action == SyncAction::Upload => uploads.push(file),
                Some(file) => downloads.push(file),
                None => refused += 1,
            }
        }
        if refused > 0 {
            cx.report(Severity::Warning, i18n::plural("sync.ignored_choices", refused));
        }
        let nothing_chosen = uploads.is_empty()
            && downloads.is_empty()
            && upload_folders.is_empty()
            && download_folders.is_empty()
            && delete_files.is_empty()
            && delete_folders.is_empty();
        if nothing_chosen {
            cx.info(i18n::text("sync.nothing"));
            return;
        }
        let pending = self.pending_deletion(cx, &plan, delete_files, delete_folders);
        let mut copy_batch = None;
        for (direction, files, folders) in
            [(Direction::Upload, uploads, upload_folders), (Direction::Download, downloads, download_folders)]
        {
            if !files.is_empty() || !folders.is_empty() {
                copy_batch = self.start_sync_batch(cx, &plan, direction, files, &folders);
            }
        }
        match (pending, copy_batch) {
            (Some(pending), Some(batch_id)) => {
                self.sync.pending_deletions.insert(batch_id, pending);
            }
            (Some(pending), None) => self.run_deletions(cx, pending),
            (None, _) => {}
        }
    }

    fn pending_deletion(
        &self, cx: &Context<'_>, plan: &SyncPlan, files: Vec<VfsPath>, folders: Vec<VfsPath>,
    ) -> Option<PendingDeletion> {
        if files.is_empty() && folders.is_empty() {
            return None;
        }
        let remote = Self::file_system(cx, plan.session)?;
        let (location, place, target_fs, source_fs, target_root, source_root) = match plan.options.direction {
            SyncDirection::RemoteToLocal => (
                Location::Local,
                i18n::text("place.this_computer"),
                self.host.local_fs.clone(),
                remote,
                plan.local_root.clone(),
                plan.remote_root.clone(),
            ),
            _ => (
                Location::Session(plan.session),
                Self::session_name(cx, plan.session),
                remote,
                self.host.local_fs.clone(),
                plan.remote_root.clone(),
                plan.local_root.clone(),
            ),
        };
        Some(PendingDeletion { location, place, target_fs, source_fs, target_root, source_root, files, folders })
    }

    fn run_deletions(&mut self, cx: &Context<'_>, pending: PendingDeletion) {
        let outbox = cx.outbox();
        let (trail, scope) = match pending.location {
            Location::Session(id) => (Some(cx.trail(id)), Scope::Session(id)),
            Location::Local => (None, Scope::Background),
        };
        cx.tasks().spawn("sync-delete", scope, move |_| async move {
            let report = delete_mirrored(&pending).await;
            let (files, folders, root) = (report.files, report.folders, &pending.target_root);
            if let Some(trail) = &trail {
                trail(
                    "sync_delete",
                    report.failure.is_none(),
                    &format!("{files} files and {folders} folders under {root}"),
                );
            }
            // the only trace when the engine is stopping and the result below is lost
            tracing::info!("mirror delete removed {files} files and {folders} folders under {root}");
            let deleted = Deleted { location: pending.location, place: pending.place, report };
            send(&outbox, TransferEvent::SyncDeleted(deleted));
        });
    }

    pub(super) fn sync_deleted(&mut self, cx: &Context<'_>, deleted: Deleted) {
        let Deleted { location, place, report } = deleted;
        match &report.failure {
            Some((path, err)) => {
                let message = match location {
                    Location::Local => Message::new(format!("{path}: {err}")),
                    Location::Session(_) => {
                        Message::with_cause(i18n::text_with("sync.unable_delete", &[("path", &path.to_string())]), err)
                    }
                };
                tracing::debug!("{err:?}");
                cx.report(Severity::Error, message);
            }
            None => {
                if let Some(text) = deleted_summary(&report, &place) {
                    cx.report(Severity::Info, text);
                }
                if report.changed > 0 {
                    cx.report(Severity::Warning, i18n::plural("sync.left_alone", report.changed));
                }
            }
        }
        cx.location_changed(location);
    }

    pub fn forget_pending_deletions(&mut self, batch_id: u64) {
        self.sync.pending_deletions.remove(&batch_id);
    }

    pub fn finish_pending_deletions(&mut self, cx: &Context<'_>, batch_id: u64, copies_clean: bool) {
        let Some(pending) = self.sync.pending_deletions.remove(&batch_id) else {
            return;
        };
        if copies_clean {
            self.run_deletions(cx, pending);
        } else {
            cx.report(Severity::Warning, i18n::text("sync.deletions_skipped"));
        }
    }

    fn start_sync_batch(
        &mut self, cx: &Context<'_>, plan: &SyncPlan, direction: Direction, files: Vec<PlannedFile>,
        empty_folders: &BTreeSet<VfsPath>,
    ) -> Option<u64> {
        let remote = Self::file_system(cx, plan.session)?;
        let (target_fs, target_root, arrow) = match direction {
            Direction::Upload => (remote, plan.remote_root.clone(), '\u{2191}'),
            Direction::Download => (self.host.local_fs.clone(), plan.local_root.clone(), '\u{2193}'),
        };
        let rules = target_fs.name_rules();
        let display_name =
            i18n::text_with("sync.title_arrow", &[("arrow", &arrow.to_string()), ("path", &target_root.to_string())]);
        let batch_id = self.transfers.start_batch(display_name.clone());
        let session_id = plan.session;
        self.work.planning.push(PlanningScan { batch_id, session_id, direction, display_name });
        self.sync.scanning.insert(batch_id);
        let folders = missing_folders(&files, empty_folders, &target_root);
        let internal = cx.outbox();
        cx.tasks().spawn("sync-folders", Scope::Planning(batch_id), move |cancel| async move {
            let event = match create_folders(target_fs.as_ref(), &folders, &cancel).await {
                Ok(true) => TransferEvent::SyncFoldersReady {
                    batch_id,
                    session_id,
                    direction,
                    plan: DirectoryPlan {
                        files,
                        skipped_symlinks: 0,
                        taken_names: HashMap::new(),
                        renamed: Vec::new(),
                        name_rules: rules,
                    },
                },
                Ok(false) => TransferEvent::SyncCancelled { batch_id },
                Err(err) => {
                    tracing::debug!("{err:?}");
                    TransferEvent::SyncFailed {
                        batch_id,
                        message: Message::with_cause(i18n::text("sync.failed"), &err),
                    }
                }
            };
            send(&internal, event);
        });
        Some(batch_id)
    }

    pub fn sync_folders_ready(
        &mut self, cx: &Context<'_>, batch_id: u64, session_id: u64, direction: Direction, plan: DirectoryPlan,
    ) {
        if !self.sync.is_scanning(batch_id) {
            return;
        }
        if cx.tasks().take_cancelled(Scope::Planning(batch_id)) {
            self.sync_cancelled(cx, batch_id);
            return;
        }
        self.sync.scanning.remove(&batch_id);
        self.clear_planning(cx, batch_id);
        if !Self::has_session(cx, session_id) {
            self.sync.pending_deletions.remove(&batch_id);
            self.transfers.forget_batch_if_empty(batch_id);
            cx.report(Severity::Error, i18n::text("sync.session_gone"));
            return;
        }
        let questions = crate::conflicts::conflict_indices(&plan).len();
        let answers = vec![Resolution::Overwrite; questions];
        self.apply_plan_ready(cx, batch_id, session_id, direction, plan, &answers, true);
        if self.transfers.jobs_of(RowKind::Batch(batch_id)).is_empty() {
            self.finish_pending_deletions(cx, batch_id, true);
        }
    }

    pub fn sync_cancelled(&mut self, cx: &Context<'_>, batch_id: u64) {
        self.sync.scanning.remove(&batch_id);
        self.finish_pending_deletions(cx, batch_id, false);
        let session = self.work.planning.iter().find(|scan| scan.batch_id == batch_id).map(|scan| scan.session_id);
        self.clear_planning(cx, batch_id);
        self.transfers.forget_batch_if_empty(batch_id);
        if session.is_some_and(|session| Self::has_session(cx, session)) {
            cx.info(i18n::text("sync.cancelled"));
        }
    }

    pub fn sync_failed(&mut self, cx: &Context<'_>, batch_id: u64, message: Message) {
        self.sync.scanning.remove(&batch_id);
        self.finish_pending_deletions(cx, batch_id, false);
        self.clear_planning(cx, batch_id);
        self.transfers.forget_batch_if_empty(batch_id);
        cx.report(Severity::Error, message);
    }

    pub fn cancel_sync(&mut self, cx: &Context<'_>, sync_id: u64) {
        if self.sync.scanning.contains(&sync_id) {
            cx.tasks().cancel(Scope::Planning(sync_id));
            return;
        }
        self.sync.plans.remove(&sync_id);
    }

    pub fn is_sync_scan(&self, kind: RowKind) -> bool {
        matches!(kind, RowKind::Scan(batch_id) if self.sync.is_scanning(batch_id))
    }

    pub fn drop_sync_plans(&mut self, cx: &Context<'_>, should_drop: impl Fn(&SyncPlan) -> bool) {
        let dropped: Vec<u64> =
            self.sync.plans.values().filter(|plan| should_drop(plan)).map(|plan| plan.sync_id).collect();
        for sync_id in &dropped {
            self.sync.plans.remove(sync_id);
        }
        if !dropped.is_empty() {
            cx.emit(ID, Output::SyncWithdrawn { sync_ids: dropped });
        }
    }
}

#[cfg(test)]
mod tests;
