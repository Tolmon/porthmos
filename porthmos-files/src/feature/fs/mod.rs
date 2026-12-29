use porthmos_i18n as i18n;
use std::{sync::Arc, time::Duration};

use porthmos_kernel::{Context, Location, Message, Notice, Reporter, SessionId, Severity, Trail, tasks::Scope};
use porthmos_vfs::{FileSystem, ProtocolError, VfsPath};
use tokio::sync::mpsc::UnboundedSender;

use super::{Files, FilesEvents, FolderShownSink, Output, failure_message, failure_report};
use crate::{
    path_completion::{complete, split_directory},
    path_text::{needs_home, resolve_path_text},
};

#[track_caller]
fn send_failure<E: Notice>(reporter: &Reporter<E>, message: Message, cause: &dyn std::fmt::Debug) {
    reporter.report_cause(Severity::Error, message, cause);
}

fn quoted_name(path: &VfsPath) -> String {
    format!("\"{}\"", path.file_name().unwrap_or_default().to_string_lossy())
}

fn differs_only_in_case(from: &VfsPath, to: &VfsPath) -> bool {
    from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()
}

const PERMISSION_BITS: u32 = 0o7777;
const FREE_SPACE_TIMEOUT: Duration = Duration::from_secs(10);

async fn announce_free_space<E: From<Output>>(
    fs: &dyn FileSystem, location: Location, path: VfsPath, events: &UnboundedSender<E>,
) {
    let bytes = match tokio::time::timeout(FREE_SPACE_TIMEOUT, fs.free_space(&path)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(err)) => {
            tracing::debug!("free space of {} unavailable: {err:?}", path);
            None
        }
        Err(_) => {
            tracing::debug!("free space of {} timed out", path);
            None
        }
    };
    let _ = events.send(E::from(Output::FreeSpace { location, path, bytes }));
}

fn unchanged_completion(location: Location, text: String) -> Output {
    let completion = complete(&text, location, &[]);
    Output::PathCompleted { location, text, completion }
}

async fn list_into<E: FilesEvents>(
    fs: Arc<dyn FileSystem>, location: Location, path: Option<VfsPath>, reveal: Option<String>,
    events: UnboundedSender<E>, folder_shown: FolderShownSink, reporter: Reporter<E>,
) -> bool {
    let path = match path {
        Some(path) => path,
        None => match fs.home().await {
            Ok(home) => home,
            Err(err) => {
                send_failure(&reporter, failure_message(location, i18n::text("folders.unable_list_home"), &err), &err);
                return false;
            }
        },
    };
    match fs.list(&path).await {
        Ok(entries) => {
            let revealed = reveal.filter(|name| entries.iter().any(|entry| &entry.name == name));
            folder_shown(location, path.clone());
            let _ = events.send(E::from(Output::Listed { location, path: path.clone(), entries }));
            if let Some(name) = revealed {
                let _ = events.send(E::from(Output::Revealed { location, folder: path.clone(), name }));
            }
            announce_free_space(fs.as_ref(), location, path, &events).await;
            true
        }
        Err(err) => {
            send_failure(
                &reporter,
                failure_message(location, i18n::text_with("folders.unable_list", &[("path", &path.to_string())]), &err),
                &err,
            );
            false
        }
    }
}

fn start_directory(home: &VfsPath, requested: &str) -> VfsPath {
    match requested.strip_prefix('~') {
        Some("") => home.clone(),
        Some(under_home) if under_home.starts_with('/') => home.join(under_home.trim_start_matches('/')),
        _ => home.join(requested),
    }
}

async fn resolve_start_directory(fs: &dyn FileSystem, requested: &str) -> Result<VfsPath, ProtocolError> {
    if VfsPath::new(requested).is_absolute() {
        return Ok(VfsPath::new(requested));
    }
    Ok(start_directory(&fs.home().await?, requested))
}

/// Where a freshly connected session should start, as far as the engine remembers.
pub struct StartFolder {
    pub name: String,
    pub requested: Option<String>,
    pub resume: Option<VfsPath>,
    pub remembered: Option<VfsPath>,
}

async fn list_start_into<E: FilesEvents>(
    fs: Arc<dyn FileSystem>, session: SessionId, start: StartFolder, events: UnboundedSender<E>,
    folder_shown: FolderShownSink, reporter: Reporter<E>,
) {
    let StartFolder { name, requested, resume, remembered } = start;
    let location = Location::Session(session);
    if let Some(folder) = resume
        && let Ok(entries) = fs.list(&folder).await
    {
        folder_shown(location, folder.clone());
        let _ = events.send(E::from(Output::Listed { location, path: folder.clone(), entries }));
        announce_free_space(fs.as_ref(), location, folder, &events).await;
        return;
    }
    let Some(requested) = requested else {
        if let Some(folder) = remembered
            && let Ok(entries) = fs.list(&folder).await
        {
            folder_shown(location, folder.clone());
            let _ = events.send(E::from(Output::Listed { location, path: folder.clone(), entries }));
            announce_free_space(fs.as_ref(), location, folder, &events).await;
            return;
        }
        list_into(fs, location, None, None, events, folder_shown, reporter).await;
        return;
    };
    let path = match resolve_start_directory(fs.as_ref(), &requested).await {
        Ok(path) => path,
        Err(err) => {
            send_failure(&reporter, failure_message(location, i18n::text("folders.unable_list_home"), &err), &err);
            return;
        }
    };
    match fs.list(&path).await {
        Ok(entries) => {
            folder_shown(location, path.clone());
            let _ = events.send(E::from(Output::Listed { location, path: path.clone(), entries }));
            announce_free_space(fs.as_ref(), location, path, &events).await;
        }
        Err(err) => {
            let context = i18n::text_with("folders.unable_open", &[("path", &path.to_string()), ("name", &name)]);
            reporter.report_cause(Severity::Warning, failure_report(context, &err), &err);
            list_into(fs, location, None, None, events, folder_shown, reporter).await;
        }
    }
}

fn scope_for(location: Location) -> Scope {
    match location {
        Location::Session(id) => Scope::Session(id),
        Location::Local => Scope::Background,
    }
}

impl<E: FilesEvents> Files<E> {
    pub fn open_start_directory(&mut self, cx: &Context<'_>, session: SessionId, start: StartFolder) {
        let Some(fs) = self.fs_for(cx, Location::Session(session)) else {
            return;
        };
        let work =
            list_start_into(fs, session, start, self.events.clone(), self.folder_shown.clone(), self.reporter.clone());
        cx.tasks().spawn("list-start", Scope::Session(session), move |_| work);
    }

    pub fn navigate(&mut self, cx: &Context<'_>, location: Location, from: &VfsPath, to: VfsPath) {
        match from.ancestors().find(|candidate| candidate.parent().as_ref() == Some(&to)) {
            Some(left) => self.reveal(cx, location, left),
            None => self.list(cx, location, Some(to)),
        }
    }

    fn filesystem_or_drop(&self, cx: &Context<'_>, location: Location) -> Option<Arc<dyn FileSystem>> {
        let fs = self.fs_for(cx, location);
        if fs.is_none() {
            tracing::debug!("dropping a file operation for a session that is gone: {location:?}");
        }
        fs
    }

    pub fn go_to_path(&mut self, cx: &Context<'_>, location: Location, from: VfsPath, text: String) {
        let fs = if text.trim().is_empty() { None } else { self.filesystem_or_drop(cx, location) };
        let Some(fs) = fs else {
            self.emit(Output::PathRejected { location });
            return;
        };
        let events = self.events.clone();
        let folder_shown = self.folder_shown.clone();
        let reporter = self.reporter.clone();
        cx.tasks().spawn("go-to-path", scope_for(location), move |_| async move {
            let home = if needs_home(&text) {
                match fs.home().await {
                    Ok(home) => home,
                    Err(err) => {
                        send_failure(
                            &reporter,
                            failure_message(location, i18n::text("folders.unable_find_home"), &err),
                            &err,
                        );
                        let _ = events.send(E::from(Output::PathRejected { location }));
                        return;
                    }
                }
            } else {
                from.clone()
            };
            let target = resolve_path_text(location, &text, &from, &home);
            let opened = list_into(fs, location, Some(target), None, events.clone(), folder_shown, reporter).await;
            let _ = events.send(E::from(if opened {
                Output::PathOpened { location }
            } else {
                Output::PathRejected { location }
            }));
        });
    }

    pub fn complete_path(&mut self, cx: &Context<'_>, location: Location, from: VfsPath, text: String) {
        let fs = if text == "~" { None } else { self.filesystem_or_drop(cx, location) };
        let Some(fs) = fs else {
            self.emit(unchanged_completion(location, text));
            return;
        };
        let events = self.events.clone();
        cx.tasks().spawn("complete-path", scope_for(location), move |_| async move {
            let (prefix, _) = split_directory(&text, location);
            let home = if needs_home(prefix) {
                match fs.home().await {
                    Ok(home) => home,
                    Err(_) => {
                        let _ = events.send(E::from(unchanged_completion(location, text)));
                        return;
                    }
                }
            } else {
                from.clone()
            };
            let folder = resolve_path_text(location, prefix, &from, &home);
            let entries = fs.list(&folder).await.unwrap_or_default();
            let completion = complete(&text, location, &entries);
            let _ = events.send(E::from(Output::PathCompleted { location, text, completion }));
        });
    }

    pub fn list(&mut self, cx: &Context<'_>, location: Location, path: Option<VfsPath>) {
        let Some(fs) = self.filesystem_or_drop(cx, location) else {
            return;
        };
        let work =
            list_into(fs, location, path, None, self.events.clone(), self.folder_shown.clone(), self.reporter.clone());
        cx.tasks().spawn("list", scope_for(location), move |_| async move {
            work.await;
        });
    }

    pub fn reveal(&mut self, cx: &Context<'_>, location: Location, path: VfsPath) {
        let Some(fs) = self.filesystem_or_drop(cx, location) else {
            return;
        };
        let (folder, name) = match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => (parent, Some(name.to_string_lossy().to_string())),
            _ => (path, None),
        };
        let work = list_into(
            fs,
            location,
            Some(folder),
            name,
            self.events.clone(),
            self.folder_shown.clone(),
            self.reporter.clone(),
        );
        cx.tasks().spawn("list", scope_for(location), move |_| async move {
            work.await;
        });
    }

    pub fn create_dir(&mut self, cx: &Context<'_>, location: Location, path: VfsPath) {
        let Some(fs) = self.filesystem_or_drop(cx, location) else {
            return;
        };
        let events = self.events.clone();
        let reporter = self.reporter.clone();
        let trail = trail_at(cx, location);
        cx.tasks().spawn("create-dir", scope_for(location), move |_| async move {
            let created = fs.create_dir(&path).await;
            if let Some(trail) = &trail {
                trail("create_folder", created.is_ok(), &path.to_string());
            }
            match created {
                Ok(()) => {
                    let _ = events.send(E::from(Output::LocationChanged { location }));
                }
                Err(err) if fs.stat(&path).await.is_ok() => {
                    let shown =
                        anyhow::anyhow!(i18n::text_with("folders.already_exists", &[("name", &quoted_name(&path))]));
                    send_failure(
                        &reporter,
                        failure_message(location, i18n::text("folders.unable_create"), &shown),
                        &err,
                    );
                }
                Err(err) => {
                    send_failure(&reporter, failure_message(location, i18n::text("folders.unable_create"), &err), &err);
                }
            }
        });
    }

    pub fn rename(&mut self, cx: &Context<'_>, location: Location, from: VfsPath, to: VfsPath) {
        let Some(fs) = self.filesystem_or_drop(cx, location) else {
            return;
        };
        let events = self.events.clone();
        let reporter = self.reporter.clone();
        let trail = trail_at(cx, location);
        cx.tasks().spawn("rename", scope_for(location), move |_| async move {
            if from != to && !differs_only_in_case(&from, &to) && fs.stat(&to).await.is_ok() {
                let err = anyhow::anyhow!(i18n::text_with("folders.already_exists", &[("name", &quoted_name(&to))]));
                send_failure(&reporter, failure_message(location, i18n::text("folders.unable_rename"), &err), &err);
                return;
            }
            let renamed = fs.rename(&from, &to).await;
            if let Some(trail) = &trail {
                trail("rename", renamed.is_ok(), &format!("{from} -> {to}"));
            }
            match renamed {
                Ok(()) => {
                    let _ = events.send(E::from(Output::LocationChanged { location }));
                }
                Err(err) => {
                    send_failure(&reporter, failure_message(location, i18n::text("folders.unable_rename"), &err), &err);
                }
            }
        });
    }

    pub fn delete(&mut self, cx: &Context<'_>, location: Location, paths: Vec<VfsPath>) {
        let Some(fs) = self.filesystem_or_drop(cx, location) else {
            return;
        };
        let events = self.events.clone();
        let reporter = self.reporter.clone();
        let trail = trail_at(cx, location);
        cx.tasks().spawn("delete", scope_for(location), move |_| async move {
            for path in paths {
                let deleted = fs.delete(&path).await;
                if let Some(trail) = &trail {
                    trail("delete", deleted.is_ok(), &path.to_string());
                }
                if let Err(err) = deleted {
                    send_failure(&reporter, failure_message(location, i18n::text("folders.unable_delete"), &err), &err);
                    return;
                }
            }
            let _ = events.send(E::from(Output::LocationChanged { location }));
        });
    }

    pub fn set_permissions(
        &mut self, cx: &Context<'_>, location: Location, paths: Vec<VfsPath>, mode: u32, recursive: bool,
    ) {
        let Some(fs) = self.filesystem_or_drop(cx, location) else {
            return;
        };
        if !fs.can_set_permissions() {
            let subject = match location {
                Location::Local => crate::delete_prompt::this_computer(),
                Location::Session(session) => {
                    cx.session(session).map_or_else(|| "unknown".to_string(), |found| found.connection)
                }
            };
            cx.report(Severity::Warning, i18n::text_with("permissions.cannot_change", &[("subject", &subject)]));
            return;
        }
        let events = self.events.clone();
        let reporter = self.reporter.clone();
        let trail = trail_at(cx, location);
        cx.tasks().spawn("set-permissions", scope_for(location), move |_| async move {
            let named: Vec<String> = paths.iter().map(ToString::to_string).collect();
            let mut changed = false;
            let mut refused: Option<(VfsPath, ProtocolError)> = None;
            let paths = if recursive {
                let tree = crate::permission_tree::expand(fs.as_ref(), paths).await;
                refused = tree.first_unreadable;
                tree.paths.into_iter().rev().collect()
            } else {
                paths
            };
            for path in paths {
                match fs.set_permissions(&path, mode & PERMISSION_BITS).await {
                    Ok(()) => changed = true,
                    Err(err) if refused.is_none() => refused = Some((path, err)),
                    Err(_) => {}
                }
            }
            if let Some(trail) = &trail {
                let how = if recursive { " recursively" } else { "" };
                let summary = format!("{:o}{how} {}", mode & PERMISSION_BITS, named.join(" "));
                trail("set_permissions", refused.is_none(), &summary);
            }
            if let Some((path, err)) = refused {
                let context = i18n::text_with("permissions.unable", &[("name", &quoted_name(&path))]);
                send_failure(&reporter, failure_message(location, context, &err), &err);
            }
            if changed {
                let _ = events.send(E::from(Output::LocationChanged { location }));
            }
        });
    }
}

fn trail_at(cx: &Context<'_>, location: Location) -> Option<Trail> {
    match location {
        Location::Local => None,
        Location::Session(session) => Some(cx.trail(session)),
    }
}

#[cfg(test)]
mod tests;
