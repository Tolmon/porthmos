//! Makes a server trust the CA with the `ssh-ca` blueprint, tests a certificate login and undoes the change when
//! it fails. Certificates are added next to ordinary keys; no key is removed.

use std::future::Future;

use porthmos_blueprint::{Blueprint, Checks, apply, plan};
use porthmos_exec::{Command, Exec, Privilege};
use ssh_key::PublicKey;

/// shortcut: a copy of porthmos-common v0.9.2 `porthmos-blueprint/blueprints/ssh-ca.toml`, which the crate does not
/// export. Update both together, or use the crate's text once it has one.
const BLUEPRINT: &str = include_str!("../../blueprints/ssh-ca.toml");

const INPUTS: &str = "/etc/porthmos/ssh-ca";
const BEFORE: &str = "/etc/porthmos/ssh-ca.before";
const CONFIG: &str = "/etc/ssh/sshd_config.d/50-porthmos-ca.conf";

/// The plain line of one public key, without its comment: nothing in it needs quoting for a shell.
pub fn key_line(text: &str) -> Option<String> {
    let mut key = PublicKey::from_openssh(text.trim()).ok()?;
    key.set_comment("");
    key.to_openssh().ok()
}

pub fn valid_account(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
}

/// What the server is told.
pub struct Trust<'a> {
    pub ca_key: &'a str,
    pub recovery_key: &'a str,
    pub account: &'a str,
    pub roles: &'a [String],
}

/// Runs a root command, turning a failure into what it wrote to stderr.
async fn root(exec: &dyn Exec, line: String) -> Result<String, String> {
    let command = Command::shell(line).privilege(Privilege::Root);
    let output = exec.run(&command).await.map_err(|error| error.to_string())?;
    if output.status == Some(0) {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let said: String = String::from_utf8_lossy(&output.stderr).trim().chars().take(1000).collect();
    Err(said)
}

async fn run_blueprint(exec: &dyn Exec) -> Result<(), String> {
    let blueprint = Blueprint::parse(BLUEPRINT).map_err(|error| error.to_string())?;
    // The checks are this program's own file; the person approved the change in the dialog.
    let planned = plan(exec, &blueprint, Checks::Approved).await.map_err(|error| error.to_string())?;
    let report = apply(exec, &planned).await;
    for (_, outcome) in report.outcomes() {
        if let porthmos_blueprint::Outcome::Failed(error, output) = outcome {
            return Err(format!("{error}\n{}", output.text()));
        }
    }
    Ok(())
}

fn write_inputs(trust: &Trust<'_>) -> String {
    let Trust { ca_key, recovery_key, account, roles } = trust;
    let principals: String = roles.iter().map(|role| format!(" '{}{role}'", porthmos_ca::ROLE_PREFIX)).collect();
    format!(
        "set -e; umask 022; i={INPUTS}\n\
         install -d -m 755 /etc/porthmos \"$i\" \"$i/principals\"\n\
         printf '%s\\n' '{ca_key}' > \"$i/ca.pub\"\n\
         printf '%s\\n' '{recovery_key}' > \"$i/recovery.pub\"\n\
         printf '%s\\n'{principals} > \"$i/principals/{account}\"\n\
         chmod 644 \"$i/ca.pub\" \"$i/recovery.pub\" \"$i/principals/{account}\""
    )
}

/// Puts back what the server had before: the blueprint's inputs, and its trust or the lack of it.
async fn undo(exec: &dyn Exec, trusted_before: bool) -> Result<(), String> {
    root(exec, format!("rm -rf {INPUTS} && {{ [ ! -e {BEFORE} ] || mv {BEFORE} {INPUTS}; }}")).await?;
    if trusted_before {
        return run_blueprint(exec).await;
    }
    let blueprint = Blueprint::parse(BLUEPRINT).map_err(|error| error.to_string())?;
    let reverse = blueprint.steps().iter().filter_map(|step| step.reverse.clone()).collect::<Vec<_>>().join("\n");
    // Nothing to reverse when the step refused or rolled itself back.
    root(exec, format!("[ ! -e {CONFIG} ] || {{\n{reverse}\n}}")).await.map(drop)
}

#[derive(Debug, PartialEq, Eq)]
pub enum TrustError {
    /// The server lists another CA key, which writing ours would cut off.
    OtherAuthority,
    /// Nothing was left changed.
    Undone(String),
    /// The change failed and could not be taken back: the server needs a look.
    NotUndone(String),
}

/// Writes the inputs, applies the blueprint, then calls `login` to log in with a certificate. Any failure after the
/// first write is undone over `exec`, whose connection stays open meanwhile.
pub async fn trust_server<Login>(exec: &dyn Exec, trust: &Trust<'_>, login: Login) -> Result<(), TrustError>
where
    Login: Future<Output = Result<(), String>>,
{
    // These are pasted into a root shell, so they are checked here and not only where they were typed.
    let plain = |key: &str| key_line(key).as_deref() == Some(key);
    let roles = !trust.roles.is_empty() && trust.roles.iter().all(|role| crate::store::valid_role(role));
    if !(plain(trust.ca_key) && plain(trust.recovery_key) && valid_account(trust.account) && roles) {
        return Err(TrustError::Undone("not a plain key, account or role".into()));
    }
    let blob = trust.ca_key.split(' ').nth(1).unwrap_or_default();
    let seen = root(
        exec,
        format!(
            "set -e; [ ! -e {INPUTS}/ca.pub ] || [ \"$(awk '{{print $2}}' {INPUTS}/ca.pub)\" = '{blob}' ] || \
             {{ echo other; exit 0; }}\n\
             rm -rf {BEFORE}; [ ! -e {INPUTS} ] || cp -a {INPUTS} {BEFORE}\n\
             [ ! -e {CONFIG} ] || echo trusted"
        ),
    )
    .await
    .map_err(TrustError::Undone)?;
    let trusted_before = match seen.trim() {
        "other" => return Err(TrustError::OtherAuthority),
        seen => seen == "trusted",
    };

    let outcome = async {
        root(exec, write_inputs(trust)).await?;
        run_blueprint(exec).await?;
        login.await
    }
    .await;
    match outcome {
        Ok(()) => {
            if let Err(error) = root(exec, format!("rm -rf {BEFORE}")).await {
                tracing::warn!("a backup stays on the server: {error}");
            }
            Ok(())
        }
        Err(why) => match undo(exec, trusted_before).await {
            Ok(()) => Err(TrustError::Undone(why)),
            Err(undo) => Err(TrustError::NotUndone(format!("{why}\n{undo}"))),
        },
    }
}

#[cfg(test)]
mod tests;
