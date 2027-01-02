use rand::rng;
use ssh_key::{HashAlg, LineEnding, PrivateKey};
use zeroize::Zeroizing;

/// The largest key file [`convert`] accepts.
pub const MAX_IMPORT_BYTES: usize = 64 * 1024;

const PPK_MARKER: &str = "PuTTY-User-Key-File-";
const PPK_NO_ENCRYPTION: &str = "Encryption: none";
const FOREIGN_PEM_MARKERS: [&str; 3] = ["BEGIN RSA PRIVATE KEY", "BEGIN EC PRIVATE KEY", "BEGIN PRIVATE KEY"];

/// Why [`convert`] refused a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImportError {
    /// The file is larger than [`MAX_IMPORT_BYTES`].
    TooLarge,
    /// The file is not a private key that can be read.
    NotAKey,
    /// A PEM private key (PKCS#1, PKCS#8 or SEC1), which is not supported.
    UnsupportedFormat,
    /// The PuTTY key is encrypted and no passphrase was given.
    NeedsPassphrase,
    /// The passphrase does not open the PuTTY key.
    WrongPassphrase,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            ImportError::TooLarge => "the key file is too large",
            ImportError::NotAKey => "not a readable private key",
            ImportError::UnsupportedFormat => "PEM private keys are not supported",
            ImportError::NeedsPassphrase => "the key needs a passphrase",
            ImportError::WrongPassphrase => "wrong passphrase",
        })
    }
}

impl std::error::Error for ImportError {}

/// A private key converted to OpenSSH format. Its `Debug` form leaves the private key out.
pub struct Imported {
    /// The private key in OpenSSH format, wiped from memory on drop.
    pub private_openssh: Zeroizing<String>,
    /// The public key as one line, without a line break.
    pub public_line: String,
    /// The SHA-256 fingerprint, as `SHA256:...`.
    pub fingerprint: String,
    /// Whether the input was a PuTTY `.ppk` file.
    pub from_putty: bool,
}

impl std::fmt::Debug for Imported {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Imported")
            .field("fingerprint", &self.fingerprint)
            .field("from_putty", &self.from_putty)
            .finish_non_exhaustive()
    }
}

fn finish(key: PrivateKey, from_putty: bool) -> Result<Imported, ImportError> {
    let public = key.public_key();
    Ok(Imported {
        public_line: public.to_openssh().map_err(|_| ImportError::NotAKey)?,
        fingerprint: public.fingerprint(HashAlg::Sha256).to_string(),
        private_openssh: key.to_openssh(LineEnding::LF).map_err(|_| ImportError::NotAKey)?,
        from_putty,
    })
}

fn from_putty(text: &str, passphrase: &str) -> Result<Imported, ImportError> {
    let encrypted = !text.lines().any(|line| line.trim() == PPK_NO_ENCRYPTION);
    if encrypted && passphrase.is_empty() {
        return Err(ImportError::NeedsPassphrase);
    }
    let supplied = (!passphrase.is_empty()).then(|| passphrase.to_string());
    let key = PrivateKey::from_ppk(text, supplied)
        .map_err(|_| if encrypted { ImportError::WrongPassphrase } else { ImportError::NotAKey })?;
    let stored = if encrypted { key.encrypt(&mut rng(), passphrase).map_err(|_| ImportError::NotAKey)? } else { key };
    finish(stored, true)
}

/// Reads a PuTTY `.ppk` or OpenSSH private key and returns it in OpenSSH format.
///
/// An encrypted PuTTY key stays encrypted with the same passphrase. An OpenSSH key is kept as it is, encrypted or not, and `passphrase` is not used.
///
/// # Errors
///
/// See [`ImportError`].
pub fn convert(bytes: &[u8], passphrase: &str) -> Result<Imported, ImportError> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(ImportError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ImportError::NotAKey)?;
    if text.trim_start().starts_with(PPK_MARKER) {
        return from_putty(text, passphrase);
    }
    if FOREIGN_PEM_MARKERS.iter().any(|marker| text.contains(marker)) {
        return Err(ImportError::UnsupportedFormat);
    }
    finish(PrivateKey::from_openssh(text).map_err(|_| ImportError::NotAKey)?, false)
}

#[cfg(test)]
mod tests;
