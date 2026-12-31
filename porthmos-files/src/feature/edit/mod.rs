use porthmos_copy::times::unix_seconds;
use porthmos_i18n as i18n;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use chrono::DateTime;
use porthmos_copy::{self as copy, TransferOutcome};
use porthmos_kernel::{Context, Envelope, Location, Message, Severity, tasks::Scope};
use porthmos_lfs::{checked_os_path, from_os_path};
use porthmos_storage::persist::{create_private_dir, restrict_to_owner};
use porthmos_vfs::{Environment, ErrorKind, FileSystem, ProtocolError, VfsPath};
use tokio::io::AsyncWriteExt;

use super::{Files, FilesEvents, ID, Internal, Output};
use crate::{
    diff::DiffOutcome,
    edit::{
        EditChoice, EditQuestionKind, EditSettings, EditorCommand, EditorExit, MAX_EDIT_BYTES, conflict_copy_name,
        hash_file, printable, resolve_editor,
    },
};

mod diff;

#[derive(Clone)]
pub(super) struct TempCopy {
    dir: PathBuf,
    file: PathBuf,
}

#[derive(Clone, Copy)]
pub(super) struct Baseline {
    size: u64,
    modified: Option<u64>,
    hash: u64,
}

pub(super) struct EditSession {
    location: Location,
    remote_path: VfsPath,
    name: String,
    editor: EditorCommand,
    temp: Option<TempCopy>,
    baseline: Option<Baseline>,
    pending: Option<EditQuestionKind>,
    awaiting_editor: bool,
    saving: bool,
    diffing: bool,
    diff_cancel: Option<Arc<AtomicBool>>,
}

impl EditSession {
    fn stop_diff(&self) {
        if let Some(cancel) = &self.diff_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

pub(super) enum Prepared {
    Ready { temp: TempCopy, baseline: Baseline },
    Cancelled,
    Failed(String),
}

pub(super) enum EditEvent {
    Prepared { edit_id: u64, result: Prepared },
    Inspected { edit_id: u64, result: Result<bool, String>, aborted: Option<i32> },
    Conflict { edit_id: u64 },
    Diffed { edit_id: u64, result: Result<DiffOutcome, Message> },
    Uploaded { edit_id: u64, result: Result<String, String> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UploadMode {
    Checked,
    Forced,
    Copy,
}

/// What editing is built from.
pub struct EditSetup {
    pub settings: EditSettings,
    pub env: Environment,
    pub dir: PathBuf,
    pub clock: fn() -> DateTime<chrono::Utc>,
    pub local_offset: fn() -> chrono::FixedOffset,
}

pub(super) struct EditState {
    sessions: HashMap<u64, EditSession>,
    next_id: u64,
    settings: EditSettings,
    busy: bool,
    env: Environment,
    /// Where the temporary copies of server files are made.
    dir: PathBuf,
    clock: fn() -> DateTime<chrono::Utc>,
    local_offset: fn() -> chrono::FixedOffset,
}

impl EditState {
    pub(super) fn new(setup: EditSetup) -> Self {
        let EditSetup { settings, env, dir, clock, local_offset } = setup;
        Self { sessions: HashMap::new(), next_id: 0, settings, busy: false, env, dir, clock, local_offset }
    }
}

fn editor_failure(message: &str) -> String {
    i18n::text_with("edit.editor_failed", &[("cause", message)])
}

fn failure_text(context: String, err: &dyn std::fmt::Display) -> String {
    Message::with_cause(context, err).to_string()
}

/// Whether the message is how an upload ended, which the engine applies even while it shuts down.
pub fn is_upload_result(envelope: &Envelope) -> bool {
    matches!(envelope.payload::<Internal>(), Some(Internal::Edit(EditEvent::Uploaded { .. })))
}

fn remove_dir(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

async fn prepare(
    fs: Arc<dyn FileSystem>, local: Arc<dyn FileSystem>, remote: VfsPath, dir: PathBuf, name: String,
    cancel: Arc<AtomicBool>,
) -> Prepared {
    let shown = printable(&name);
    let failed = |err: &dyn std::fmt::Display| {
        Prepared::Failed(failure_text(i18n::text_with("edit.failed", &[("name", &shown)]), err))
    };
    let before = match fs.stat(&remote).await {
        Ok(metadata) => metadata,
        Err(err) => return failed(&err),
    };
    if before.is_dir() {
        return Prepared::Failed(i18n::text("edit.is_folder"));
    }
    if before.size > MAX_EDIT_BYTES {
        return Prepared::Failed(i18n::text_with("edit.too_large", &[("name", &shown)]));
    }
    if let Err(err) = create_private_dir(&dir) {
        return Prepared::Failed(i18n::text_with("edit.temp_dir_failed", &[("cause", &err.to_string())]));
    }
    let file = dir.join(local.name_rules().sanitize(&name));
    match copy::run(fs.as_ref(), &remote, local.as_ref(), &from_os_path(&file), &cancel, false, |_| {}).await {
        Ok(TransferOutcome::Completed) => {}
        Ok(TransferOutcome::Cancelled) => {
            remove_dir(&dir);
            return Prepared::Cancelled;
        }
        Err(err) => {
            remove_dir(&dir);
            return failed(&err);
        }
    }
    if let Err(err) = restrict_to_owner(&file, 0o600) {
        remove_dir(&dir);
        return failed(&err);
    }
    let hash_path = file.clone();
    let hash = match tokio::task::spawn_blocking(move || hash_file(&hash_path)).await {
        Ok(Ok(hash)) => hash,
        Ok(Err(err)) => {
            remove_dir(&dir);
            return failed(&err);
        }
        Err(err) => {
            remove_dir(&dir);
            return failed(&err);
        }
    };
    Prepared::Ready {
        temp: TempCopy { dir, file },
        baseline: Baseline { size: before.size, modified: unix_seconds(before.modified), hash },
    }
}

async fn write_in_place(
    remote: &dyn FileSystem, local: &dyn FileSystem, file: &Path, target: &VfsPath,
) -> Result<(), ProtocolError> {
    let file = from_os_path(file);
    let size = local.stat(&file).await?.size;
    let mut reader = local.open_read(&file, 0).await?;
    let mut writer = remote.open_write_sized(target, 0, size).await?;
    tokio::io::copy(&mut reader, &mut writer.stream).await?;
    writer.stream.shutdown().await?;
    Ok(())
}

struct UploadJob {
    edit_id: u64,
    remote: VfsPath,
    file: PathBuf,
    baseline: Baseline,
    name: String,
    mode: UploadMode,
    at: DateTime<chrono::FixedOffset>,
}

async fn upload(job: UploadJob, fs: Arc<dyn FileSystem>, local: Arc<dyn FileSystem>) -> EditEvent {
    let UploadJob { edit_id, remote, file, baseline, name, mode, at } = job;
    let failed = |err: &dyn std::fmt::Display| EditEvent::Uploaded {
        edit_id,
        result: Err(failure_text(i18n::text_with("edit.upload_failed", &[("name", &printable(&name))]), err)),
    };
    if mode == UploadMode::Checked {
        let changed = match fs.stat(&remote).await {
            Ok(metadata) => metadata.size != baseline.size || unix_seconds(metadata.modified) != baseline.modified,
            Err(err) if err.kind() == ErrorKind::NotFound => true,
            Err(err) => return failed(&err),
        };
        if changed {
            return EditEvent::Conflict { edit_id };
        }
    }
    let target = match mode {
        UploadMode::Copy => remote.with_file_name(&conflict_copy_name(&name, at)),
        UploadMode::Checked | UploadMode::Forced => remote,
    };
    if mode == UploadMode::Copy && fs.stat(&target).await.is_ok() {
        return failed(&i18n::text_with("edit.already_exists", &[("name", &target.to_string())]));
    }
    match write_in_place(fs.as_ref(), local.as_ref(), &file, &target).await {
        Ok(()) => EditEvent::Uploaded {
            edit_id,
            result: Ok(target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()),
        },
        Err(err) => failed(&err),
    }
}

impl<E: FilesEvents> Files<E> {
    pub fn edit_file(&mut self, cx: &Context<'_>, location: Location, path: VfsPath) {
        let editor = match resolve_editor(self.edit.settings.editor.as_deref(), &self.edit.env) {
            Ok(editor) => editor,
            Err(message) => {
                cx.report(Severity::Error, editor_failure(&message));
                return;
            }
        };
        match location {
            Location::Local => self.edit_local_file(cx, path, editor),
            Location::Session(session_id) => self.edit_remote_file(cx, session_id, path, editor),
        }
    }

    fn new_edit_session(&mut self, location: Location, path: VfsPath, editor: EditorCommand) -> u64 {
        let edit_id = self.edit.next_id;
        self.edit.next_id += 1;
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        self.edit.sessions.insert(
            edit_id,
            EditSession {
                location,
                remote_path: path,
                name,
                editor,
                temp: None,
                baseline: None,
                pending: None,
                awaiting_editor: false,
                saving: false,
                diffing: false,
                diff_cancel: None,
            },
        );
        edit_id
    }

    fn edit_local_file(&mut self, cx: &Context<'_>, path: VfsPath, editor: EditorCommand) {
        let os_path = match checked_os_path(&path) {
            Ok(os_path) => os_path,
            Err(err) => {
                cx.report(Severity::Error, err.to_string());
                return;
            }
        };
        if os_path.is_dir() {
            cx.report(Severity::Warning, i18n::text("edit.is_folder"));
            return;
        }
        let edit_id = self.new_edit_session(Location::Local, path.clone(), editor.clone());
        if let Some(session) = self.edit.sessions.get_mut(&edit_id) {
            session.awaiting_editor = true;
        }
        self.emit(Output::EditReady { edit_id, file: os_path, editor });
    }

    fn edit_remote_file(&mut self, cx: &Context<'_>, session_id: u64, path: VfsPath, editor: EditorCommand) {
        let Some(fs) = self.fs_for(cx, Location::Session(session_id)) else {
            cx.report(Severity::Error, i18n::text("edit.session_gone"));
            return;
        };
        let edit_id = self.new_edit_session(Location::Session(session_id), path.clone(), editor);
        let name = self.edit.sessions[&edit_id].name.clone();
        let dir = self.edit.dir.join(format!("{}-{edit_id}", (self.edit.clock)().timestamp_millis()));
        let local = self.local_fs.clone();
        let internal = cx.outbox();
        cx.info(i18n::text_with("edit.downloading", &[("name", &printable(&name))]));
        cx.tasks().spawn("edit-download", Scope::Edit(edit_id), move |cancel| async move {
            let result = prepare(fs, local, path, dir, name, cancel).await;
            internal(Envelope::new(ID, Internal::Edit(EditEvent::Prepared { edit_id, result })));
        });
    }

    pub fn cancel_edit_downloads(&mut self, cx: &Context<'_>) {
        let ids: Vec<u64> = self.edit.sessions.keys().copied().collect();
        for id in ids {
            cx.tasks().cancel(Scope::Edit(id));
        }
    }

    fn drop_edit(&mut self, cx: &Context<'_>, edit_id: u64) {
        cx.tasks().forget(Scope::Edit(edit_id));
        if let Some(session) = self.edit.sessions.remove(&edit_id) {
            session.stop_diff();
            if let Some(temp) = session.temp {
                remove_dir(&temp.dir);
            }
        }
    }

    pub(super) fn handle_edit_event(&mut self, cx: &Context<'_>, event: EditEvent) {
        match event {
            EditEvent::Prepared { edit_id, result } => self.finish_prepare(cx, edit_id, result),
            EditEvent::Inspected { edit_id, result, aborted } => self.finish_inspect(cx, edit_id, result, aborted),
            EditEvent::Conflict { edit_id } => self.ask_edit(edit_id, EditQuestionKind::Conflict),
            EditEvent::Diffed { edit_id, result } => self.finish_diff(edit_id, result),
            EditEvent::Uploaded { edit_id, result } => self.finish_upload(cx, edit_id, result),
        }
    }

    fn finish_prepare(&mut self, cx: &Context<'_>, edit_id: u64, result: Prepared) {
        match result {
            Prepared::Ready { temp, baseline } => {
                if !self.edit.sessions.contains_key(&edit_id) {
                    remove_dir(&temp.dir);
                    return;
                }
                if cx.tasks().take_cancelled(Scope::Edit(edit_id)) {
                    self.edit.sessions.remove(&edit_id);
                    remove_dir(&temp.dir);
                    cx.info(i18n::text("edit.cancelled"));
                    return;
                }
                let Some(session) = self.edit.sessions.get_mut(&edit_id) else {
                    return;
                };
                session.baseline = Some(baseline);
                session.awaiting_editor = true;
                let editor = session.editor.clone();
                let file = temp.file.clone();
                session.temp = Some(temp);
                self.emit(Output::EditReady { edit_id, file, editor });
            }
            Prepared::Cancelled => {
                cx.tasks().forget(Scope::Edit(edit_id));
                self.edit.sessions.remove(&edit_id);
                cx.info(i18n::text("edit.cancelled"));
            }
            Prepared::Failed(message) => {
                cx.tasks().forget(Scope::Edit(edit_id));
                self.edit.sessions.remove(&edit_id);
                cx.report(Severity::Error, message);
            }
        }
    }

    pub fn finish_edit(&mut self, cx: &Context<'_>, edit_id: u64, exit: EditorExit) {
        let Some(session) = self.edit.sessions.get_mut(&edit_id) else {
            return;
        };
        if !session.awaiting_editor {
            return;
        }
        session.awaiting_editor = false;
        let location = session.location;
        match (location, exit) {
            (_, EditorExit::LaunchFailed(message)) => {
                self.drop_edit(cx, edit_id);
                cx.report(Severity::Error, editor_failure(&message));
            }
            (Location::Local, EditorExit::Status(code)) => {
                self.drop_edit(cx, edit_id);
                cx.report(Severity::Warning, i18n::text_with("edit.editor_status", &[("code", &code.to_string())]));
                cx.location_changed(Location::Local);
            }
            (Location::Local, EditorExit::Success) => {
                self.drop_edit(cx, edit_id);
                cx.location_changed(Location::Local);
            }
            (Location::Session(_), EditorExit::Status(code)) => self.inspect_edit(cx, edit_id, Some(code)),
            (Location::Session(_), EditorExit::Success) => self.inspect_edit(cx, edit_id, None),
        }
    }

    fn inspect_edit(&mut self, cx: &Context<'_>, edit_id: u64, aborted: Option<i32>) {
        let Some(session) = self.edit.sessions.get_mut(&edit_id) else {
            return;
        };
        session.saving = true;
        let (Some(temp), Some(baseline)) = (session.temp.clone(), session.baseline) else {
            self.drop_edit(cx, edit_id);
            cx.report(Severity::Error, i18n::text("edit.temp_missing"));
            return;
        };
        let internal = cx.outbox();
        cx.tasks().spawn("edit-inspect", Scope::Edit(edit_id), move |_| async move {
            let file = temp.file.clone();
            let result = match tokio::task::spawn_blocking(move || hash_file(&file)).await {
                Ok(Ok(hash)) => Ok(hash != baseline.hash),
                Ok(Err(err)) => Err(err.to_string()),
                Err(err) => Err(err.to_string()),
            };
            internal(Envelope::new(ID, Internal::Edit(EditEvent::Inspected { edit_id, result, aborted })));
        });
    }

    fn finish_inspect(&mut self, cx: &Context<'_>, edit_id: u64, result: Result<bool, String>, aborted: Option<i32>) {
        let Some(session) = self.edit.sessions.get(&edit_id) else {
            return;
        };
        let name = printable(&session.name);
        match (result, aborted) {
            (Err(message), _) => self.keep_edit(
                cx,
                edit_id,
                Severity::Error,
                &i18n::text_with("edit.read_failed", &[("name", &name), ("cause", &message)]),
            ),
            (Ok(false), None) => {
                self.drop_edit(cx, edit_id);
                cx.info(i18n::text_with("edit.no_changes", &[("name", &name)]));
            }
            (Ok(false), Some(code)) => {
                self.drop_edit(cx, edit_id);
                cx.report(Severity::Warning, i18n::text_with("edit.not_uploaded", &[("code", &code.to_string())]));
            }
            (Ok(true), Some(code)) => self.keep_edit(
                cx,
                edit_id,
                Severity::Warning,
                &i18n::text_with("edit.not_uploaded", &[("code", &code.to_string())]),
            ),
            (Ok(true), None) if self.edit.settings.auto_upload => self.start_upload(cx, edit_id, UploadMode::Checked),
            (Ok(true), None) => self.ask_edit(edit_id, EditQuestionKind::Upload),
        }
    }

    /// Whether one of the edit tasks that panicked was taken over.
    pub(super) fn edit_task_panicked(&mut self, cx: &Context<'_>, name: &'static str, scope: Scope) -> bool {
        match scope {
            Scope::Edit(edit_id) if self.edit.sessions.contains_key(&edit_id) => {
                self.keep_edit(cx, edit_id, Severity::Error, &i18n::text_with("engine.task_failed", &[("name", name)]));
                true
            }
            _ => false,
        }
    }

    fn keep_edit(&mut self, cx: &Context<'_>, edit_id: u64, severity: Severity, reason: &str) {
        cx.tasks().forget(Scope::Edit(edit_id));
        let Some(session) = self.edit.sessions.remove(&edit_id) else {
            return;
        };
        session.stop_diff();
        let reason = printable(&reason.replace('\n', " "));
        match session.temp {
            Some(temp) => cx.report(
                severity,
                i18n::text_with(
                    "edit.changes_kept",
                    &[("reason", &reason), ("path", &printable(&temp.file.display().to_string()))],
                ),
            ),
            None => cx.report(severity, reason),
        }
    }

    pub(super) fn publish_edit_busy(&mut self) {
        let busy = self.edit.sessions.values().any(|session| session.saving);
        if busy != self.edit.busy {
            self.edit.busy = busy;
            self.emit(Output::EditsBusy(busy));
        }
    }

    fn ask_edit(&mut self, edit_id: u64, kind: EditQuestionKind) {
        let Some(session) = self.edit.sessions.get_mut(&edit_id) else {
            return;
        };
        session.pending = Some(kind);
        session.saving = false;
        let name = session.name.clone();
        self.emit(Output::EditQuestion { edit_id, name, kind });
    }

    pub fn resolve_edit(&mut self, cx: &Context<'_>, edit_id: u64, choice: EditChoice) {
        let Some(kind) = self.edit.sessions.get_mut(&edit_id).and_then(|session| {
            session.diffing = false;
            session.stop_diff();
            session.pending.take()
        }) else {
            return;
        };
        match (kind, choice) {
            (EditQuestionKind::Upload, EditChoice::Upload) => self.start_upload(cx, edit_id, UploadMode::Checked),
            (EditQuestionKind::Conflict, EditChoice::Upload) => self.start_upload(cx, edit_id, UploadMode::Forced),
            (EditQuestionKind::Conflict, EditChoice::KeepCopy) => self.start_upload(cx, edit_id, UploadMode::Copy),
            (_, EditChoice::Cancel) | (EditQuestionKind::Upload, EditChoice::KeepCopy) => {
                self.keep_edit(cx, edit_id, Severity::Warning, &i18n::text("edit.cancelled"))
            }
        }
    }

    fn start_upload(&mut self, cx: &Context<'_>, edit_id: u64, mode: UploadMode) {
        let Some(session) = self.edit.sessions.get_mut(&edit_id) else {
            return;
        };
        let (Some(temp), Some(baseline)) = (session.temp.clone(), session.baseline) else {
            return;
        };
        session.saving = true;
        let (location, remote, name) = (session.location, session.remote_path.clone(), session.name.clone());
        let Some(fs) = self.fs_for(cx, location) else {
            self.keep_edit(
                cx,
                edit_id,
                Severity::Error,
                &i18n::text_with("edit.upload_gone", &[("name", &printable(&name))]),
            );
            return;
        };
        let local = self.local_fs.clone();
        let internal = cx.outbox();
        let job = UploadJob {
            edit_id,
            remote,
            file: temp.file,
            baseline,
            name,
            mode,
            at: (self.edit.clock)().with_timezone(&(self.edit.local_offset)()),
        };
        cx.tasks().spawn("edit-upload", Scope::Edit(edit_id), move |_| async move {
            let event = upload(job, fs, local).await;
            internal(Envelope::new(ID, Internal::Edit(event)));
        });
    }

    fn finish_upload(&mut self, cx: &Context<'_>, edit_id: u64, result: Result<String, String>) {
        let Some(location) = self.edit.sessions.get(&edit_id).map(|session| session.location) else {
            return;
        };
        if let Location::Session(session) = location {
            let remote =
                self.edit.sessions.get(&edit_id).map(|session| session.remote_path.to_string()).unwrap_or_default();
            cx.trail(session)("save_edit", result.is_ok(), &remote);
        }
        match result {
            Ok(name) => {
                self.drop_edit(cx, edit_id);
                cx.location_changed(location);
                cx.info(i18n::text_with("edit.uploaded", &[("name", &printable(&name))]));
            }
            Err(message) => self.keep_edit(cx, edit_id, Severity::Error, &message),
        }
    }
}

#[cfg(test)]
mod tests;
