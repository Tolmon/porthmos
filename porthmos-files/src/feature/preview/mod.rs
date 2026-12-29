use std::{sync::Arc, time::Duration};

use porthmos_i18n as i18n;
use porthmos_kernel::{Context, Envelope, Location, Message, PreviewSlot, tasks::Scope};
use porthmos_vfs::{FileSystem, VfsPath};

use super::{Files, FilesEvents, ID, Internal, Output, RequestId, failure_report};
use crate::preview::{PREVIEW_LIMIT, Preview, PreviewContent, colour::colour_text, read_preview};

pub(crate) const PREVIEW_REST: Duration = Duration::from_millis(150);

async fn coloured(mut preview: Preview, name: &str) -> Preview {
    if let PreviewContent::Text(text) = &preview.content {
        let (name, text) = (name.to_string(), text.clone());
        preview.colours = tokio::task::spawn_blocking(move || colour_text(&name, &text)).await.ok().flatten();
    }
    preview
}

fn name_of(path: &VfsPath) -> String {
    path.file_name().map_or_else(|| path.to_string(), |name| name.to_string_lossy().into_owned())
}

#[derive(Debug, Default)]
pub(crate) struct PreviewLane {
    pub(crate) request: Option<u64>,
    pub(crate) busy: bool,
    pub(crate) hint: Option<RequestId>,
    pub(crate) next: Option<(u64, Location, VfsPath)>,
}

#[derive(Debug, Default)]
pub(crate) struct PreviewSlots {
    pub(crate) tool: PreviewLane,
    pub(crate) pane: PreviewLane,
}

impl PreviewSlots {
    fn lane(&mut self, slot: PreviewSlot) -> &mut PreviewLane {
        match slot {
            PreviewSlot::Tool => &mut self.tool,
            PreviewSlot::Pane => &mut self.pane,
        }
    }
}

fn task_name(slot: PreviewSlot) -> &'static str {
    match slot {
        PreviewSlot::Tool => "preview",
        PreviewSlot::Pane => "pane-preview",
    }
}

impl<E: FilesEvents> Files<E> {
    fn preview_connection_closed(&self, request_id: u64, path: &VfsPath) {
        let name = name_of(path);
        self.emit(Output::PreviewReady {
            request_id,
            result: Err(Message::new(i18n::text_with("preview.closed", &[("name", &name)]))),
            name,
        });
    }

    fn spawn_preview(
        &mut self, cx: &Context<'_>, slot: PreviewSlot, request_id: u64, fs: Arc<dyn FileSystem>, path: VfsPath,
    ) {
        self.previews.lane(slot).busy = true;
        let outbox = cx.outbox();
        cx.tasks().spawn(task_name(slot), Scope::Preview(slot), move |cancel| async move {
            let name = name_of(&path);
            let result = match read_preview(fs.as_ref(), &path, PREVIEW_LIMIT, &cancel).await {
                Ok(preview) => Ok(coloured(preview, &name).await),
                Err(err) => {
                    tracing::debug!("{err:?}");
                    Err(failure_report(i18n::text_with("preview.failed", &[("name", &name)]), &err))
                }
            };
            outbox(Envelope::new(ID, Internal::Preview { slot, request_id, name, result }));
        });
    }

    fn stop_running_read(&mut self, cx: &Context<'_>, slot: PreviewSlot) {
        if self.previews.lane(slot).busy {
            cx.tasks().cancel(Scope::Preview(slot));
            cx.tasks().forget(Scope::Preview(slot));
        }
    }

    pub fn preview_now(&mut self, cx: &Context<'_>, request_id: u64, location: Location, path: VfsPath) {
        self.start_preview(cx, PreviewSlot::Tool, request_id, location, path);
    }

    fn start_preview(
        &mut self, cx: &Context<'_>, slot: PreviewSlot, request_id: u64, location: Location, path: VfsPath,
    ) {
        self.stop_running_read(cx, slot);
        let Some(fs) = self.fs_for(cx, location) else {
            let lane = self.previews.lane(slot);
            lane.request = None;
            lane.next = None;
            self.preview_connection_closed(request_id, &path);
            return;
        };
        let lane = self.previews.lane(slot);
        lane.request = Some(request_id);
        if lane.busy {
            lane.next = Some((request_id, location, path));
        } else {
            self.spawn_preview(cx, slot, request_id, fs, path);
        }
    }

    pub(crate) fn finish_preview(
        &mut self, cx: &Context<'_>, slot: PreviewSlot, request_id: u64, name: String, result: Result<Preview, Message>,
    ) {
        let lane = self.previews.lane(slot);
        lane.busy = false;
        if let Some((next_id, location, path)) = lane.next.take() {
            match self.fs_for(cx, location) {
                Some(fs) => self.spawn_preview(cx, slot, next_id, fs, path),
                None => {
                    self.previews.lane(slot).request = None;
                    self.preview_connection_closed(next_id, &path);
                }
            }
        }
        let lane = self.previews.lane(slot);
        if lane.request != Some(request_id) {
            return;
        }
        lane.request = None;
        self.emit(Output::PreviewReady { request_id, name, result: result.map(Arc::new) });
    }

    pub fn hint_preview(&mut self, cx: &Context<'_>, request_id: u64, location: Location, path: VfsPath) {
        cx.tasks().cancel(Scope::PreviewHint);
        let lane = &mut self.previews.pane;
        lane.hint = Some(request_id);
        lane.request = None;
        lane.next = None;
        self.stop_running_read(cx, PreviewSlot::Pane);
        let outbox = cx.outbox();
        cx.tasks().spawn("preview-hint", Scope::PreviewHint, move |cancel| async move {
            tokio::time::sleep(PREVIEW_REST).await;
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            outbox(Envelope::new(ID, Internal::PreviewRested { request_id, location, path }));
        });
    }

    pub fn cancel_preview(&mut self, cx: &Context<'_>, slot: PreviewSlot) {
        if slot == PreviewSlot::Pane {
            cx.tasks().cancel(Scope::PreviewHint);
        }
        let lane = self.previews.lane(slot);
        lane.hint = None;
        lane.request = None;
        lane.next = None;
        self.stop_running_read(cx, slot);
    }
}

impl<E: FilesEvents> Files<E> {
    /// The pause after a hint is over: read what the cursor rests on, unless a newer hint replaced it.
    pub(crate) fn preview_rested(&mut self, cx: &Context<'_>, request_id: u64, location: Location, path: VfsPath) {
        if self.previews.pane.hint.take() == Some(request_id) {
            self.start_preview(cx, PreviewSlot::Pane, request_id, location, path);
        }
    }
}

#[cfg(test)]
mod tests;
