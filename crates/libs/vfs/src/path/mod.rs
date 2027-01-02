use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    fmt,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, ser};

const SEPARATOR: char = '/';
const CURRENT: &str = ".";
const PARENT: &str = "..";

/// A `/`-separated path that does not depend on the operating system.
///
/// Empty and `.` segments are dropped. `..` segments are **kept as written**, because on a remote server
/// `a/link/..` need not be `a`. So [`starts_with`](Self::starts_with) does not prove that a path stays inside a
/// folder: check untrusted input after [`normalize`](Self::normalize), and use the normalized path from then on.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct VfsPath {
    absolute: bool,
    segments: Vec<OsString>,
}

impl VfsPath {
    /// The path `/`.
    pub fn root() -> Self {
        Self { absolute: true, segments: Vec::new() }
    }

    /// Splits `text` at `/`; a leading `/` makes the path absolute.
    pub fn new(text: &str) -> Self {
        Self::from_segments(text.starts_with(SEPARATOR), text.split(SEPARATOR))
    }

    /// A path from its segments, dropping empty and `.` ones.
    pub fn from_segments<S: Into<OsString>>(absolute: bool, segments: impl IntoIterator<Item = S>) -> Self {
        let segments =
            segments.into_iter().map(Into::into).filter(|segment: &OsString| !segment.is_empty() && segment != CURRENT);
        Self { absolute, segments: segments.collect() }
    }

    /// Whether the path starts at `/`.
    pub fn is_absolute(&self) -> bool {
        self.absolute
    }

    /// Whether the path is `/`.
    pub fn is_root(&self) -> bool {
        self.absolute && self.segments.is_empty()
    }

    /// Whether the path is the empty relative path.
    pub fn is_empty(&self) -> bool {
        !self.absolute && self.segments.is_empty()
    }

    /// This path followed by `relative`; an absolute argument replaces it.
    pub fn join(&self, relative: impl Into<VfsPath>) -> VfsPath {
        let relative = relative.into();
        if relative.absolute {
            return relative;
        }
        let mut segments = self.segments.clone();
        segments.extend(relative.segments);
        Self { absolute: self.absolute, segments }
    }

    /// The same path with every `..` resolved against the segment before it, without looking at any file system,
    /// so symbolic links are not followed. `..` cannot climb above `/`; a relative path keeps its leading `..`.
    #[must_use]
    pub fn normalize(&self) -> VfsPath {
        let mut segments: Vec<OsString> = Vec::new();
        for segment in &self.segments {
            if segment != PARENT {
                segments.push(segment.clone());
            } else if segments.last().is_some_and(|last| last != PARENT) {
                segments.pop();
            } else if !self.absolute {
                segments.push(segment.clone());
            }
        }
        Self { absolute: self.absolute, segments }
    }

    /// The path without its last segment; `None` for `/` and the empty path.
    pub fn parent(&self) -> Option<VfsPath> {
        if self.segments.is_empty() {
            return None;
        }
        let mut segments = self.segments.clone();
        segments.pop();
        Some(Self { absolute: self.absolute, segments })
    }

    /// The last segment, unless it is `..`.
    pub fn file_name(&self) -> Option<&OsStr> {
        self.segments.last().map(OsString::as_os_str).filter(|name| *name != OsStr::new(PARENT))
    }

    /// The segments in order.
    pub fn segments(&self) -> impl Iterator<Item = &OsStr> {
        self.segments.iter().map(OsString::as_os_str)
    }

    /// This path, then each parent.
    pub fn ancestors(&self) -> impl Iterator<Item = VfsPath> {
        std::iter::successors(Some(self.clone()), VfsPath::parent)
    }

    /// Whether `base` is this path or a leading part of it, by whole segments.
    pub fn starts_with(&self, base: &VfsPath) -> bool {
        self.absolute == base.absolute && self.segments.starts_with(&base.segments)
    }

    /// The relative path left after `base`.
    pub fn strip_prefix(&self, base: &VfsPath) -> Option<VfsPath> {
        self.starts_with(base)
            .then(|| Self { absolute: false, segments: self.segments[base.segments.len()..].to_vec() })
    }

    /// The path with its last segment replaced by `name`.
    pub fn with_file_name(&self, name: &str) -> VfsPath {
        let mut segments = self.segments.clone();
        segments.pop();
        segments.extend(name.split(SEPARATOR).map(OsString::from));
        Self::from_segments(self.absolute, segments)
    }

    /// The path with `suffix` appended to its last segment.
    pub fn with_suffix(&self, suffix: &str) -> VfsPath {
        let mut segments = self.segments.clone();
        match segments.last_mut() {
            Some(last) => last.push(suffix),
            None => segments.push(OsString::from(suffix)),
        }
        Self { absolute: self.absolute, segments }
    }

    /// The `/`-separated text, with non-UTF-8 bytes replaced.
    pub fn to_string_lossy(&self) -> Cow<'_, str> {
        let mut text = String::new();
        if self.absolute {
            text.push(SEPARATOR);
        }
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 {
                text.push(SEPARATOR);
            }
            text.push_str(&segment.to_string_lossy());
        }
        Cow::Owned(text)
    }
}

impl From<&str> for VfsPath {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl From<&String> for VfsPath {
    fn from(text: &String) -> Self {
        Self::new(text)
    }
}

impl From<&VfsPath> for VfsPath {
    fn from(path: &VfsPath) -> Self {
        path.clone()
    }
}

impl From<String> for VfsPath {
    fn from(text: String) -> Self {
        Self::new(&text)
    }
}

impl fmt::Display for VfsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_lossy())
    }
}

impl fmt::Debug for VfsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VfsPath({:?})", self.to_string_lossy())
    }
}

impl Serialize for VfsPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.segments.iter().any(|segment| segment.to_str().is_none()) {
            return Err(ser::Error::custom("the path is not valid UTF-8"));
        }
        serializer.serialize_str(&self.to_string_lossy())
    }
}

impl<'de> Deserialize<'de> for VfsPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests;
