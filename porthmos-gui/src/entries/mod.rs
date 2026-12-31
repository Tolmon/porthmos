use std::fs;
use std::path::{Path, PathBuf};

use porthmos_core::{Entry, FileKind, Metadata, from_os_path};

fn entry_of(path: &Path) -> Result<Entry, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| format!("{}: has no name to copy", path.display()))?;
    let metadata = fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let size = if metadata.is_dir() { 0 } else { metadata.len() };
    let kind = if metadata.is_dir() { FileKind::Dir } else { FileKind::File };
    let mut entry = Entry::new(from_os_path(path), Metadata::new(kind, size));
    entry.hidden = name.starts_with('.');
    entry.name = name;
    entry.metadata.modified = metadata.modified().ok();
    Ok(entry)
}

pub fn entries_from_paths(paths: &[PathBuf]) -> (Vec<Entry>, Vec<String>) {
    let mut entries = Vec::with_capacity(paths.len());
    let mut problems = Vec::new();
    for path in paths {
        match entry_of(path) {
            Ok(entry) => entries.push(entry),
            Err(problem) => problems.push(problem),
        }
    }
    (entries, problems)
}

#[cfg(test)]
mod tests;
