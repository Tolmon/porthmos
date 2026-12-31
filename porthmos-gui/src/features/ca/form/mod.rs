//! What is typed into the three dialogs, and why it is not accepted yet.

use porthmos_core::{Passphrase, i18n};
use porthmos_feature_ca::store::{
    DEFAULT_HOURS, Holder, MAX_HOURS, MIN_PASSPHRASE, own_device, own_user, parse_roles, parse_users, valid_name,
};
use porthmos_feature_ca::trust::{key_line, valid_account};
use porthmos_feature_ca::{CaCommand, TrustRequest};

const DEFAULT_ROLE: &str = "operator";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Create,
    Issue,
    Trust,
    Revoke,
    /// Set the certificate's two files on a saved connection; only `connections` and `connection` are used.
    Use,
}

#[derive(Debug, Clone)]
pub enum Change {
    Passphrase(Passphrase),
    Again(Passphrase),
    Roles(String),
    Hours(String),
    Connection(String),
    Account(String),
    RecoveryKey(String),
    PublicKey(String),
    User(String),
    Device(String),
    Users(String),
}

#[derive(Debug, Clone)]
pub struct Draft {
    pub kind: Kind,
    pub passphrase: Passphrase,
    pub again: Passphrase,
    pub roles: String,
    pub hours: String,
    pub connections: Vec<String>,
    pub connection: String,
    pub account: String,
    pub recovery_key: String,
    /// Empty for this computer's own key.
    pub public_key: String,
    pub user: String,
    pub device: String,
    pub users: String,
    /// Where a revocation is sent, to show before it is.
    pub servers: Vec<String>,
    pub error: Option<String>,
}

impl Draft {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            passphrase: Passphrase::new(String::new()),
            again: Passphrase::new(String::new()),
            roles: DEFAULT_ROLE.to_string(),
            hours: DEFAULT_HOURS.to_string(),
            connections: Vec::new(),
            connection: String::new(),
            account: String::new(),
            recovery_key: String::new(),
            public_key: String::new(),
            // Who to revoke is typed, never filled in.
            user: if kind == Kind::Revoke { String::new() } else { own_user() },
            device: if kind == Kind::Revoke { String::new() } else { own_device() },
            users: own_user(),
            servers: Vec::new(),
            error: None,
        }
    }

    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Passphrase(value) => self.passphrase = value,
            Change::Again(value) => self.again = value,
            Change::Roles(value) => self.roles = value,
            Change::Hours(value) => self.hours = value,
            Change::Connection(value) => self.connection = value,
            Change::Account(value) => self.account = value,
            Change::RecoveryKey(value) => self.recovery_key = value,
            Change::PublicKey(value) => self.public_key = value,
            Change::User(value) => self.user = value,
            Change::Device(value) => self.device = value,
            Change::Users(value) => self.users = value,
        }
        self.error = None;
    }

    /// The command the dialog asks for, or the message of what is missing.
    pub fn build(&self) -> Result<CaCommand, String> {
        let passphrase = self.passphrase.clone();
        if self.kind == Kind::Create {
            if passphrase.as_str().chars().count() < MIN_PASSPHRASE {
                return Err(i18n::text_with("gui.ca.short_passphrase", &[("count", &MIN_PASSPHRASE.to_string())]));
            }
            if passphrase.as_str() != self.again.as_str() {
                return Err(i18n::text("gui.ca.passphrases_differ"));
            }
            return Ok(CaCommand::Create { passphrase });
        }
        if passphrase.as_str().is_empty() {
            return Err(i18n::text("gui.ca.no_passphrase"));
        }
        if self.kind == Kind::Revoke {
            let (user, device) = (self.user.trim().to_string(), self.device.trim());
            let device = (!device.is_empty()).then(|| device.to_string());
            if !valid_name(&user) || device.as_deref().is_some_and(|device| !valid_name(device)) {
                return Err(i18n::text("gui.ca.bad_name"));
            }
            if user == own_user() && device.as_deref().is_none_or(|device| device == own_device()) {
                return Err(i18n::text("gui.ca.revoke_self"));
            }
            return Ok(CaCommand::Revoke { passphrase, user, device });
        }
        if self.kind == Kind::Issue {
            let roles = parse_roles(&self.roles).ok_or_else(|| i18n::text("gui.ca.bad_roles"))?;
            let holder = self.holder()?;
            let hours = self.hours.trim().parse().ok().filter(|hours| (1..=MAX_HOURS).contains(hours));
            let hours =
                hours.ok_or_else(|| i18n::text_with("gui.ca.bad_hours", &[("count", &MAX_HOURS.to_string())]))?;
            return Ok(CaCommand::Issue { passphrase, holder, roles, hours });
        }
        if !valid_account(&self.account) {
            return Err(i18n::text("gui.ca.bad_account"));
        }
        let recovery_key = key_line(&self.recovery_key).ok_or_else(|| i18n::text("gui.ca.bad_recovery_key"))?;
        let users = parse_users(&self.users).ok_or_else(|| i18n::text("gui.ca.bad_users"))?;
        Ok(CaCommand::Trust(Box::new(TrustRequest {
            connection: self.connection.clone(),
            account: self.account.clone(),
            users,
            recovery_key,
            passphrase,
        })))
    }

    fn holder(&self) -> Result<Holder, String> {
        let (user, device) = (self.user.trim().to_string(), self.device.trim().to_string());
        if !valid_name(&user) || !valid_name(&device) {
            return Err(i18n::text("gui.ca.bad_name"));
        }
        let public_key = match self.public_key.trim() {
            "" if user != own_user() => return Err(i18n::text("gui.ca.need_public_key")),
            "" => None,
            pasted => Some(
                key_line(pasted)
                    .filter(|key| key.starts_with("ssh-ed25519 "))
                    .ok_or_else(|| i18n::text("gui.ca.bad_public_key"))?,
            ),
        };
        Ok(Holder { public_key, user, device })
    }
}

#[cfg(test)]
mod tests;
