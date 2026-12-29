use crate::i18n;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use porthmos_audit::Outcome;
use porthmos_transfers::sync::run::{
    PendingDeletion, create_folders, delete_mirrored, deleted_summary, empty_folder_destination, missing_folders,
    planned_file, scan_plan, unreadable_folders_notice,
};
use porthmos_vfs::VfsPath;

use super::super::{Engine, Event, Internal, PlanningScan, TransferEvent};
use crate::{
    Location, Message, Severity,
    delete_prompt::this_computer,
    failure_report,
    sync::{SyncAction, SyncDirection, SyncOptions, SyncOptionsText, SyncPlan, SyncReason},
    tasks::Scope,
    transfer::{
        Direction,
        conflicts::Resolution,
        plan::{DirectoryPlan, PlannedFile},
        rows::RowKind,
    },
};

#[derive(Default)]
pub(crate) struct SyncState {
    plans: HashMap<u64, Arc<SyncPlan>>,
    scanning: HashSet<u64>,
    pending_deletions: HashMap<u64, PendingDeletion>,
}

impl SyncState {
    pub(crate) fn is_scanning(&self, batch_id: u64) -> bool {
        self.scanning.contains(&batch_id)
    }
}

impl Engine {
    pub(crate) fn start_sync(
        &mut self, session_id: u64, local_dir: VfsPath, remote_dir: VfsPath, options: SyncOptions,
    ) {
        if let Err(message) = options.validate() {
            self.report(Severity::Warning, message);
            return;
        }
        let Some(live) = self.book.sessions.get(&session_id) else {
            self.report(Severity::Warning, i18n::text("sync.session_gone"));
            return;
        };
        let (remote, name) = (live.fs.clone(), live.name.clone());
        let local = self.host.local_fs.clone();
        if options.direction == SyncDirection::Both && !(local.can_set_modified() && remote.can_set_modified()) {
            self.report(Severity::Warning, i18n::text_with("sync.both_unsupported", &[("name", &name)]));
            return;
        }
        let display_name = i18n::text_with("sync.title_local", &[("path", &local_dir.to_string())]);
        let batch_id = self.transfers.start_batch(display_name.clone());
        self.work.planning.push(PlanningScan { batch_id, session_id, direction: Direction::Upload, display_name });
        self.sync.scanning.insert(batch_id);

        let internal = self.internal.clone();
        self.tasks.spawn("sync-scan", Scope::Planning(batch_id), move |cancel| async move {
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
                    TransferEvent::SyncFailed { batch_id, message: failure_report(i18n::text("sync.failed"), &err) }
                }
            };
            let _ = internal.send(Internal::Transfer(event));
        });
    }

    pub(crate) fn sync_plan_ready(&mut self, batch_id: u64, plan: SyncPlan) {
        if self.tasks.take_cancelled(Scope::Planning(batch_id)) {
            self.sync_cancelled(batch_id);
            return;
        }
        self.sync.scanning.remove(&batch_id);
        self.clear_planning(batch_id);
        self.transfers.forget_batch_if_empty(batch_id);
        if !self.book.sessions.contains_key(&plan.session) {
            self.report(Severity::Error, i18n::text("sync.session_gone"));
            return;
        }
        if plan.skipped_symlinks > 0 {
            self.report(Severity::Warning, i18n::plural("transfer.skipped_symlinks", plan.skipped_symlinks));
        }
        if plan.unstorable > 0 {
            self.report(Severity::Warning, i18n::plural("sync.unstorable", plan.unstorable));
        }
        if plan.case_clashes > 0 {
            self.report(Severity::Warning, i18n::plural("sync.case_clash", plan.case_clashes));
        }
        if !plan.unreadable_folders.is_empty() {
            self.report(Severity::Warning, unreadable_folders_notice(&plan.unreadable_folders));
        }
        if plan.mirror_skipped_empty_source {
            self.report(Severity::Warning, i18n::text("sync.mirror_skipped"));
        }
        if plan.items.is_empty() {
            if !plan.mirror_skipped_empty_source {
                self.info(i18n::text("sync.in_sync"));
            }
            return;
        }
        let plan = Arc::new(plan);
        self.sync.plans.insert(batch_id, plan.clone());
        self.emit(Event::SyncPlanReady(plan));
    }

    pub(crate) fn run_sync(&mut self, sync_id: u64, choices: Vec<(u32, SyncAction)>) {
        let Some(plan) = self.sync.plans.remove(&sync_id) else {
            self.report(Severity::Warning, i18n::text("sync.plan_gone"));
            return;
        };
        if !self.book.sessions.contains_key(&plan.session) {
            self.report(Severity::Error, i18n::text("sync.session_gone"));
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
            self.report(Severity::Warning, i18n::plural("sync.ignored_choices", refused));
        }
        let nothing_chosen = uploads.is_empty()
            && downloads.is_empty()
            && upload_folders.is_empty()
            && download_folders.is_empty()
            && delete_files.is_empty()
            && delete_folders.is_empty();
        if nothing_chosen {
            self.info(i18n::text("sync.nothing"));
            return;
        }
        let pending = self.pending_deletion(&plan, delete_files, delete_folders);
        let mut copy_batch = None;
        for (direction, files, folders) in
            [(Direction::Upload, uploads, upload_folders), (Direction::Download, downloads, download_folders)]
        {
            if !files.is_empty() || !folders.is_empty() {
                copy_batch = self.start_sync_batch(&plan, direction, files, &folders);
            }
        }
        match (pending, copy_batch) {
            (Some(pending), Some(batch_id)) => {
                self.sync.pending_deletions.insert(batch_id, pending);
            }
            (Some(pending), None) => self.run_deletions(pending),
            (None, _) => {}
        }
    }

    fn pending_deletion(&self, plan: &SyncPlan, files: Vec<VfsPath>, folders: Vec<VfsPath>) -> Option<PendingDeletion> {
        if files.is_empty() && folders.is_empty() {
            return None;
        }
        let live = self.book.sessions.get(&plan.session)?;
        let (location, place, target_fs, source_fs, target_root, source_root) = match plan.options.direction {
            SyncDirection::RemoteToLocal => (
                Location::Local,
                this_computer(),
                self.host.local_fs.clone(),
                live.fs.clone(),
                plan.local_root.clone(),
                plan.remote_root.clone(),
            ),
            _ => (
                Location::Session(plan.session),
                live.name.clone(),
                live.fs.clone(),
                self.host.local_fs.clone(),
                plan.remote_root.clone(),
                plan.local_root.clone(),
            ),
        };
        Some(PendingDeletion { location, place, target_fs, source_fs, target_root, source_root, files, folders })
    }

    fn run_deletions(&mut self, pending: PendingDeletion) {
        let events = self.events.clone();
        let reporter = self.reporter.clone();
        let trail = self.trail_at(pending.location);
        let scope = match pending.location {
            Location::Session(id) => Scope::Session(id),
            Location::Local => Scope::Background,
        };
        self.tasks.spawn("sync-delete", scope, move |_| async move {
            let report = delete_mirrored(&pending).await;
            if let Some(trail) = &trail {
                let outcome = if report.failure.is_none() { Outcome::Ok } else { Outcome::Failed };
                let (files, folders, root) = (report.files, report.folders, &pending.target_root);
                trail.record("sync_delete", outcome, &format!("{files} files and {folders} folders under {root}"));
            }
            match &report.failure {
                Some((path, err)) => {
                    let message = match pending.location {
                        Location::Local => crate::Message::new(format!("{path}: {err}")),
                        Location::Session(_) => crate::failure_report(
                            i18n::text_with("sync.unable_delete", &[("path", &path.to_string())]),
                            err,
                        ),
                    };
                    reporter.report_cause(Severity::Error, message, err);
                }
                None => {
                    if let Some(text) = deleted_summary(&report, &pending.place) {
                        reporter.report(Severity::Info, text);
                    }
                    if report.changed > 0 {
                        reporter.report(Severity::Warning, i18n::plural("sync.left_alone", report.changed));
                    }
                }
            }
            let _ = events.send(Event::LocationChanged { location: pending.location });
        });
    }

    pub(crate) fn forget_pending_deletions(&mut self, batch_id: u64) {
        self.sync.pending_deletions.remove(&batch_id);
    }

    pub(crate) fn finish_pending_deletions(&mut self, batch_id: u64, copies_clean: bool) {
        let Some(pending) = self.sync.pending_deletions.remove(&batch_id) else {
            return;
        };
        if copies_clean {
            self.run_deletions(pending);
        } else {
            self.report(Severity::Warning, i18n::text("sync.deletions_skipped"));
        }
    }

    fn start_sync_batch(
        &mut self, plan: &SyncPlan, direction: Direction, files: Vec<PlannedFile>, empty_folders: &BTreeSet<VfsPath>,
    ) -> Option<u64> {
        let live = self.book.sessions.get(&plan.session)?;
        let (target_fs, target_root, arrow) = match direction {
            Direction::Upload => (live.fs.clone(), plan.remote_root.clone(), '\u{2191}'),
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
        let internal = self.internal.clone();
        self.tasks.spawn("sync-folders", Scope::Planning(batch_id), move |cancel| async move {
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
                    TransferEvent::SyncFailed { batch_id, message: failure_report(i18n::text("sync.failed"), &err) }
                }
            };
            let _ = internal.send(Internal::Transfer(event));
        });
        Some(batch_id)
    }

    pub(crate) fn sync_folders_ready(
        &mut self, batch_id: u64, session_id: u64, direction: Direction, plan: DirectoryPlan,
    ) {
        if !self.sync.is_scanning(batch_id) {
            return;
        }
        if self.tasks.take_cancelled(Scope::Planning(batch_id)) {
            self.sync_cancelled(batch_id);
            return;
        }
        self.sync.scanning.remove(&batch_id);
        self.clear_planning(batch_id);
        if !self.book.sessions.contains_key(&session_id) {
            self.sync.pending_deletions.remove(&batch_id);
            self.transfers.forget_batch_if_empty(batch_id);
            self.report(Severity::Error, i18n::text("sync.session_gone"));
            return;
        }
        let questions = crate::transfer::conflicts::conflict_indices(&plan).len();
        let answers = vec![Resolution::Overwrite; questions];
        self.apply_plan_ready(batch_id, session_id, direction, plan, &answers, true);
        if self.transfers.jobs_of(RowKind::Batch(batch_id)).is_empty() {
            self.finish_pending_deletions(batch_id, true);
        }
    }

    pub(crate) fn sync_cancelled(&mut self, batch_id: u64) {
        self.sync.scanning.remove(&batch_id);
        self.finish_pending_deletions(batch_id, false);
        let session = self.work.planning.iter().find(|scan| scan.batch_id == batch_id).map(|scan| scan.session_id);
        self.clear_planning(batch_id);
        self.transfers.forget_batch_if_empty(batch_id);
        if session.is_some_and(|session| self.book.sessions.contains_key(&session)) {
            self.info(i18n::text("sync.cancelled"));
        }
    }

    pub(crate) fn sync_failed(&mut self, batch_id: u64, message: Message) {
        self.sync.scanning.remove(&batch_id);
        self.finish_pending_deletions(batch_id, false);
        self.clear_planning(batch_id);
        self.transfers.forget_batch_if_empty(batch_id);
        self.report(Severity::Error, message);
    }

    pub(crate) fn cancel_sync(&mut self, sync_id: u64) {
        if self.sync.scanning.contains(&sync_id) {
            self.tasks.cancel(Scope::Planning(sync_id));
            return;
        }
        self.sync.plans.remove(&sync_id);
    }

    pub(crate) fn is_sync_scan(&self, kind: RowKind) -> bool {
        matches!(kind, RowKind::Scan(batch_id) if self.sync.is_scanning(batch_id))
    }

    pub(crate) fn drop_sync_plans(&mut self, should_drop: impl Fn(&SyncPlan) -> bool) {
        let dropped: Vec<u64> =
            self.sync.plans.values().filter(|plan| should_drop(plan)).map(|plan| plan.sync_id).collect();
        for sync_id in &dropped {
            self.sync.plans.remove(sync_id);
        }
        if !dropped.is_empty() {
            self.emit(Event::SyncWithdrawn { sync_ids: dropped });
        }
    }
}

#[cfg(test)]
mod tests;
