use porthmos_kernel::{Context, Location, Severity};
use porthmos_vfs::VfsPath;

use super::{Files, FilesEvents, Output};
use crate::{
    bookmarks::{self, Bookmark},
    i18n,
};

impl<E: FilesEvents> Files<E> {
    fn save_bookmarks(&self, cx: &Context<'_>) {
        if let Err(err) = bookmarks::save_to(&self.bookmarks_file, &self.bookmarks) {
            cx.report(Severity::Error, format!("{err:#}"));
        }
    }

    fn refuse_protected_bookmarks(&self, cx: &Context<'_>) -> bool {
        let protected = self.bookmarks.is_protected();
        if protected {
            cx.report(Severity::Error, i18n::text("bookmarks.protected"));
        }
        protected
    }

    pub fn publish_bookmarks(&self) {
        self.emit(Output::Bookmarks(self.bookmarks.iter().cloned().collect()));
    }

    pub fn add_bookmark(&mut self, cx: &Context<'_>, label: String, location: Location, path: VfsPath) {
        let host = match location {
            Location::Local => None,
            Location::Session(id) => match cx.session(id).filter(|session| session.open.is_some()) {
                Some(session) => Some(session.connection),
                None => {
                    cx.report(Severity::Warning, i18n::text("bookmarks.connect_first"));
                    return;
                }
            },
        };

        if self.refuse_protected_bookmarks(cx) {
            return;
        }
        let bookmark = Bookmark { label, path, host };
        if self.bookmarks.iter().any(|existing| *existing == bookmark) {
            cx.info(i18n::text_with("bookmarks.already", &[("label", &bookmark.label)]));
            return;
        }
        self.bookmarks.add(bookmark);
        self.save_bookmarks(cx);
        self.publish_bookmarks();
    }

    pub fn remove_bookmark(&mut self, cx: &Context<'_>, index: usize) {
        if self.refuse_protected_bookmarks(cx) {
            return;
        }
        if let Some(removed) = self.bookmarks.remove(index) {
            self.save_bookmarks(cx);
            cx.info(i18n::text_with("bookmarks.removed", &[("label", &removed.label)]));
            self.publish_bookmarks();
        }
    }
}

#[cfg(test)]
mod tests;
