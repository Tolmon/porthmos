//! Sealing local files with the per-computer data key (AES-256-GCM).

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, RwLock},
};

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use anyhow::{Context, Result, anyhow, ensure};
use zeroize::Zeroizing;

use crate::persist::{remove_if_there, write_durable};

const HEADER: &[u8] = b"PTHE\x01";
const NONCE_BYTES: usize = 12;
const KEY_BYTES: usize = 32;
pub const SEALED_SUFFIX: &str = ".enc";

#[derive(Clone)]
pub struct DataKey(Zeroizing<[u8; KEY_BYTES]>);

impl std::fmt::Debug for DataKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DataKey(..)")
    }
}

impl DataKey {
    pub fn random() -> Result<Self> {
        let mut bytes = Zeroizing::new([0; KEY_BYTES]);
        getrandom::fill(bytes.as_mut()).map_err(|error| anyhow!("no random numbers: {error}"))?;
        Ok(Self(bytes))
    }

    /// The form kept in the keyring.
    pub fn to_hex(&self) -> Zeroizing<String> {
        Zeroizing::new(self.0.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    pub fn from_hex(text: &str) -> Option<Self> {
        if text.len() != KEY_BYTES * 2 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let mut bytes = Zeroizing::new([0; KEY_BYTES]);
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
        }
        Some(Self(bytes))
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new_from_slice(self.0.as_ref()).expect("a key of the right length")
    }

    /// `context` says what the bytes are, so one sealed file cannot stand in for another.
    pub fn seal(&self, context: &str, plain: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0; NONCE_BYTES];
        getrandom::fill(&mut nonce).map_err(|error| anyhow!("no random numbers: {error}"))?;
        let aad = [HEADER, context.as_bytes()].concat();
        let sealed = self
            .cipher()
            .encrypt(&Nonce::from(nonce), Payload { msg: plain, aad: &aad })
            .map_err(|_| anyhow!("couldn't encrypt"))?;
        Ok([HEADER, &nonce, &sealed].concat())
    }

    pub fn open(&self, context: &str, sealed: &[u8]) -> Result<Vec<u8>> {
        let rest = sealed.strip_prefix(HEADER).context("not an encrypted Porthmos file")?;
        ensure!(rest.len() > NONCE_BYTES, "the encrypted file is cut short");
        let (nonce, body) = rest.split_at(NONCE_BYTES);
        let nonce: [u8; NONCE_BYTES] = nonce.try_into().context("a short nonce")?;
        let aad = [HEADER, context.as_bytes()].concat();
        self.cipher()
            .decrypt(&Nonce::from(nonce), Payload { msg: body, aad: &aad })
            .map_err(|_| anyhow!("couldn't decrypt: wrong key or changed file"))
    }

    /// The plain contents of the sealed file, or `None` when there is none.
    pub fn read(&self, path: &Path, context: &str) -> Result<Option<Vec<u8>>> {
        match fs::read(path) {
            Ok(bytes) => self.open(context, &bytes).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Writes `plain` sealed and reads it back. A file already there that this key cannot open is left alone.
    pub fn write(&self, path: &Path, context: &str, plain: &[u8]) -> Result<()> {
        self.read(path, context).with_context(|| format!("{} was left as it is", path.display()))?;
        write_durable(path, &self.seal(context, plain)?, 0o600)?;
        ensure!(self.read(path, context)?.as_deref() == Some(plain), "{} did not read back", path.display());
        Ok(())
    }

    /// Seals a stray plain file (a damaged or half-written copy) beside itself, then removes the plain one.
    pub fn encrypt_copy(&self, path: &Path) -> Result<()> {
        // Windows refuses a file another instance is just removing; a moment later it is simply gone
        let retries = if cfg!(windows) { 50 } else { 0 };
        for _ in 0..retries {
            if self.try_encrypt_copy(path).is_ok() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.try_encrypt_copy(path)
    }

    fn try_encrypt_copy(&self, path: &Path) -> Result<()> {
        let plain = match fs::read(path) {
            Ok(plain) => plain,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let name = path.file_name().context("no file name")?.to_string_lossy().into_owned();
        let context = format!("copy:{name}");
        for index in 0..1000 {
            let target = match index {
                0 => with_suffix(path, SEALED_SUFFIX),
                _ => with_suffix(path, &format!(".{index}{SEALED_SUFFIX}")),
            };
            match self.read(&target, &context) {
                Ok(None) => self.write(&target, &context, &plain)?,
                Ok(Some(found)) if found == plain => {}
                _ => continue,
            }
            return remove_if_there(path);
        }
        Err(anyhow!("too many encrypted copies of {name}"))
    }
}

pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[derive(Debug, Clone, Default)]
pub enum Protection {
    /// No keyring and nothing sealed yet: files are kept plain.
    #[default]
    Plain,
    /// Sealed data exists and there is no key for it: new data stays in memory.
    Locked,
    Sealed(DataKey),
}

/// The protection in force, shared by everything that reads or writes local data.
#[derive(Debug, Clone, Default)]
pub struct LocalData(Arc<RwLock<Protection>>);

impl LocalData {
    pub fn new(protection: Protection) -> Self {
        Self(Arc::new(RwLock::new(protection)))
    }

    pub fn get(&self) -> Protection {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn set(&self, protection: Protection) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = protection;
    }
}

#[cfg(test)]
mod tests;
