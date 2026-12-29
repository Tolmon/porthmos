//! What a connection is opened with: its target, and the accounts its secrets are kept under.

use porthmos_protocol::{OptionKind, Protocol, Target};

use crate::{
    profiles::{ConnectionEntry, ConnectionSource, PASSWORD_MARKER},
    secrets::{SecretField, SecretKey, Secrets},
};

pub fn profile_account(name: &str, marker: &str) -> String {
    let field = if marker == PASSWORD_MARKER { SecretField::Password } else { SecretField::Option(marker.to_string()) };
    SecretKey::Profile { name: name.to_string(), field }.account()
}

pub fn ssh_account(alias: &str) -> String {
    SecretKey::SshHost { alias: alias.to_string() }.account()
}

pub fn secret_account(entry: &ConnectionEntry) -> String {
    match entry.source {
        ConnectionSource::SshConfig => ssh_account(&entry.name),
        _ => profile_account(&entry.name, PASSWORD_MARKER),
    }
}

pub fn secret_option_keys(protocol: &dyn Protocol, entry: &ConnectionEntry) -> Vec<&'static str> {
    if entry.source == ConnectionSource::SshConfig {
        return Vec::new();
    }
    protocol
        .connection_form()
        .options
        .iter()
        .filter(|field| field.kind == OptionKind::Secret)
        .map(|field| field.key)
        .collect()
}

pub fn bare_target(entry: &ConnectionEntry, secret_keys: &[&str]) -> Target {
    let mut target = entry.target();
    target.password = None;
    target.options.retain(|key, _| !secret_keys.contains(&key.as_str()));
    target
}

pub async fn secured_target(entry: &ConnectionEntry, secret_keys: &[&'static str], secrets: &Secrets) -> Target {
    let mut target = bare_target(entry, secret_keys);
    target.password =
        secrets.lookup(&secret_account(entry), entry.saved_password).await.map(|secret| secret.to_string());
    for key in secret_keys {
        let saved = entry.in_keyring.iter().any(|marker| marker == key);
        if let Some(secret) = secrets.lookup(&profile_account(&entry.name, key), saved).await {
            target.options.insert(key.to_string(), secret.to_string());
        }
    }
    target
}
