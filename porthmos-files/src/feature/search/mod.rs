use std::{sync::atomic::Ordering, time::Duration};

use porthmos_kernel::{Context, Location, Message, Reporter, Severity, tasks::Scope};
use porthmos_vfs::{SearchEvent, SearchQuery, VfsPath};

use super::{Files, FilesEvents, Output, RequestId};

pub(crate) const SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);

fn event_for(request_id: RequestId, search_event: SearchEvent) -> Output {
    match search_event {
        SearchEvent::Found(entry) => Output::SearchFound { request_id, entry },
        SearchEvent::Done { truncated, unreadable } => Output::SearchDone { request_id, truncated, unreadable },
        SearchEvent::Failed(message) => Output::SearchFailed { request_id, message: Message::parse(&message) },
    }
}

impl<E: FilesEvents> Files<E> {
    pub fn search(
        &mut self, cx: &Context<'_>, request_id: RequestId, location: Location, root: VfsPath, pattern: String,
    ) {
        cx.tasks().cancel(Scope::Search);
        let generation = self.search.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let current_generation = self.search.generation.clone();

        let Some(fs) = self.fs_for(cx, location) else {
            return;
        };
        let events = self.events.clone();
        let (max_depth, max_results) = (self.search.max_depth, self.search.max_results);
        let reporter = Reporter::<E>::new(events.clone());
        cx.tasks().spawn("search", Scope::Search, move |cancel| async move {
            tokio::time::sleep(SEARCH_DEBOUNCE).await;
            if cancel.load(Ordering::Relaxed) || current_generation.load(Ordering::Relaxed) != generation {
                return;
            }
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let forward = async {
                while let Some(search_event) = rx.recv().await {
                    if let SearchEvent::Failed(message) = &search_event {
                        reporter.log(Severity::Error, message);
                    }
                    let _ = events.send(E::from(event_for(request_id, search_event)));
                }
            };
            let query = SearchQuery { max_depth, max_results, ..SearchQuery::new(root, pattern) };
            tokio::join!(fs.search(query, tx, cancel), forward);
        });
    }

    pub fn cancel_search(&mut self, cx: &Context<'_>) {
        cx.tasks().cancel(Scope::Search);
    }
}

#[cfg(test)]
mod tests;
