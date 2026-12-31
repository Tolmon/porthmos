use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use porthmos_i18n as i18n;
use porthmos_kernel::{Context, Location, Message, Severity, tasks::Scope};
use porthmos_vfs::{Entry, FileSystem, PART_SUFFIX, ProtocolError, VfsPath};

use super::{ConflictReview, ID, MoveBatch, Output, PlanningScan, TransferEvent, Transfers, send};
use crate::{
    Direction, JobStatus, TransferJob, TransferOutcome,
    conflicts::{ConflictInfo, Resolution},
    job::Destination,
    moves::without_symlinks,
    plan::{DirectoryPlan, PlanOutcome},
    rows::{QueueRow, RowKind},
    session,
};

impl Transfers {
    pub fn filesystems_for(
        &self, cx: &Context<'_>, session_id: u64, direction: Direction,
    ) -> Option<(Arc<dyn FileSystem>, Arc<dyn FileSystem>)> {
        session::filesystems_for(cx, &self.host.local_fs, session_id, direction)
    }

    pub fn copy(&mut self, cx: &Context<'_>, from: Location, entries: Vec<Entry>, to: Location, dest_dir: VfsPath) {
        self.copy_or_move(cx, from, entries, to, dest_dir, false);
    }

    pub fn copy_or_move(
        &mut self, cx: &Context<'_>, from: Location, entries: Vec<Entry>, to: Location, dest_dir: VfsPath, moving: bool,
    ) {
        let (session_id, direction) = match (from, to) {
            (Location::Local, Location::Session(session_id)) => (session_id, Direction::Upload),
            (Location::Session(session_id), Location::Local) => (session_id, Direction::Download),
            _ => {
                let key = if moving { "transfer.between_remotes.move" } else { "transfer.between_remotes.copy" };
                cx.report(Severity::Warning, i18n::text(key));
                return;
            }
        };
        if entries.is_empty() {
            return;
        }

        self.start_copy_plan(cx, session_id, direction, entries, dest_dir, moving);
        self.fill_transfer_slots(cx);
    }

    fn start_copy_plan(
        &mut self, cx: &Context<'_>, session_id: u64, direction: Direction, entries: Vec<Entry>, dest_dir: VfsPath,
        moving: bool,
    ) {
        let kind = if moving { "move" } else { "copy" };
        let Some((source, destination)) = self.filesystems_for(cx, session_id, direction) else {
            cx.report(Severity::Error, i18n::text(&format!("transfer.disconnected.{kind}")));
            return;
        };

        let mut display_name = match entries.as_slice() {
            [entry] => entry.name.clone(),
            [first, second] => format!("{}, {}", first.name, second.name),
            [first, second, rest @ ..] => format!(
                "{}, {}, {}",
                first.name,
                second.name,
                i18n::text_with("common.and_more", &[("count", &rest.len().to_string())])
            ),
            [] => i18n::plural("common.items", 0),
        };
        if moving {
            display_name = i18n::text_with("transfer.move_suffix", &[("name", &display_name)]);
        }
        let batch_id = self.transfers.start_batch(display_name.clone());
        if moving {
            let roots = entries.iter().filter(|entry| entry.is_dir()).map(|entry| entry.path.clone()).collect();
            self.work.moves.insert(batch_id, MoveBatch { session_id, direction, roots });
        }
        self.work.planning.push(PlanningScan { batch_id, session_id, direction, display_name });

        let internal = cx.outbox();
        cx.tasks().spawn("plan-copy", Scope::Planning(batch_id), move |cancel| async move {
            let planned = async {
                let (entries, skipped_selected) =
                    if moving { without_symlinks(source.as_ref(), entries).await? } else { (entries, 0) };
                let plan = match direction {
                    Direction::Download => {
                        crate::plan::plan_download(source.as_ref(), destination.as_ref(), entries, &dest_dir, &cancel)
                            .await
                    }
                    Direction::Upload => {
                        crate::plan::plan_copy(source.as_ref(), destination.as_ref(), entries, &dest_dir, &cancel).await
                    }
                };
                let outcome = plan?;
                Ok::<_, ProtocolError>((outcome, skipped_selected))
            }
            .await;
            let event = match planned {
                Ok((PlanOutcome::Ready(mut plan), skipped_selected)) => {
                    plan.skipped_symlinks += skipped_selected;
                    TransferEvent::PlanReady { batch_id, session_id, direction, plan }
                }
                Ok((PlanOutcome::Cancelled, _)) => TransferEvent::PlanCancelled { batch_id, session_id, direction },
                Err(err) => {
                    tracing::debug!("{err:?}");
                    TransferEvent::PlanFailed {
                        batch_id,
                        message: Message::with_cause(i18n::text(&format!("transfer.plan_failed.{kind}")), &err),
                    }
                }
            };
            send(&internal, event);
        });
    }

    pub fn fill_transfer_slots(&mut self, cx: &Context<'_>) {
        loop {
            let startable = self.transfers.startable_limited(self.work.max_parallel, |session_id| {
                Self::file_system(cx, session_id).and_then(|fs| fs.transfer_limit())
            });
            if startable.is_empty() {
                return;
            }
            for id in startable {
                self.start_transfer(cx, id);
            }
        }
    }

    fn start_transfer(&mut self, cx: &Context<'_>, id: u64) {
        let Some(job) = self.transfers.get(id) else {
            return;
        };
        let session_id = job.session_id;
        let display_name = job.display_name.clone();

        let Some((source, destination)) = self.filesystems_for(cx, session_id, job.direction) else {
            if let Some(mut job) = self.transfers.get_mut(id) {
                job.status = JobStatus::Failed(Message::from(i18n::text("common.session_disconnected")));
            }
            cx.report(Severity::Error, i18n::text_with("transfer.job_disconnected", &[("name", &display_name)]));
            self.refresh_transfer_destination(cx, id);
            return;
        };

        let Some(mut job) = self.transfers.get_mut(id) else {
            return;
        };
        job.status = JobStatus::InProgress;
        job.attempts += 1;
        let (source_path, destination_path) = job.source_and_destination();
        let resume = job.resume && !job.remove_source;
        let keep_modified = job.modified;
        let uploads = job.direction == Direction::Upload;
        drop(job);
        let trail = uploads.then(|| cx.trail(session_id));

        let internal = cx.outbox();
        let limit = self.work.speed_limit.clone();
        cx.tasks().spawn("transfer", Scope::Transfer(id), move |cancel| async move {
            let progress = internal.clone();
            let result = crate::execute_preserving(
                source.as_ref(),
                &source_path,
                destination.as_ref(),
                &destination_path,
                &cancel,
                resume,
                keep_modified,
                &limit,
                move |transferred| {
                    send(&progress, TransferEvent::Progress { id, transferred });
                },
            )
            .await;
            if let Some(trail) = &trail {
                let summary = destination_path.to_string();
                match &result {
                    Ok(executed) if executed.outcome == TransferOutcome::Cancelled => {}
                    other => trail("upload", other.is_ok(), &summary),
                }
            }

            let event = match result {
                Ok(executed) => {
                    if !executed.times_kept {
                        send(&internal, TransferEvent::TimesNotKept { id });
                    }
                    if !executed.permissions_kept {
                        send(&internal, TransferEvent::PermissionsNotKept { id });
                    }
                    TransferEvent::Finished { id, outcome: executed.outcome }
                }
                Err(err) => {
                    tracing::debug!("{err:?}");
                    TransferEvent::Failed {
                        id,
                        message: Message::with_cause(
                            i18n::text_with("transfer.job_failed", &[("name", &display_name)]),
                            &err,
                        ),
                    }
                }
            };
            send(&internal, event);
        });
    }

    fn batch_and_destination_name(&self, cx: &Context<'_>, id: u64) -> Option<(u64, String)> {
        let job = self.transfers.get(id)?;
        let batch_id = job.batch_id?;
        let connection = match job.direction {
            Direction::Upload => Self::session_name(cx, job.session_id),
            Direction::Download => i18n::text("place.this_computer"),
        };
        Some((batch_id, connection))
    }

    pub fn handle_transfer_event(&mut self, cx: &Context<'_>, event: TransferEvent) {
        match event {
            TransferEvent::PublishDue => self.publish_due(cx),
            TransferEvent::SyncDeleted(deleted) => self.sync_deleted(cx, deleted),
            TransferEvent::Progress { id, transferred } => {
                if let Some(mut job) = self.transfers.get_mut(id) {
                    job.transferred_bytes = transferred;
                }
            }
            TransferEvent::Finished { id, outcome } => {
                cx.tasks().forget(Scope::Transfer(id));
                if outcome == TransferOutcome::Cancelled && self.requeue_stopped(cx, id) {
                    return;
                }
                if outcome == TransferOutcome::Completed && self.removes_source(id) {
                    self.work.pause_stops.remove(&id);
                    return self.remove_moved_source(cx, id);
                }
                self.work.pause_stops.remove(&id);
                if let Some(mut job) = self.transfers.get_mut(id) {
                    job.status = match outcome {
                        TransferOutcome::Completed => JobStatus::Completed,
                        TransferOutcome::Cancelled => JobStatus::Cancelled,
                    };
                    job.paused = false;
                }
                self.refresh_transfer_destination(cx, id);
                self.fill_transfer_slots(cx);
                self.finish_move_batch_of(cx, id);
                self.announce_batch_failures(cx, id);
            }
            TransferEvent::SourceRemoved { id } => self.source_removed(cx, id),
            TransferEvent::SourceRemovalFailed { id, message } => self.source_removal_failed(cx, id, message),
            TransferEvent::SourceRemovalCancelled { id } => self.source_removal_cancelled(cx, id),
            TransferEvent::MovedFoldersRemoved { session_id, direction, removed } => {
                if removed > 0 {
                    self.refresh_source(cx, session_id, direction);
                }
            }
            TransferEvent::Failed { id, message } => {
                let cancelled = cx.tasks().take_cancelled(Scope::Transfer(id));
                if cancelled && self.requeue_stopped(cx, id) {
                    tracing::debug!("{message}");
                    return;
                }
                self.work.pause_stops.remove(&id);
                let known = self.transfers.get(id).is_some();
                if cancelled && let Some(mut job) = self.transfers.get_mut(id) {
                    job.status = JobStatus::Cancelled;
                    job.paused = false;
                }
                let retried = !cancelled && self.transfers.fail_or_retry(id, message.clone());
                if !retried {
                    let summarised_by_batch = known && self.reports_with_its_batch(id);
                    if !cancelled && !summarised_by_batch {
                        if known {
                            cx.announce(Severity::Error, message);
                        } else {
                            cx.report(Severity::Error, message);
                        }
                    }
                    self.refresh_transfer_destination(cx, id);
                }
                self.fill_transfer_slots(cx);
                if !retried {
                    self.finish_move_batch_of(cx, id);
                }
                self.announce_batch_failures(cx, id);
            }
            TransferEvent::PlanReady { batch_id, session_id, direction, plan } => {
                self.clear_planning(cx, batch_id);

                if !Self::has_session(cx, session_id) {
                    cx.report(
                        Severity::Error,
                        i18n::text(&format!("transfer.disconnected.{}", self.verb_of(batch_id))),
                    );
                    self.forget_batch(batch_id);
                    return;
                }

                self.review_or_apply_plan(cx, batch_id, session_id, direction, plan);
            }
            TransferEvent::PlanFailed { batch_id, message } => {
                let scan = self
                    .work
                    .planning
                    .iter()
                    .find(|scan| scan.batch_id == batch_id)
                    .map(|scan| (scan.session_id, scan.direction, scan.display_name.clone()));
                self.clear_planning(cx, batch_id);
                self.forget_batch(batch_id);
                match scan {
                    Some((session_id, direction, label)) => {
                        self.record_failed_scan(cx, session_id, direction, label, &message);
                        cx.announce(Severity::Error, message);
                    }
                    None => cx.report(Severity::Error, message),
                }
            }
            TransferEvent::SyncPlanReady { batch_id, plan } => self.sync_plan_ready(cx, batch_id, plan),
            TransferEvent::SyncCancelled { batch_id } => self.sync_cancelled(cx, batch_id),
            TransferEvent::SyncFailed { batch_id, message } => self.sync_failed(cx, batch_id, message),
            TransferEvent::SyncFoldersReady { batch_id, session_id, direction, plan } => {
                self.sync_folders_ready(cx, batch_id, session_id, direction, plan)
            }
            TransferEvent::TimesNotKept { id } => {
                let Some((batch_id, connection)) = self.batch_and_destination_name(cx, id) else {
                    return;
                };
                if self.transfers.flag_unkept_times(batch_id) {
                    cx.report(
                        Severity::Warning,
                        format!(
                            "Couldn't keep the modification times on {connection}; the next sync will list these files again"
                        ),
                    );
                }
            }
            TransferEvent::PermissionsNotKept { id } => {
                let Some((batch_id, connection)) = self.batch_and_destination_name(cx, id) else {
                    return;
                };
                if self.transfers.flag_unkept_permissions(batch_id) {
                    cx.report(
                        Severity::Warning,
                        i18n::text_with("transfer.permissions_not_kept", &[("place", &connection)]),
                    );
                }
            }
            TransferEvent::PartialsRemoved { session_id } => {
                self.refresh_destination(cx, session_id, Direction::Upload)
            }
            TransferEvent::PlanCancelled { batch_id, session_id, direction } => {
                self.clear_planning(cx, batch_id);
                let verb = self.verb_of(batch_id);
                self.forget_batch(batch_id);
                if Self::has_session(cx, session_id) {
                    cx.info(i18n::text(&format!("transfer.cancelled.{verb}")));
                }
                self.refresh_destination(cx, session_id, direction);
            }
        }
    }

    pub fn review_or_apply_plan(
        &mut self, cx: &Context<'_>, batch_id: u64, session_id: u64, direction: Direction, plan: DirectoryPlan,
    ) {
        let conflicts = crate::conflicts::conflict_indices(&plan);
        if conflicts.is_empty() {
            self.apply_plan_ready(cx, batch_id, session_id, direction, plan, &[], false);
            return;
        }
        let automatic: Option<Vec<Resolution>> =
            conflicts.iter().map(|index| self.work.on_conflict.resolution_for(&plan.files[*index])).collect();
        if let Some(answers) = automatic {
            self.apply_plan_ready(cx, batch_id, session_id, direction, plan, &answers, false);
            return;
        }
        let files: Vec<ConflictInfo> = conflicts.iter().map(|index| ConflictInfo::from(&plan.files[*index])).collect();
        self.work.reviews.push_back(ConflictReview { batch_id, session_id, direction, plan });
        cx.emit(ID, Output::ConflictsFound { batch_id, files });
    }

    pub fn resolve_conflicts(&mut self, cx: &Context<'_>, batch_id: u64, answers: Option<Vec<Resolution>>) {
        let Some(index) = self.work.reviews.iter().position(|review| review.batch_id == batch_id) else {
            return;
        };
        let Some(review) = self.work.reviews.remove(index) else {
            return;
        };
        match answers {
            Some(answers) => self.apply_plan_ready(
                cx,
                review.batch_id,
                review.session_id,
                review.direction,
                review.plan,
                &answers,
                false,
            ),
            None => {
                let verb = self.verb_of(review.batch_id);
                self.forget_batch(review.batch_id);
                cx.info(i18n::text(&format!("transfer.cancelled.{verb}")));
                self.refresh_destination(cx, review.session_id, review.direction);
            }
        }
    }

    pub fn drop_conflict_reviews(&mut self, cx: &Context<'_>, should_drop: impl Fn(&ConflictReview) -> bool) -> usize {
        let dropped: Vec<u64> =
            self.work.reviews.iter().filter(|review| should_drop(review)).map(|review| review.batch_id).collect();
        self.work.reviews.retain(|review| !should_drop(review));
        for batch_id in &dropped {
            self.forget_batch(*batch_id);
        }
        if !dropped.is_empty() {
            cx.emit(ID, Output::ConflictsWithdrawn { batch_ids: dropped.clone() });
        }
        dropped.len()
    }

    fn destination_can_set_modified(&self, cx: &Context<'_>, session_id: u64, direction: Direction) -> bool {
        match direction {
            Direction::Upload => Self::file_system(cx, session_id).is_some_and(|fs| fs.can_set_modified()),
            Direction::Download => self.host.local_fs.can_set_modified(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply_plan_ready(
        &mut self, cx: &Context<'_>, batch_id: u64, session_id: u64, direction: Direction, mut plan: DirectoryPlan,
        answers: &[Resolution], preserve_times: bool,
    ) {
        let skipped_symlinks = plan.skipped_symlinks;
        let renamed = std::mem::take(&mut plan.renamed);
        let keeps_times = preserve_times || self.destination_can_set_modified(cx, session_id, direction);
        let moving = self.work.moves.contains_key(&batch_id);
        let only_name = match plan.files.as_slice() {
            [only] => Some(only.display_name.clone()),
            _ => None,
        };
        let resolved = crate::conflicts::resolve(plan, answers);
        if let (Some(before), [only]) = (only_name, resolved.files.as_slice()) {
            self.transfers.rename_batch(batch_id, &before, &only.display_name);
        }
        let (files, kept_originals) = if moving {
            self.vet_move(cx, session_id, resolved.files)
        } else {
            (resolved.files, std::collections::HashSet::new())
        };
        if files.is_empty() {
            self.refresh_destination(cx, session_id, direction);
            if moving {
                self.finish_move_batch(cx, batch_id);
            }
        }

        for file in files {
            let resume = file.resume;
            let removes_source = moving && !kept_originals.contains(&file.destination);
            let keep_modified = if keeps_times { file.source_modified } else { None };
            let (local_path, remote_path) = match direction {
                Direction::Upload => (file.source, file.destination),
                Direction::Download => (file.destination, file.source),
            };
            let id = self.transfers.enqueue(
                session_id,
                direction,
                local_path,
                remote_path.to_string_lossy().into_owned(),
                file.display_name,
                file.size,
                Some(batch_id),
            );
            if resume && let Some(mut job) = self.transfers.get_mut(id) {
                job.resume = true;
            }
            if removes_source && let Some(mut job) = self.transfers.get_mut(id) {
                job.remove_source = true;
            }
            if keep_modified.is_some()
                && let Some(mut job) = self.transfers.get_mut(id)
            {
                job.modified = keep_modified;
            }
        }
        if skipped_symlinks > 0 {
            cx.report(Severity::Warning, i18n::plural("transfer.skipped_symlinks", skipped_symlinks));
        }
        if !renamed.is_empty() {
            cx.report(Severity::Warning, crate::names::renamed_notice(&renamed));
        }
        if resolved.skipped > 0 {
            cx.info(i18n::plural("transfer.skipped_existing", resolved.skipped));
        }
        if resolved.skipped_partials > 0 {
            cx.info(i18n::plural("transfer.skipped_partial", resolved.skipped_partials));
        }
        if resolved.blocked_by_folder > 0 {
            cx.report(Severity::Warning, i18n::plural("transfer.skipped_blocked", resolved.blocked_by_folder));
        }
        self.forget_batch(batch_id);
        self.fill_transfer_slots(cx);
    }

    pub fn clear_planning(&mut self, cx: &Context<'_>, batch_id: u64) {
        self.work.planning.retain(|scan| scan.batch_id != batch_id);
        cx.tasks().forget(Scope::Planning(batch_id));
    }

    pub fn refresh_transfer_destination(&mut self, cx: &Context<'_>, id: u64) {
        let Some(job) = self.transfers.get(id) else {
            return;
        };
        let session_id = job.session_id;
        let direction = job.direction;

        if self.transfers.has_pending(session_id, direction) {
            return;
        }

        self.refresh_destination(cx, session_id, direction);
    }

    pub fn refresh_destination(&self, cx: &Context<'_>, session_id: u64, direction: Direction) {
        session::refresh_destination(cx, session_id, direction);
    }

    pub fn cancel_all_copies(&mut self, cx: &Context<'_>) {
        self.drop_conflict_reviews(cx, |_| true);
        self.drop_sync_plans(cx, |_| true);
        self.cancel_all_work(cx);
        let mut cancelled_destinations: Vec<(u64, Direction)> = Vec::new();
        for job in self.transfers.queued_jobs() {
            let destination = (job.session_id, job.direction);
            if !cancelled_destinations.contains(&destination) {
                cancelled_destinations.push(destination);
            }
        }
        self.transfers.cancel_all_queued();
        self.refresh_destinations_without_pending(cx, &cancelled_destinations);
        self.finish_all_move_batches(cx);
    }

    pub fn cancel_all_work(&mut self, cx: &Context<'_>) {
        let scans: Vec<u64> = self.work.planning.iter().map(|scan| scan.batch_id).collect();
        for batch_id in scans {
            cx.tasks().cancel(Scope::Planning(batch_id));
        }
        let running: Vec<u64> = self.transfers.active_jobs().map(|job| job.id).collect();
        self.work.pause_stops.clear();
        for id in running {
            cx.tasks().cancel(Scope::Transfer(id));
        }
    }

    fn refresh_destinations_without_pending(&mut self, cx: &Context<'_>, destinations: &[(u64, Direction)]) {
        for &(session_id, direction) in destinations {
            if !self.transfers.has_pending(session_id, direction) {
                self.refresh_destination(cx, session_id, direction);
            }
        }
    }

    pub fn cancel_session_transfers(&mut self, cx: &Context<'_>, session_id: u64) -> usize {
        let scans: Vec<u64> =
            self.work.planning.iter().filter(|scan| scan.session_id == session_id).map(|scan| scan.batch_id).collect();
        for batch_id in &scans {
            cx.tasks().cancel(Scope::Planning(*batch_id));
        }
        let active_ids = self.transfers.active_ids_for_session(session_id);
        for id in &active_ids {
            self.work.pause_stops.remove(id);
            cx.tasks().cancel(Scope::Transfer(*id));
        }
        scans.len() + active_ids.len()
    }

    pub fn cancel_row(&mut self, cx: &Context<'_>, kind: RowKind) {
        if let RowKind::Scan(batch_id) = kind {
            if self.work.planning.iter().any(|scan| scan.batch_id == batch_id) {
                cx.tasks().cancel(Scope::Planning(batch_id));
            }
            self.drop_conflict_reviews(cx, |review| review.batch_id == batch_id);
            return;
        }
        let ids: Vec<u64> = self.transfers.jobs_of(kind).iter().map(|job| job.id).collect();
        let mut cancelled_destinations: Vec<(u64, Direction)> = Vec::new();
        for id in &ids {
            let Some(mut job) = self.transfers.get_mut(*id) else {
                continue;
            };
            match job.status {
                JobStatus::Queued => {
                    job.status = JobStatus::Cancelled;
                    job.paused = false;
                    let destination = (job.session_id, job.direction);
                    if !cancelled_destinations.contains(&destination) {
                        cancelled_destinations.push(destination);
                    }
                }
                JobStatus::InProgress => {
                    self.work.pause_stops.remove(id);
                    cx.tasks().cancel(Scope::Transfer(*id));
                }
                _ => {}
            }
        }
        self.refresh_destinations_without_pending(cx, &cancelled_destinations);
        if let RowKind::Batch(batch_id) = kind {
            self.finish_move_batch(cx, batch_id);
        }
    }

    fn batch_row_of(&self, id: u64) -> Option<QueueRow> {
        let batch_id = self.transfers.get(id)?.batch_id?;
        self.transfers.row(RowKind::Batch(batch_id))
    }

    fn reports_with_its_batch(&self, id: u64) -> bool {
        self.batch_row_of(id).is_some_and(|row| row.files_total > 1)
    }

    fn announce_batch_failures(&mut self, cx: &Context<'_>, id: u64) {
        let Some(row) = self.batch_row_of(id).filter(|row| row.files_total > 1 && row.is_finished()) else {
            return;
        };
        let failed =
            self.transfers.jobs_of(row.kind).iter().filter(|job| matches!(job.status, JobStatus::Failed(_))).count();
        let Some(failure) = row.failure.filter(|_| failed > 0) else {
            return;
        };
        let RowKind::Batch(batch_id) = row.kind else {
            return;
        };
        let cause = failure
            .message
            .cause()
            .map(|cause| cause.rsplit('\n').next().unwrap_or(cause))
            .unwrap_or_else(|| failure.message.summary());
        cx.announce(
            Severity::Error,
            i18n::text_with(
                &format!("transfer.batch_failed.{}", self.verb_of(batch_id)),
                &[
                    ("label", &row.label),
                    ("failed", &failed.to_string()),
                    ("total", &row.files_total.to_string()),
                    ("cause", cause),
                ],
            ),
        );
    }

    pub fn retry_row(&mut self, cx: &Context<'_>, kind: RowKind) {
        let retryable: Vec<(u64, u64, Option<u64>)> = self
            .transfers
            .jobs_of(kind)
            .iter()
            .filter(|job| matches!(job.status, JobStatus::Failed(_) | JobStatus::Cancelled))
            .map(|job| (job.id, job.session_id, job.batch_id))
            .collect();
        let mut ready: Vec<u64> = Vec::new();
        let mut reconnect: Vec<String> = Vec::new();
        for (id, session_id, batch_id) in retryable {
            match session::usable_session(cx, session_id) {
                Some(target) => {
                    if target != session_id {
                        self.transfers.rebind_session(id, target);
                        if let Some(moving) = batch_id.and_then(|batch_id| self.work.moves.get_mut(&batch_id)) {
                            moving.session_id = target;
                        }
                    }
                    ready.push(id);
                }
                None => {
                    let name = Self::session_name(cx, session_id);
                    if !reconnect.contains(&name) {
                        reconnect.push(name);
                    }
                }
            }
        }
        for name in reconnect {
            cx.report(Severity::Warning, i18n::text_with("transfer.retry_reconnect", &[("name", &name)]));
        }
        if self.transfers.retry_jobs(&ready) > 0 {
            self.fill_transfer_slots(cx);
        }
    }

    pub fn clear_finished_rows(&mut self, cx: &Context<'_>) {
        let finished_ids: Vec<u64> = self
            .transfers
            .rows()
            .into_iter()
            .filter(QueueRow::is_finished)
            .flat_map(|row| self.transfers.jobs_of(row.kind).into_iter().map(|job| job.id).collect::<Vec<_>>())
            .collect();

        let interrupted: Vec<TransferJob> = finished_ids
            .iter()
            .filter_map(|id| self.transfers.get(*id))
            .filter(|job| matches!(job.status, JobStatus::Cancelled | JobStatus::Failed(_)))
            .cloned()
            .collect();
        let protected = self.destinations_still_in_use();
        self.transfers.remove_jobs(&finished_ids);
        self.forget_cleared_moves();
        let unused: Vec<TransferJob> =
            interrupted.into_iter().filter(|job| !protected.contains(&job.part_destination())).collect();
        self.remove_partials(cx, unused);
    }

    fn destinations_still_in_use(&self) -> HashSet<Destination> {
        let mut protected: HashSet<Destination> = self.transfers.jobs().map(TransferJob::destination).collect();
        protected.extend(
            self.transfers
                .jobs()
                .filter(|job| matches!(job.status, JobStatus::Queued | JobStatus::InProgress))
                .map(TransferJob::part_destination),
        );
        protected
    }

    fn remove_partials(&mut self, cx: &Context<'_>, interrupted: Vec<TransferJob>) {
        let mut removed_local = false;
        let mut remote_parts: HashMap<u64, Vec<String>> = HashMap::new();
        for job in interrupted {
            match job.direction {
                Direction::Download => {
                    let part = job.local_path.with_suffix(PART_SUFFIX);
                    removed_local |= std::fs::remove_file(porthmos_lfs::to_os_path(&part)).is_ok();
                }
                Direction::Upload => {
                    if let Some(session_id) = session::usable_session(cx, job.session_id) {
                        remote_parts.entry(session_id).or_default().push(format!("{}{PART_SUFFIX}", job.remote_path));
                    }
                }
            }
        }
        if removed_local {
            cx.location_changed(Location::Local);
        }
        for (session_id, parts) in remote_parts {
            let Some(fs) = Self::file_system(cx, session_id) else {
                continue;
            };
            let internal = cx.outbox();
            cx.tasks().spawn("remove-partials", Scope::Background, move |_| async move {
                for part in parts {
                    let _ = fs.remove_file(&VfsPath::new(&part)).await;
                }
                send(&internal, TransferEvent::PartialsRemoved { session_id });
            });
        }
    }
}

#[cfg(test)]
mod tests;
