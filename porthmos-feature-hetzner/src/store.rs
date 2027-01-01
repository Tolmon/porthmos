//! The token, in one file sealed with this computer's data key. Without that key it is only kept in memory: it is
//! never written plain.

use std::path::{Path, PathBuf};

use porthmos_connections::secrets::{DATA_KEY_ACCOUNT, Secrets};
use porthmos_storage::{
    persist::{create_private_dir, write_atomic},
    seal::DataKey,
};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use crate::{Pending, PendingDelete, Refusal, Token};

const CONTEXT: &str = "hetzner";

pub(crate) struct Store {
    path: PathBuf,
    secrets: Secrets,
    /// A token that could not be written.
    unsaved: Mutex<Option<Token>>,
}

impl Store {
    pub fn new(state_dir: &Path, secrets: Secrets) -> Self {
        // Directly in the state directory: the core looks there before it would ever make a new data key.
        Self { path: state_dir.join("hetzner-token.enc"), secrets, unsaved: Mutex::new(None) }
    }

    async fn key(&self) -> Option<DataKey> {
        DataKey::from_hex(&self.secrets.lookup(DATA_KEY_ACCOUNT, true).await?)
    }

    /// The token and whether it is on disk.
    pub async fn get(&self) -> Result<Option<(Token, bool)>, Refusal> {
        if let Some(token) = self.unsaved.lock().await.clone() {
            return Ok(Some((token, false)));
        }
        if !self.path.exists() {
            return Ok(None);
        }
        let key = self.key().await.ok_or(Refusal::Locked)?;
        let plain = Zeroizing::new(key.read(&self.path, CONTEXT).map_err(|_| Refusal::Locked)?.unwrap_or_default());
        let text = std::str::from_utf8(&plain).map_err(|_| Refusal::Locked)?;
        Ok(Some((Token::new(text).ok_or(Refusal::Locked)?, true)))
    }

    pub async fn put(&self, token: Token) -> Result<(), Refusal> {
        let mut unsaved = self.unsaved.lock().await;
        let Some(key) = self.key().await else {
            // A sealed token from before would come back at the next start.
            self.remove()?;
            *unsaved = Some(token);
            return Ok(());
        };
        if let Some(folder) = self.path.parent().filter(|folder| !folder.exists()) {
            create_private_dir(folder).map_err(|_| Refusal::Locked)?;
        }
        key.write(&self.path, CONTEXT, token.0.as_bytes()).map_err(|_| Refusal::Locked)?;
        *unsaved = None;
        Ok(())
    }

    pub async fn forget(&self) -> Result<(), Refusal> {
        *self.unsaved.lock().await = None;
        self.remove()
    }

    /// The create that has no answer yet. It holds no secret.
    fn pending_path(&self) -> PathBuf {
        self.path.with_file_name("hetzner-pending.json")
    }

    fn delete_path(&self) -> PathBuf {
        self.path.with_file_name("hetzner-pending-delete.json")
    }

    pub fn pending(&self) -> Option<Pending> {
        read(&self.pending_path())
    }

    pub fn put_pending(&self, pending: &Pending) -> Result<(), Refusal> {
        self.write(&self.pending_path(), pending)
    }

    pub fn pending_delete(&self) -> Option<PendingDelete> {
        read(&self.delete_path())
    }

    pub fn put_pending_delete(&self, pending: &PendingDelete) -> Result<(), Refusal> {
        self.write(&self.delete_path(), pending)
    }

    fn write(&self, path: &Path, value: &impl serde::Serialize) -> Result<(), Refusal> {
        if let Some(folder) = self.path.parent().filter(|folder| !folder.exists()) {
            create_private_dir(folder).map_err(|_| Refusal::Unsaved)?;
        }
        let bytes = serde_json::to_vec(value).map_err(|_| Refusal::Unsaved)?;
        write_atomic(path, &bytes, 0o600).map_err(|_| Refusal::Unsaved)
    }

    /// A file that stays only asks the user to check again, so a failure is not reported.
    pub fn clear_pending(&self) {
        let _ = std::fs::remove_file(self.pending_path());
    }

    pub fn clear_pending_delete(&self) {
        let _ = std::fs::remove_file(self.delete_path());
    }

    fn remove(&self) -> Result<(), Refusal> {
        match std::fs::remove_file(&self.path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(Refusal::Locked),
            _ => Ok(()),
        }
    }
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}
