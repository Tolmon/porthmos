//! Login with a key and its OpenSSH user certificate, named by the `certificate_file` option.
//!
//! OpenSSH's `PerSourcePenalties` blocks an address after a few failed logins, good ones included. So a certificate
//! that can't work is refused here before anything is contacted, and one a server refused is not offered to it again.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use porthmos_vfs::{ErrorKind, ProtocolError};
use russh::{
    client::{AuthResult, Handle},
    keys::{self, Certificate, PrivateKey, PrivateKeyWithHashAlg, ssh_key::certificate::CertType},
};

use crate::{
    Target,
    client::{PorthmosHandler, rsa_hash},
    connect::cause,
    discovery::identity_path,
};

/// Server, port, user and certificate.
type Refusal = (String, u16, String, String);

// shortcut: forgotten on restart, and connections started at the same moment each get their one attempt.
static REFUSED: LazyLock<Mutex<HashSet<Refusal>>> = LazyLock::new(Mutex::default);

fn refused() -> MutexGuard<'static, HashSet<Refusal>> {
    REFUSED.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) struct Credential {
    path: PathBuf,
    key: PrivateKey,
    certificate: Certificate,
    refusal: Refusal,
}

pub(crate) struct Checked {
    pub(crate) path: PathBuf,
    identity: PathBuf,
    certificate: Certificate,
    refusal: Refusal,
}

fn unusable(target: &Target, path: &Path, reason: &str) -> ProtocolError {
    let message = format!("Can't log in to {} with the certificate {}: {reason}", target.name, path.display());
    ProtocolError::new(ErrorKind::Auth, message)
}

/// Everything about the certificate that can be checked without the private key. `None` when the target names none.
pub(crate) fn check(target: &Target) -> Result<Option<Checked>, ProtocolError> {
    let Some(path) = target.option("certificate_file") else {
        return Ok(None);
    };
    let home = std::env::home_dir();
    let path = identity_path(path, home.as_deref());
    let fail = |reason: String| unusable(target, &path, &reason);

    let identity = target.option("identity_file").ok_or_else(|| fail("no key file is set for it".to_string()))?;
    let identity = identity_path(identity, home.as_deref());
    let certificate = keys::load_openssh_certificate(&path).map_err(|err| fail(format!("can't read it: {err}")))?;
    if certificate.cert_type() != CertType::User {
        return Err(fail("it is a host certificate".to_string()));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    if now >= certificate.valid_before() {
        return Err(fail("it has expired. Get a new one".to_string()));
    }
    if now < certificate.valid_after() {
        return Err(fail("it is not valid yet. Check this computer's clock".to_string()));
    }
    let text = certificate.to_openssh().map_err(|err| fail(err.to_string()))?;
    let refusal = (target.host.clone(), target.port, target.username.clone(), text);
    if refused().contains(&refusal) {
        return Err(fail("the server already refused it. Get a new one".to_string()));
    }
    Ok(Some(Checked { path, identity, certificate, refusal }))
}

/// [`check`], and the key the certificate is for.
pub(crate) fn load(target: &Target) -> Result<Option<Credential>, ProtocolError> {
    let Some(Checked { path, identity, certificate, refusal }) = check(target)? else {
        return Ok(None);
    };
    let fail = |reason: String| unusable(target, &path, &reason);
    let key = PrivateKey::read_openssh_file(&identity)
        .map_err(|err| fail(format!("can't read the key {}: {err}", identity.display())))?;
    if key.is_encrypted() {
        return Err(fail(format!("the key {} has a passphrase, which is not supported", identity.display())));
    }
    if certificate.public_key() != key.public_key().key_data() {
        return Err(fail(format!("it belongs to another key than {}", identity.display())));
    }
    Ok(Some(Credential { path, key, certificate, refusal }))
}

impl Credential {
    /// `false` when the server took the certificate and asks for another method as well.
    pub(crate) async fn log_in(
        self, handle: &mut Handle<PorthmosHandler>, target: &Target,
    ) -> Result<bool, ProtocolError> {
        let auth = |err: anyhow::Error| ProtocolError::new(ErrorKind::Auth, cause(err));
        let key = PrivateKeyWithHashAlg::new(Arc::new(self.key), rsa_hash(handle).await.map_err(auth)?);
        let reply = handle
            .authenticate_openssh_cert(&target.username, key, self.certificate)
            .await
            .map_err(|err| auth(err.into()))?;
        match reply {
            AuthResult::Success => Ok(true),
            AuthResult::Failure { partial_success: true, .. } => Ok(false),
            AuthResult::Failure { .. } => {
                refused().insert(self.refusal);
                let message = format!(
                    "{} refused the certificate {}. Check that the server trusts its authority and lets one of its \
                     principals log in as {}, then get a new certificate",
                    target.name,
                    self.path.display(),
                    target.username
                );
                Err(ProtocolError::new(ErrorKind::Auth, message))
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
