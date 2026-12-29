use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use porthmos_i18n as i18n;
use porthmos_kernel::{Context, Location, Message, SessionId, tasks::Scope};
use porthmos_vfs::{FileSystem, VfsPath};
use tokio::sync::mpsc::UnboundedSender;

use super::{Files, FilesEvents, Output, RequestId, failure_report};
use crate::properties::{Digest, digest::sha256, measure::measure};

#[derive(Default)]
pub(crate) struct PropertiesState {
    request: Option<RequestId>,
    location: Option<Location>,
}

impl PropertiesState {
    fn clear(&mut self) {
        self.request = None;
        self.location = None;
    }
}

fn measure_failed() -> String {
    i18n::text("properties.measure_failed")
}

fn checksum_failed() -> String {
    i18n::text("properties.read_failed")
}

fn not_a_file() -> String {
    i18n::text("properties.not_a_file")
}

fn session_gone() -> String {
    i18n::text("common.session_disconnected")
}

async fn checksum_one<E: From<Output> + Send>(
    fs: &dyn FileSystem, request_id: RequestId, path: &VfsPath, events: &UnboundedSender<E>, cancel: &AtomicBool,
) -> Option<Result<Digest, Message>> {
    let metadata = match fs.stat(path).await {
        Ok(metadata) => metadata,
        Err(err) => return Some(Err(failure_report(checksum_failed(), &err))),
    };
    if metadata.is_dir() {
        return Some(Err(Message::new(not_a_file())));
    }
    let bytes_total = metadata.size;
    let mut progress = |bytes_done: u64| {
        if !cancel.load(Ordering::Relaxed) {
            let _ = events.send(E::from(Output::ChecksumProgress {
                request_id,
                path: path.clone(),
                bytes_done,
                bytes_total,
            }));
        }
    };
    match sha256(fs, path, cancel, &mut progress).await {
        Ok(Some(digest)) => Some(Ok(digest)),
        Ok(None) => None,
        Err(err) => Some(Err(failure_report(checksum_failed(), &err))),
    }
}

impl<E: FilesEvents> Files<E> {
    fn claim_properties(&mut self, cx: &Context<'_>, request_id: RequestId, location: Location) {
        if self.properties.request != Some(request_id) {
            self.stop_properties(cx);
            self.properties.request = Some(request_id);
        }
        self.properties.location = Some(location);
    }

    pub(crate) fn stop_properties_of(&mut self, cx: &Context<'_>, session: SessionId) {
        if self.properties.location == Some(Location::Session(session)) {
            self.stop_properties(cx);
            self.properties.clear();
        }
    }

    fn stop_properties(&mut self, cx: &Context<'_>) {
        for scope in [Scope::Measure, Scope::Checksum] {
            cx.tasks().cancel(scope);
            cx.tasks().forget(scope);
        }
    }

    pub fn measure(&mut self, cx: &Context<'_>, request_id: RequestId, location: Location, paths: Vec<VfsPath>) {
        self.claim_properties(cx, request_id, location);
        cx.tasks().cancel(Scope::Measure);
        cx.tasks().forget(Scope::Measure);
        let Some(fs) = self.fs_for(cx, location) else {
            let result = Err(failure_report(measure_failed(), &session_gone()));
            self.emit(Output::Measured { request_id, result });
            return;
        };
        let events = self.events.clone();
        cx.tasks().spawn("measure", Scope::Measure, move |cancel| async move {
            let mut progress = |measured: &_| {
                if !cancel.load(Ordering::Relaxed) {
                    let _ = events.send(E::from(Output::MeasureProgress { request_id, measured: *measured }));
                }
            };
            let result = match measure(fs.as_ref(), &paths, &cancel, &mut progress).await {
                Ok(Some(measured)) => Ok(measured),
                Ok(None) => return,
                Err(err) => Err(failure_report(measure_failed(), &err)),
            };
            if !cancel.load(Ordering::Relaxed) {
                let _ = events.send(E::from(Output::Measured { request_id, result }));
            }
        });
    }

    pub fn checksum(&mut self, cx: &Context<'_>, request_id: RequestId, location: Location, paths: Vec<VfsPath>) {
        self.claim_properties(cx, request_id, location);
        cx.tasks().cancel(Scope::Checksum);
        cx.tasks().forget(Scope::Checksum);
        let Some(fs) = self.fs_for(cx, location) else {
            for path in paths {
                let result = Err(failure_report(checksum_failed(), &session_gone()));
                self.emit(Output::Checksummed { request_id, path, result });
            }
            return;
        };
        let events = self.events.clone();
        cx.tasks().spawn("checksum", Scope::Checksum, move |cancel| async move {
            let fs: Arc<dyn FileSystem> = fs;
            for path in paths {
                let Some(result) = checksum_one(fs.as_ref(), request_id, &path, &events, &cancel).await else {
                    return;
                };
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let _ = events.send(E::from(Output::Checksummed { request_id, path, result }));
            }
        });
    }

    pub fn cancel_properties(&mut self, cx: &Context<'_>, request_id: RequestId) {
        if self.properties.request == Some(request_id) {
            self.stop_properties(cx);
            self.properties.clear();
        }
    }
}

#[cfg(test)]
mod tests;
