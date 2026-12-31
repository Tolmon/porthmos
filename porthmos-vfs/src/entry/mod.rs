use std::time::SystemTime;

use crate::VfsPath;

/// The suffix of a file that is still being transferred.
pub const PART_SUFFIX: &str = ".part";

/// What kind of item a path names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileKind {
    /// A regular file, or anything that is not a folder or a link.
    File,
    /// A folder.
    Dir,
    /// A symbolic link that was not followed.
    Symlink,
}

/// What a backend knows about one file, folder or link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Metadata {
    /// File, folder or link.
    pub kind: FileKind,
    /// Size in bytes.
    pub size: u64,
    /// When the content last changed, if the backend knows.
    pub modified: Option<SystemTime>,
    /// Unix permission bits, if the backend has them.
    pub permissions: Option<u32>,
}

impl Metadata {
    /// Metadata with no time and no permissions; set those fields if the backend knows them.
    pub fn new(kind: FileKind, size: u64) -> Self {
        Self { kind, size, modified: None, permissions: None }
    }

    /// Whether this is a folder.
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
    /// The full path.
    pub path: VfsPath,
    /// Kind, size, time and permissions.
    pub metadata: Metadata,
    /// The owner's name or number.
    pub owner: Option<String>,
    /// The group's name or number.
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

    /// Whether this is a folder.
    pub fn is_dir(&self) -> bool {
        self.metadata.is_dir()
    }

    /// Whether the backend hides it or its name starts with a dot.
    pub fn is_hidden(&self) -> bool {
        self.hidden || self.name.starts_with('.')
    }
}

#[cfg(test)]
mod tests;
