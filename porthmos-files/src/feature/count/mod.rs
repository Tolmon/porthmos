use std::sync::atomic::Ordering;

use porthmos_kernel::{Context, Location, tasks::Scope};
use porthmos_vfs::VfsPath;

use super::{Files, FilesEvents, Output, RequestId};
use crate::delete_prompt::count::{COUNT_LIMIT, Contents, count_contents};

impl<E: FilesEvents> Files<E> {
    pub fn count_contents(
        &mut self, cx: &Context<'_>, request_id: RequestId, location: Location, folders: Vec<VfsPath>,
    ) {
        self.cancel_count(cx);
        let Some(fs) = self.fs_for(cx, location) else {
            self.emit(Output::ContentsCounted { request_id, contents: Contents::Unavailable });
            return;
        };
        let events = self.events.clone();
        cx.tasks().spawn("count-contents", Scope::Count, move |cancel| async move {
            let contents = match count_contents(fs.as_ref(), &folders, COUNT_LIMIT, &cancel).await {
                Ok(Some(count)) => Contents::Counted(count),
                Ok(None) => return,
                Err(err) => {
                    tracing::debug!("{err:?}");
                    Contents::Unavailable
                }
            };
            if !cancel.load(Ordering::Relaxed) {
                let _ = events.send(E::from(Output::ContentsCounted { request_id, contents }));
            }
        });
    }

    pub fn cancel_count(&mut self, cx: &Context<'_>) {
        cx.tasks().cancel(Scope::Count);
        cx.tasks().forget(Scope::Count);
    }
}

#[cfg(test)]
mod tests;
