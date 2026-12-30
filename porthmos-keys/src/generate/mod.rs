use ssh_key::private::RsaKeypair;
use ssh_key::{Algorithm, HashAlg, LineEnding, PrivateKey, PublicKey};
use zeroize::Zeroizing;

use crate::KeyError;

/// The type and size of a key to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyKind {
    /// Ed25519.
    Ed25519,
    /// RSA with a 3072-bit modulus.
    Rsa3072,
    /// RSA with a 4096-bit modulus.
    Rsa4096,
}

/// A freshly generated key pair. Its `Debug` form shows only the fingerprint.
pub struct GeneratedKey {
    /// The private key in OpenSSH format, wiped from memory on drop.
    pub private_openssh: Zeroizing<String>,
    /// The public key as one line, without a line break.
    pub public_line: String,
    /// The SHA-256 fingerprint, as `SHA256:...`.
    pub fingerprint: String,
}

impl std::fmt::Debug for GeneratedKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("GeneratedKey").field("fingerprint", &self.fingerprint).finish_non_exhaustive()
    }
}

/// What can be said about a public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicInfo {
    /// The key type, such as `ssh-ed25519`.
    pub algorithm: String,
    /// The SHA-256 fingerprint, as `SHA256:...`.
    pub fingerprint: String,
    /// The comment of the key; may be empty.
    pub comment: String,
}

/// Generates a key pair. The private key is encrypted when `passphrase` is given and not empty.
///
/// RSA keys take noticeably longer than Ed25519, so keep this off an async executor.
///
/// # Errors
///
/// [`KeyError::Crypto`] when generating, encrypting or encoding fails.
pub fn generate(kind: KeyKind, comment: &str, passphrase: Option<&str>) -> Result<GeneratedKey, KeyError> {
    let mut rng = rand::rng();
    let mut key = match kind {
        KeyKind::Ed25519 => PrivateKey::random(&mut rng, Algorithm::Ed25519)?,
        KeyKind::Rsa3072 => PrivateKey::from(RsaKeypair::random(&mut rng, 3072)?),
        KeyKind::Rsa4096 => PrivateKey::from(RsaKeypair::random(&mut rng, 4096)?),
    };
    key.set_comment(comment);
    let public = key.public_key().clone();
    let stored = match passphrase.filter(|phrase| !phrase.is_empty()) {
        Some(phrase) => key.encrypt(&mut rng, phrase)?,
        None => key,
    };
    Ok(GeneratedKey {
        private_openssh: stored.to_openssh(LineEnding::LF)?,
        public_line: public.to_openssh()?,
        fingerprint: public.fingerprint(HashAlg::Sha256).to_string(),
    })
}

/// Reads one OpenSSH public key line. Surrounding white space is ignored.
///
/// # Errors
///
/// [`KeyError::NotOneLine`] when the text holds a line break or another control character, [`KeyError::NotAPublicKey`] when it cannot be parsed.
pub fn parse_public(line: &str) -> Result<PublicKey, KeyError> {
    let line = line.trim();
    if line.chars().any(char::is_control) {
        return Err(KeyError::NotOneLine);
    }
    PublicKey::from_openssh(line).map_err(KeyError::NotAPublicKey)
}

/// The type, fingerprint and comment of a public key.
pub fn describe(key: &PublicKey) -> PublicInfo {
    PublicInfo {
        algorithm: key.algorithm().to_string(),
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        comment: key.comment().to_string(),
    }
}

#[cfg(test)]
mod tests;
