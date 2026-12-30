//! What is typed into the three dialogs, and why it is not accepted yet.

use porthmos_core::{Passphrase, i18n};
use porthmos_feature_ca::store::{DEFAULT_HOURS, MAX_HOURS, MIN_PASSPHRASE, parse_roles};
use porthmos_feature_ca::trust::{key_line, valid_account};
use porthmos_feature_ca::{CaCommand, TrustRequest};

const DEFAULT_ROLE: &str = "operator";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Create,
    Issue,
    Trust,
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
        }
        self.error = None;
    }

    /// The command the dialog asks for, or the message of what is missing.
    pub fn build(&self) -> Result<CaCommand, String> {
        let passphrase = self.passphrase.clone();
        let roles = || parse_roles(&self.roles).ok_or_else(|| i18n::text("gui.ca.bad_roles"));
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
        let roles = roles()?;
        if self.kind == Kind::Issue {
            let hours = self.hours.trim().parse().ok().filter(|hours| (1..=MAX_HOURS).contains(hours));
            let hours =
                hours.ok_or_else(|| i18n::text_with("gui.ca.bad_hours", &[("count", &MAX_HOURS.to_string())]))?;
            return Ok(CaCommand::Issue { passphrase, roles, hours });
        }
        if !valid_account(&self.account) {
            return Err(i18n::text("gui.ca.bad_account"));
        }
        let recovery_key = key_line(&self.recovery_key).ok_or_else(|| i18n::text("gui.ca.bad_recovery_key"))?;
        Ok(CaCommand::Trust(Box::new(TrustRequest {
            connection: self.connection.clone(),
            account: self.account.clone(),
            roles,
            recovery_key,
            passphrase,
        })))
    }
}

#[cfg(test)]
mod tests;
