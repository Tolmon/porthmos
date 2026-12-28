use std::{io, path::PathBuf};

use porthmos_vfs::VfsPath;

#[cfg(any(windows, test))]
mod problem;

#[cfg(any(windows, test))]
pub(crate) use problem::path_problem;

#[cfg(unix)]
/// Like [`to_os_path`](crate::to_os_path), but fails with [`io::ErrorKind::InvalidInput`] for a path that this
/// platform cannot express as written.
pub fn checked_os_path(path: &VfsPath) -> io::Result<PathBuf> {
    Ok(super::to_os_path(path))
}

#[cfg(windows)]
/// Like [`to_os_path`](crate::to_os_path), but fails with [`io::ErrorKind::InvalidInput`] for a path that this
/// platform cannot express as written.
pub fn checked_os_path(path: &VfsPath) -> io::Result<PathBuf> {
    match path_problem(path) {
        Some(message) => Err(io::Error::new(io::ErrorKind::InvalidInput, message)),
        None => Ok(super::to_os_path(path)),
    }
}
