use std::{
    io::Read,
    path::{Path, PathBuf},
};

use crate::Refusal;

const MAX_KEY_BYTES: u64 = 16 * 1024;
const KINDS: [&str; 4] = ["ssh-ed25519", "ssh-rsa", "ecdsa-sha2-", "sk-"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey {
    pub path: PathBuf,
}

impl std::fmt::Display for PublicKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.path.file_name().unwrap_or_default().to_string_lossy())
    }
}

/// The `.pub` files of the folder that hold a public key.
pub(crate) fn list(folder: &Path) -> Vec<PublicKey> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut keys: Vec<PublicKey> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pub") && read(path).is_ok())
        .map(|path| PublicKey { path })
        .collect();
    keys.sort_by(|a, b| a.path.cmp(&b.path));
    keys
}

/// The key line of a public key file. A private key is never returned, so it is never uploaded.
pub(crate) fn read(path: &Path) -> Result<String, Refusal> {
    let bad = |_| Refusal::BadKey;
    let file = std::fs::File::open(path).map_err(bad)?;
    if !file.metadata().map_err(bad)?.is_file() {
        return Err(Refusal::BadKey);
    }
    let mut text = String::new();
    file.take(MAX_KEY_BYTES + 1).read_to_string(&mut text).map_err(bad)?;
    let line = text.trim();
    let public = text.len() as u64 <= MAX_KEY_BYTES
        && !line.contains(['\n', '\r'])
        && KINDS.iter().any(|kind| line.starts_with(kind))
        && line.split_whitespace().count() >= 2;
    if public { Ok(line.to_string()) } else { Err(Refusal::BadKey) }
}

/// Kind and key bytes, without the comment.
pub(crate) fn body(line: &str) -> Vec<&str> {
    line.split_whitespace().take(2).collect()
}

/// The private key `ssh` would use for this public key.
pub(crate) fn identity(public: &Path) -> Option<PathBuf> {
    Some(public.with_extension("")).filter(|private| private.is_file())
}
