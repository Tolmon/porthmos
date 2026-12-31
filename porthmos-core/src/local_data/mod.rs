//! History, saved conversations and the audit log, sealed with a key kept in the system keyring.

use std::{fs, path::Path};

use anyhow::{Result, anyhow};
pub use porthmos_storage::seal::{DataKey, LocalData, Protection};
use porthmos_storage::seal::{SEALED_SUFFIX, with_suffix};

use crate::{
    Paths,
    secrets::{DataKeyFound, Secrets},
};

pub(crate) mod audit;

/// Whether anything on disk needs a key. Then a new key must never take the place of a missing one.
pub fn sealed_data(paths: &Paths) -> bool {
    let has_sealed = |dir: &Path| {
        fs::read_dir(dir).is_ok_and(|entries| {
            entries.flatten().any(|entry| entry.file_name().to_string_lossy().ends_with(SEALED_SUFFIX))
        })
    };
    has_sealed(&paths.state_dir) || has_sealed(&paths.conversations_dir()) || audit::sealed(&paths.audit_file())
}

/// `start_over` allows a new key although sealed data exists; only the owner asks for that.
pub(crate) async fn find_key(secrets: &Secrets, paths: Paths, start_over: bool) -> DataKeyFound {
    let lock = paths.state_dir.join("data-key.lock");
    secrets.data_key(lock, start_over, move || start_over || !sealed_data(&paths)).await
}

/// Renames a file nobody can read to a free `.lost` name. It is kept.
pub(crate) fn set_aside(path: &Path) -> Result<()> {
    let target = (0..1000)
        .map(|index| with_suffix(path, &format!(".lost-{index}")))
        .find(|target| !target.exists())
        .ok_or_else(|| anyhow!("too many set-aside copies of {}", path.display()))?;
    fs::rename(path, target)?;
    Ok(())
}

#[cfg(test)]
mod tests;
