mod listing;

use std::time::{SystemTime, UNIX_EPOCH};

use crate::{ErrorKind, ProtocolError, VfsPath, shell_quote};

pub use listing::{Line, parse, parse_free_space, parse_line};

const LISTING_ENVIRONMENT: &str = "TZ=UTC0 LC_ALL=C QUOTING_STYLE=literal TIME_STYLE=+%s";

fn quoted(path: &VfsPath) -> String {
    shell_quote(&path.to_string_lossy())
}

/// Lists a folder in the format [`parse`] reads.
pub fn list(dir: &VfsPath) -> String {
    let mut text = dir.to_string_lossy().into_owned();
    if !text.ends_with('/') {
        text.push('/');
    }
    format!("{LISTING_ENVIRONMENT} ls -lanL -- {}", shell_quote(&text))
}

/// Describes one path in the format [`parse_line`] reads.
pub fn stat(path: &VfsPath) -> String {
    format!("{LISTING_ENVIRONMENT} ls -ldnL -- {}", quoted(path))
}

/// Reports free space in the format [`parse_free_space`] reads.
pub fn free_space(path: &VfsPath) -> String {
    format!("LC_ALL=C df -Pk -- {}", quoted(path))
}

/// Creates one folder.
pub fn mkdir(path: &VfsPath) -> String {
    format!("mkdir -- {}", quoted(path))
}

/// Sets the modification time of something that exists.
pub fn touch(path: &VfsPath, modified: SystemTime) -> String {
    let seconds = match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => i128::from(after.as_secs()),
        Err(before) => -i128::from(before.duration().as_secs()),
    };
    format!("test -e {path} && touch -c -d @{seconds} -- {path}", path = quoted(path))
}

/// Sets permission bits.
pub fn chmod(path: &VfsPath, mode: u32) -> String {
    format!("chmod -- {:05o} {}", mode & 0o7777, quoted(path))
}

/// Removes one file or link.
pub fn remove(path: &VfsPath) -> String {
    format!("rm -- {}", quoted(path))
}

/// Removes an empty folder.
pub fn remove_dir(path: &VfsPath) -> String {
    format!("rmdir -- {}", quoted(path))
}

/// Removes a path and everything inside it.
pub fn remove_tree(path: &VfsPath) -> String {
    format!("rm -rf -- {}", quoted(path))
}

/// Renames or moves, replacing the target.
pub fn rename(from: &VfsPath, to: &VfsPath) -> String {
    format!("mv -f -- {} {}", quoted(from), quoted(to))
}

/// Prints a file from byte `offset`.
pub fn read_from(path: &VfsPath, offset: u64) -> String {
    if offset == 0 {
        format!("cat -- {}", quoted(path))
    } else {
        format!("tail -c +{} -- {}", offset + 1, quoted(path))
    }
}

/// Appends standard input to a file.
pub fn append(path: &VfsPath) -> String {
    format!("cat >> {}", quoted(path))
}

/// Replaces a file with standard input.
pub fn create(path: &VfsPath) -> String {
    format!("cat > {}", quoted(path))
}

/// The error a failed `command` means, judged from its standard error and exit status.
pub fn failure(stderr: &[u8], status: Option<u32>, path: &VfsPath, command: &str) -> ProtocolError {
    let text = String::from_utf8_lossy(stderr);
    if ["No such file or directory", "Directory nonexistent", "nonexistent directory"]
        .iter()
        .any(|hint| text.contains(hint))
    {
        return ProtocolError::new(ErrorKind::NotFound, format!("{path} not found"));
    }
    if ["Permission denied", "Operation not permitted", "Read-only file system"].iter().any(|hint| text.contains(hint))
    {
        return ProtocolError::new(ErrorKind::PermissionDenied, format!("{path}: permission denied"));
    }
    if text.contains("File exists") {
        return ProtocolError::new(ErrorKind::AlreadyExists, format!("{path} already exists"));
    }
    // these two keep the command's own message
    let kind = if text.contains("Directory not empty") {
        ErrorKind::NotEmpty
    } else if text.contains("Is a directory") {
        ErrorKind::IsADirectory
    } else {
        ErrorKind::Other
    };
    match text.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(first) => ProtocolError::new(kind, first.to_string()),
        None => {
            let exit = status.map_or_else(|| "no status".to_string(), |code| code.to_string());
            ProtocolError::new(ErrorKind::Other, format!("{command} failed (exit {exit})"))
        }
    }
}

#[cfg(test)]
mod tests;
