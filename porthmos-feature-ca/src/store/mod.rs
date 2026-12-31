//! The files of the authority: the encrypted CA key and the log of issued serials in the config directory, the
//! device key and its certificate in the state directory.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use porthmos_ca::{CaKey, Extensions, Issued, Request};
use porthmos_storage::persist::{create_private_dir, write_atomic};
use ssh_key::{Algorithm, Certificate, LineEnding, PrivateKey, PublicKey, getrandom::SysRng, rand_core::UnwrapErr};

use crate::IssuedCertificate;

/// Shortest passphrase a new CA key is encrypted with.
pub const MIN_PASSPHRASE: usize = 12;
pub const DEFAULT_HOURS: u64 = porthmos_ca::DEFAULT_LIFETIME.as_secs() / 3600;
pub const MAX_HOURS: u64 = porthmos_ca::MAX_LIFETIME.as_secs() / 3600;
const PRIVATE_MODE: u32 = 0o600;

#[derive(Debug, Clone)]
pub struct Store {
    ca_dir: PathBuf,
    device_dir: PathBuf,
}

/// A role as servers list it, without the `porthmos-role:` prefix.
pub fn valid_role(role: &str) -> bool {
    (1..=32).contains(&role.len())
        && role.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
}

/// A user or device name, as the CA and the `ssh-ca` blueprint accept it.
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The roles of a comma-separated list, or `None` when it is empty or one of them is not a role.
pub fn parse_roles(text: &str) -> Option<Vec<String>> {
    parse_list(text, valid_role)
}

/// The users of a comma-separated list, or `None` when it is empty or one of them is not a name.
pub fn parse_users(text: &str) -> Option<Vec<String>> {
    parse_list(text, valid_name)
}

fn parse_list(text: &str, valid: fn(&str) -> bool) -> Option<Vec<String>> {
    let list: Vec<String> = text.split(',').map(str::trim).filter(|item| !item.is_empty()).map(String::from).collect();
    ((1..=32).contains(&list.len()) && list.iter().all(|item| valid(item))).then_some(list)
}

/// The name this computer's own certificates carry.
pub fn own_user() -> String {
    name_part(&std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default())
}

pub fn own_device() -> String {
    name_part(&gethostname::gethostname().to_string_lossy())
}

/// Who a certificate is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    /// The holder's public key; `None` for this computer's device key.
    pub public_key: Option<String>,
    pub user: String,
    pub device: String,
}

impl Holder {
    pub fn this_computer() -> Self {
        Self { public_key: None, user: own_user(), device: own_device() }
    }
}

/// One account of a server that trusts the authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// The connection it was set up over, and where that connection led.
    pub connection: String,
    pub host: String,
    pub port: u16,
    pub account: String,
    /// A user listed for the account, whom a test login names.
    pub user: String,
}

impl Server {
    fn line(&self) -> String {
        let Self { connection, host, port, account, user } = self;
        let plain = |text: &str| text.replace(['\t', '\n', '\r'], " ");
        format!("{}\t{}\t{port}\t{account}\t{user}\n", plain(connection), plain(host))
    }

    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split('\t');
        let mut next = || fields.next().map(String::from);
        Some(Self { connection: next()?, host: next()?, port: next()?.parse().ok()?, account: next()?, user: next()? })
    }
}

impl Store {
    pub fn new(config_dir: &Path, state_dir: &Path) -> Self {
        Self { ca_dir: config_dir.join("ca"), device_dir: state_dir.join("ca") }
    }

    fn ca_key(&self) -> PathBuf {
        self.ca_dir.join("ca_key")
    }

    pub fn issued_log(&self) -> PathBuf {
        self.ca_dir.join("issued.log")
    }

    fn revoked_log(&self) -> PathBuf {
        self.ca_dir.join("revoked.log")
    }

    fn servers_file(&self) -> PathBuf {
        self.ca_dir.join("servers")
    }

    /// The revoked users (`anna`) and devices (`bob/laptop`), sorted.
    pub fn revoked(&self) -> Result<Vec<String>> {
        let mut entries: Vec<String> = read_or_empty(&self.revoked_log())?.lines().map(String::from).collect();
        entries.sort();
        entries.dedup();
        Ok(entries)
    }

    /// Records that `user`, or only their `device`, gets no more certificates. There is no way back: a serial on a
    /// server's list stays there, so they return under another name.
    pub fn revoke(&self, user: &str, device: Option<&str>) -> Result<()> {
        if !valid_name(user) || device.is_some_and(|device| !valid_name(device)) {
            bail!("users and devices are plain names");
        }
        // It would end the owner's certificate logins, and with them the test of every later change.
        if user == own_user() && device.is_none_or(|device| device == own_device()) {
            bail!("this computer's own user cannot be revoked from it");
        }
        private_dir(&self.ca_dir)?;
        let entry = device.map_or_else(|| user.to_string(), |device| format!("{user}/{device}"));
        append(&self.revoked_log(), &format!("{entry}\n")).context("can't record the revocation")
    }

    /// The serials of every certificate issued to a revoked user or device, expired ones too: a server's clock can
    /// be behind.
    pub fn revoked_serials(&self) -> Result<Vec<u64>> {
        let revoked = self.revoked()?;
        if revoked.is_empty() {
            return Ok(Vec::new());
        }
        let issued = read_or_empty(&self.issued_log())?;
        let serials = issued.lines().filter_map(|line| {
            // The last of each: a line cut short by a crash has the next one appended to it.
            let field = |name| line.split(' ').rev().find_map(|field: &str| field.strip_prefix(name));
            let (user, device) = field("key_id=user:")?.split_once('/')?;
            is_listed(&revoked, user, device).then(|| field("serial=")?.parse().ok())?
        });
        Ok(serials.collect())
    }

    /// The accounts the desktop has set up to trust the authority.
    pub fn servers(&self) -> Result<Vec<Server>> {
        Ok(read_or_empty(&self.servers_file())?.lines().filter_map(Server::parse).collect())
    }

    pub fn remember_server(&self, server: &Server) -> Result<()> {
        let mut servers = self.servers()?;
        servers.retain(|other| {
            (&other.connection, &other.host, other.port, &other.account)
                != (&server.connection, &server.host, server.port, &server.account)
        });
        servers.push(server.clone());
        let text: String = servers.iter().map(Server::line).collect();
        private_dir(&self.ca_dir)?;
        write_atomic(&self.servers_file(), text.as_bytes(), PRIVATE_MODE).context("can't record the server")
    }

    pub fn device_key(&self) -> PathBuf {
        self.device_dir.join("device_key")
    }

    /// Named as OpenSSH looks for it next to the key.
    pub fn certificate(&self) -> PathBuf {
        self.device_dir.join("device_key-cert.pub")
    }

    pub fn test_certificate(&self) -> PathBuf {
        self.device_dir.join("test-cert.pub")
    }

    /// The CA's public key, read without the passphrase. `None` when there is no readable key.
    pub fn public_key(&self) -> Option<String> {
        let key = PrivateKey::read_openssh_file(self.ca_key()).ok()?;
        key.public_key().to_openssh().ok()
    }

    pub fn current_certificate(&self) -> Option<IssuedCertificate> {
        let text = fs::read_to_string(self.certificate()).ok()?;
        let certificate = Certificate::from_openssh(text.trim()).ok()?;
        let roles = certificate.valid_principals().iter().filter_map(|p| p.strip_prefix(porthmos_ca::ROLE_PREFIX));
        Some(IssuedCertificate {
            serial: certificate.serial(),
            roles: roles.map(String::from).collect(),
            expires: UNIX_EPOCH + Duration::from_secs(certificate.valid_before()),
        })
    }

    /// Makes the CA key. Never replaces one.
    pub fn create(&self, passphrase: &str) -> Result<()> {
        if passphrase.chars().count() < MIN_PASSPHRASE {
            bail!("the passphrase needs at least {MIN_PASSPHRASE} characters");
        }
        private_dir(&self.ca_dir)?;
        CaKey::create(&self.ca_key(), passphrase)?;
        Ok(())
    }

    pub fn unlock(&self, passphrase: &str) -> Result<CaKey> {
        Ok(CaKey::open(&self.ca_key(), passphrase)?)
    }

    /// The device's public key, making the device key the first time. It has no passphrase: `porthmos-ssh` cannot
    /// use one that does, and it is only worth something while a certificate for it is valid.
    pub(crate) fn device_public_key(&self) -> Result<String> {
        private_dir(&self.device_dir)?;
        let path = self.device_key();
        if !path.exists() {
            let key = PrivateKey::random(&mut UnwrapErr(SysRng), Algorithm::Ed25519)?;
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(PRIVATE_MODE);
            }
            options.open(&path)?.write_all(key.to_openssh(LineEnding::LF)?.as_bytes())?;
        }
        let key = PrivateKey::read_openssh_file(&path).context("can't read the device key")?;
        Ok(PublicKey::from(&key).to_openssh()?)
    }

    /// Replaces a still valid certificate of this computer that names no user, as those issued before accounts
    /// listed users do: a server set up now would refuse it.
    pub fn name_current_certificate(&self, ca: &CaKey) -> Result<()> {
        let Ok(text) = fs::read_to_string(self.certificate()) else {
            return Ok(());
        };
        let certificate = Certificate::from_openssh(text.trim()).context("can't read the certificate")?;
        if certificate.valid_principals().iter().any(|p| p.starts_with(porthmos_ca::USER_PREFIX)) {
            return Ok(());
        }
        let expires = UNIX_EPOCH + Duration::from_secs(certificate.valid_before());
        let left = expires.duration_since(SystemTime::now()).map_or(0, |left| left.as_secs());
        if let Some(current) = self.current_certificate().filter(|_| left > 0) {
            let lifetime = Duration::from_secs(left).min(porthmos_ca::MAX_LIFETIME);
            self.issue(ca, &Holder::this_computer(), &current.roles, lifetime, Some(&self.certificate()))?;
        }
        Ok(())
    }

    /// [`Store::sign`] for anyone who is not revoked.
    pub fn issue(
        &self, ca: &CaKey, holder: &Holder, roles: &[String], lifetime: Duration, into: Option<&Path>,
    ) -> Result<Issued> {
        if is_listed(&self.revoked()?, &holder.user, &holder.device) {
            bail!("{}/{} is revoked", holder.user, holder.device);
        }
        self.sign(ca, holder, roles, lifetime, into)
    }

    /// Signs a certificate and writes it to `into`, if given. Its serial is in the log before the certificate
    /// leaves this function: one that cannot be logged is not handed out.
    ///
    /// Skips the revocation record: only for the test login of this desktop, whose key is nobody else's.
    pub(crate) fn sign(
        &self, ca: &CaKey, holder: &Holder, roles: &[String], lifetime: Duration, into: Option<&Path>,
    ) -> Result<Issued> {
        let Holder { public_key, user, device } = holder;
        let public_key = match public_key {
            Some(key) => key.clone(),
            // Another name over this computer's certificate would end the owner's own logins.
            None if *user != own_user() => bail!("another user's certificate needs their public key"),
            None => self.device_public_key()?,
        };
        let wanted: Vec<&str> = roles.iter().map(String::as_str).collect();
        let issued = ca.sign(&Request {
            public_key: &public_key,
            user,
            device,
            roles: &wanted,
            lifetime,
            // A terminal and tunnels, which the desktop offers. Never the SSH agent.
            extensions: Extensions { pty: true, port_forwarding: true, agent_forwarding: false },
        })?;
        let expires = issued.expires.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let serial = issued.serial;
        let roles = roles.join(",");
        append(
            &self.issued_log(),
            &format!("{now} serial={serial} key_id=user:{user}/{device} roles={roles} expires={expires}\n"),
        )
        .context("can't log the serial")?;
        tracing::info!(serial, %roles, expires, "issued an SSH certificate");
        if let Some(into) = into {
            write_atomic(into, issued.certificate.as_bytes(), PRIVATE_MODE).context("can't write the certificate")?;
        }
        Ok(issued)
    }
}

fn append(path: &Path, line: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(PRIVATE_MODE);
    }
    let mut file = options.open(path)?;
    file.write_all(line.as_bytes())?;
    file.sync_all()
}

/// A file not written yet is empty; one that cannot be read is an error, never "nothing is revoked".
fn read_or_empty(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).with_context(|| format!("can't read {}", path.display())),
    }
}

fn is_listed(revoked: &[String], user: &str, device: &str) -> bool {
    revoked.iter().any(|entry| entry == user || entry.split_once('/') == Some((user, device)))
}

fn private_dir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() { Ok(()) } else { create_private_dir(dir) }
}

/// A user or device name the CA accepts.
fn name_part(name: &str) -> String {
    let kept: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).take(64).collect();
    if kept.is_empty() { "unknown".to_string() } else { kept }
}

#[cfg(test)]
mod tests;
