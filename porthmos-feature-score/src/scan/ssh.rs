//! `sshd -T`: the settings sshd would apply, one `name value` per line. `Match` blocks are not applied to it.

use std::collections::HashMap;

use super::section;
use crate::{Area, AreaReport, Finding, Problem, Reason, Severity, State};

/// OpenSSH's default is 6.
const AUTH_TRIES: u32 = 6;
const ALGORITHM_LISTS: [&str; 3] = ["ciphers", "macs", "kexalgorithms"];

/// Broken or long deprecated. SHA-1 MACs are left out: OpenSSH still offers one by default.
fn weak(name: &str) -> bool {
    name.ends_with("-cbc")
        || name.starts_with("arcfour")
        || name.contains("md5")
        || (name.starts_with("diffie-hellman-") && name.ends_with("-sha1"))
}

pub(super) fn read(answer: &str) -> AreaReport {
    let unknown = |reason| AreaReport::unknown(Area::Ssh, reason);
    let Some(lines) = section(answer, "ssh") else {
        return unknown(Reason::Unreadable);
    };
    if lines.contains(&"porthmos:no-access") {
        return unknown(Reason::SshNeedsRoot);
    }
    let settings: HashMap<&str, &str> = lines.iter().filter_map(|line| line.split_once(' ')).collect();
    // These are always printed; without them this is not the output of `sshd -T`.
    let (Some(&root), Some(&password), Some(&empty)) =
        (settings.get("permitrootlogin"), settings.get("passwordauthentication"), settings.get("permitemptypasswords"))
    else {
        return unknown(Reason::Unreadable);
    };
    let on = |name: &str| settings.get(name) == Some(&"yes");
    let mut findings = Vec::new();
    let mut add = |severity, problem| findings.push(Finding { severity, problem });
    if empty == "yes" {
        add(Severity::Critical, Problem::EmptyPasswords);
    }
    if root == "yes" {
        add(Severity::High, Problem::RootLogin);
    }
    if password == "yes" {
        add(Severity::Medium, Problem::PasswordLogin);
    } else if on("kbdinteractiveauthentication") && on("usepam") {
        add(Severity::Medium, Problem::KeyboardPassword);
    }
    if let Some(tries) = settings.get("maxauthtries").and_then(|v| v.parse::<u32>().ok())
        && tries > AUTH_TRIES
    {
        add(Severity::Low, Problem::ManyAuthTries(tries));
    }
    let old: Vec<String> = ALGORITHM_LISTS
        .iter()
        .filter_map(|key| settings.get(key))
        .flat_map(|list| list.split(','))
        .filter(|name| weak(name))
        .map(str::to_string)
        .collect();
    if !old.is_empty() {
        add(Severity::Medium, Problem::WeakAlgorithms(old));
    }
    AreaReport { area: Area::Ssh, state: State::Checked, findings, read: settings.len(), jobs: Vec::new() }
}
