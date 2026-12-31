//! The kubeconfigs, one per connection, in one file sealed with this computer's data key. Without that key they are
//! only kept in memory: a kubeconfig is never written plain.

use std::{collections::BTreeMap, path::PathBuf};

use porthmos_connections::secrets::{DATA_KEY_ACCOUNT, Secrets};
use porthmos_storage::{persist::create_private_dir, seal::DataKey};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use crate::{Kubeconfig, Refusal};

const CONTEXT: &str = "kubernetes";

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    kubeconfig: Zeroizing<String>,
    /// The owner allowed what it runs and reads.
    pub allowed: bool,
}

impl Entry {
    pub fn new(kubeconfig: &Kubeconfig, allowed: bool) -> Self {
        Self { kubeconfig: kubeconfig.0.clone(), allowed }
    }

    pub fn kubeconfig(&self) -> Kubeconfig {
        Kubeconfig(self.kubeconfig.clone())
    }
}

// shortcut: entries are keyed by connection name, so a renamed connection needs its kubeconfig added again; follow
// renames when connections get stable ids.
type Entries = BTreeMap<String, Entry>;

pub(crate) struct Store {
    path: PathBuf,
    secrets: Secrets,
    /// `None` until the file was read.
    entries: Mutex<Option<(Entries, bool)>>,
}

impl Store {
    pub fn new(state_dir: &std::path::Path, secrets: Secrets) -> Self {
        // Directly in the state directory: the core looks there before it would ever make a new data key.
        Self { path: state_dir.join("kubeconfigs.enc"), secrets, entries: Mutex::new(None) }
    }

    async fn key(&self) -> Option<DataKey> {
        DataKey::from_hex(&self.secrets.lookup(DATA_KEY_ACCOUNT, true).await?)
    }

    async fn read(&self) -> Result<(Entries, bool), Refusal> {
        let key = self.key().await;
        match (self.path.exists(), key) {
            (false, key) => Ok((Entries::new(), key.is_some())),
            (true, None) => Err(Refusal::Locked),
            (true, Some(key)) => {
                let plain =
                    Zeroizing::new(key.read(&self.path, CONTEXT).map_err(|_| Refusal::Locked)?.unwrap_or_default());
                Ok((serde_json::from_slice(&plain).map_err(|_| Refusal::Locked)?, true))
            }
        }
    }

    /// The entry of a connection, and whether it is on disk.
    pub async fn get(&self, connection: &str) -> Result<Option<(Entry, bool)>, Refusal> {
        let mut held = self.entries.lock().await;
        if held.is_none() {
            *held = Some(self.read().await?);
        }
        Ok(held.as_ref().and_then(|(entries, saved)| Some((entries.get(connection)?.clone(), *saved))))
    }

    /// Changes the entry of a connection (`None` removes it). Returns whether the result is on disk.
    pub async fn put(&self, connection: &str, entry: Option<Entry>) -> Result<bool, Refusal> {
        let mut held = self.entries.lock().await;
        let mut entries = match &*held {
            Some((entries, _)) => entries.clone(),
            None => self.read().await?.0,
        };
        match entry {
            Some(entry) => entries.insert(connection.to_string(), entry),
            None => entries.remove(connection),
        };
        let saved = match self.key().await {
            Some(key) => {
                let plain = Zeroizing::new(serde_json::to_vec(&entries).map_err(|_| Refusal::Locked)?);
                if let Some(folder) = self.path.parent().filter(|folder| !folder.exists()) {
                    create_private_dir(folder).map_err(|_| Refusal::Locked)?;
                }
                key.write(&self.path, CONTEXT, &plain).map_err(|_| Refusal::Locked)?;
                true
            }
            None => false,
        };
        *held = Some((entries, saved));
        Ok(saved)
    }
}
