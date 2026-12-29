//! What a move does with files: the source goes only once its copy is known to be whole.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::atomic::AtomicBool,
};

use porthmos_i18n as i18n;
use porthmos_vfs::{Entry, ErrorKind, FileKind, FileSystem, ProtocolError, VfsPath};

use crate::{
    Message,
    plan::{PlannedFile, discover},
};

pub async fn remove_copied_source(
    source: &dyn FileSystem, source_path: &VfsPath, destination: &dyn FileSystem, destination_path: &VfsPath,
) -> Result<(), Message> {
    let original = match source.stat(source_path).await {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(Message::new(err.to_string())),
    };
    let copy = destination
        .stat(destination_path)
        .await
        .map_err(|err| Message::new(i18n::text_with("moves.copy_unchecked", &[("cause", &err.to_string())])))?;
    if copy.is_dir() || copy.size != original.size {
        return Err(Message::new(i18n::text("moves.copy_mismatch")));
    }
    source.remove_file(source_path).await.map_err(|err| Message::new(err.to_string()))
}

pub async fn remove_emptied_directories(fs: &dyn FileSystem, roots: &[VfsPath]) -> usize {
    let cancel = AtomicBool::new(false);
    let mut removed = 0;
    for root in roots {
        let Ok(Some(tree)) = discover(fs, root, true, &cancel).await else {
            continue;
        };
        let directories =
            tree.directories.iter().rev().map(|relative| root.join(relative)).chain(std::iter::once(root.clone()));
        for directory in directories {
            if fs.remove_dir(&directory).await.is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

pub fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']').to_lowercase();
    host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}

pub async fn without_symlinks(fs: &dyn FileSystem, entries: Vec<Entry>) -> Result<(Vec<Entry>, usize), ProtocolError> {
    let mut links_by_parent: HashMap<VfsPath, HashSet<String>> = HashMap::new();
    for entry in &entries {
        let Some(parent) = entry.path.parent() else {
            continue;
        };
        if links_by_parent.contains_key(&parent) {
            continue;
        }
        let links = fs
            .read_dir(&parent)
            .await?
            .into_iter()
            .filter(|item| item.metadata.kind == FileKind::Symlink)
            .map(|item| item.name)
            .collect();
        links_by_parent.insert(parent, links);
    }
    let total = entries.len();
    let kept: Vec<Entry> = entries
        .into_iter()
        .filter(|entry| {
            let is_link = entry
                .path
                .parent()
                .and_then(|parent| links_by_parent.get(&parent))
                .is_some_and(|links| links.contains(&entry.name));
            !is_link
        })
        .collect();
    let skipped = total - kept.len();
    Ok((kept, skipped))
}

pub fn case_collisions(files: &[PlannedFile]) -> HashSet<VfsPath> {
    let mut groups: HashMap<(VfsPath, String), Vec<&VfsPath>> = HashMap::new();
    for file in files {
        let (Some(parent), Some(name)) = (file.destination.parent(), file.destination.file_name()) else {
            continue;
        };
        groups.entry((parent, name.to_string_lossy().to_lowercase())).or_default().push(&file.destination);
    }
    groups.into_values().filter(|group| group.len() > 1).flatten().cloned().collect()
}

#[cfg(test)]
mod tests;
