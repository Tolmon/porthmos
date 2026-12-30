use std::time::SystemTime;

use crate::VfsPath;

pub const PART_SUFFIX: &str = ".part";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileKind {
    File,
    Dir,
    Symlink,
}

/// What a backend knows about one file, folder or link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Metadata {
    pub kind: FileKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub permissions: Option<u32>,
}

impl Metadata {
    /// Metadata with no time and no permissions; set those fields if the backend knows them.
    pub fn new(kind: FileKind, size: u64) -> Self {
        Self { kind, size, modified: None, permissions: None }
    }

    pub fn is_dir(&self) -> bool {
        self.kind == FileKind::Dir
    }
}

/// One item of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Entry {
    /// The name for display. It is lossy where the file name is not UTF-8; `path` keeps the exact bytes.
    pub name: String,
    pub path: VfsPath,
    pub metadata: Metadata,
    pub owner: Option<String>,
    pub group: Option<String>,
    /// Where a symbolic link points. `None` for anything that is not a link.
    pub link_target: Option<String>,
    /// The backend marks the item as hidden. See [`Entry::is_hidden`].
    pub hidden: bool,
}

impl Entry {
    /// An entry named after the last segment of `path`; set the other fields if the backend knows them.
    pub fn new(path: VfsPath, metadata: Metadata) -> Self {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        Self { name, path, metadata, owner: None, group: None, link_target: None, hidden: false }
    }

    pub fn is_dir(&self) -> bool {
        self.metadata.is_dir()
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden || self.name.starts_with('.')
    }
}

#[cfg(test)]
mod tests;
