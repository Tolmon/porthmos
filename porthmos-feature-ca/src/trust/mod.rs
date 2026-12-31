//! Makes a server trust the CA with the `ssh-ca` blueprint, tests a certificate login and undoes the change when
//! it fails. Certificates are added next to ordinary keys; no key is removed.
//!
//! The server holds its own undo: a timer set before the first change and stopped once the login is tested, so a
//! dropped link or a closed app leaves no untested trust behind.

use std::future::Future;

use porthmos_blueprint::{Blueprint, Checks, SSH_CA, apply, plan};
use porthmos_exec::{Command, Exec, Privilege};
use ssh_key::PublicKey;

use crate::store::valid_name;

const INPUTS: &str = "/etc/porthmos/ssh-ca";
const BEFORE: &str = "/etc/porthmos/ssh-ca.before";
const CONFIG: &str = "/etc/ssh/sshd_config.d/50-porthmos-ca.conf";
const UNDO: &str = "/etc/porthmos/ssh-ca.undo";
/// What sshd read before the change.
const APPLIED: &str = "/etc/porthmos/ssh-ca.applied";
const APPLIED_CONF: &str = "/etc/porthmos/ssh-ca.applied.conf";
const SSHD_FILES: &str = "/etc/ssh/porthmos";
const UNIT: &str = "porthmos-ssh-ca-undo";
/// Far longer than applying and one test login take.
const UNDO_AFTER_SECONDS: u32 = 300;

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
    /// Who may log in to the account.
    pub users: &'a [String],
    /// The owner, who takes over accounts that still list roles.
    pub me: &'a str,
    /// Every serial revoked so far.
    pub serials: &'a [u64],
}

/// Adds serials to the server's `$i/revoked`, keeping what it lists. The blueprint builds the list sshd reads.
fn add_revoked(serials: &[u64]) -> String {
    if serials.is_empty() {
        return String::new();
    }
    let new: String = serials.iter().map(|serial| format!(" '{serial}'")).collect();
    // awk ends a last line that has no newline, which would run into the next serial.
    format!(
        "n=$i/revoked.new\n\
         : > \"$n\"; [ ! -e \"$i/revoked\" ] || awk 1 \"$i/revoked\" > \"$n\"\n\
         printf '%s\\n'{new} >> \"$n\"\n\
         sort -u -o \"$n\" \"$n\"; chmod 644 \"$n\"; mv \"$n\" \"$i/revoked\""
    )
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

/// Line endings are normalised: a Windows checkout of the crate can carry CRLF, which the parser refuses.
fn blueprint() -> Result<Blueprint, String> {
    Blueprint::parse(&SSH_CA.replace("\r\n", "\n")).map_err(|error| error.to_string())
}

async fn run_blueprint(exec: &dyn Exec) -> Result<(), String> {
    let blueprint = blueprint()?;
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

/// Writes the blueprint's inputs. Other accounts that list roles, as versions before 2 of the blueprint did, are
/// given to the owner, whose certificates were the only ones there were; their names are printed.
fn write_inputs(trust: &Trust<'_>) -> String {
    let Trust { ca_key, recovery_key, account, users, me, serials } = trust;
    let revoked = add_revoked(serials);
    let user = porthmos_ca::USER_PREFIX;
    let role = porthmos_ca::ROLE_PREFIX;
    let principals: String = users.iter().map(|name| format!(" '{user}{name}'")).collect();
    format!(
        "set -e; umask 022; i={INPUTS}\n\
         install -d -m 755 /etc/porthmos \"$i\" \"$i/principals\"\n\
         printf '%s\\n' '{ca_key}' > \"$i/ca.pub\"\n\
         printf '%s\\n' '{recovery_key}' > \"$i/recovery.pub\"\n\
         for p in \"$i\"/principals/*; do\n\
         [ -f \"$p\" ] && grep -q '^{role}' \"$p\" || continue\n\
         printf '%s\\n' '{user}{me}' > \"$p\"\n\
         [ \"${{p##*/}}\" = '{account}' ] || echo \"${{p##*/}}\"\n\
         done\n\
         printf '%s\\n'{principals} > \"$i/principals/{account}\"\n\
         chmod 644 \"$i/ca.pub\" \"$i/recovery.pub\" \"$i/principals/{account}\"\n\
         {revoked}"
    )
}

/// Writes the script that puts back what the server had before (the blueprint's inputs, and its trust or the lack
/// of it) and sets the timer that runs it.
///
/// shortcut: the timer does not survive a reboot; the script then runs at the next attempt to trust the server.
fn arm_undo(trusted_before: bool) -> Result<String, String> {
    let again: String = if trusted_before {
        // Copied back, not applied again: the blueprint of this version refuses the inputs of an older one.
        format!(
            "[ ! -e {APPLIED} ] || {{ rm -rf {SSHD_FILES} && mv {APPLIED} {SSHD_FILES}; }} || exit 1\n\
             if [ -e {APPLIED_CONF} ]; then\n\
             r=$(awk 'tolower($1) == \"revokedkeys\" {{ print $2 }}' {APPLIED_CONF})\n\
             [ -z \"$r\" ] || [ -e \"$r\" ] || ssh-keygen -kqf \"$r\" /dev/null || exit 1\n\
             mv {APPLIED_CONF} {CONFIG} || exit 1\n\
             fi\n\
             /usr/sbin/sshd -t && {{ ! systemctl is-active -q ssh || systemctl reload ssh; }}"
        )
    } else {
        let blueprint = blueprint()?;
        let reverse = blueprint.steps().iter().filter_map(|step| step.reverse.clone()).collect::<Vec<_>>().join("\n");
        // Nothing to reverse when the step refused or rolled itself back.
        format!("[ ! -e {CONFIG} ] || {{\n{reverse}\n}}")
    };
    Ok(format!(
        "set -e; umask 077; install -d -m 755 /etc/porthmos\n\
         cat > {UNDO} <<'PORTHMOS_UNDO'\n\
         rm -f {UNDO}\n\
         rm -rf {INPUTS} && {{ [ ! -e {BEFORE} ] || mv {BEFORE} {INPUTS}; }} || exit 1\n\
         {again}\n\
         PORTHMOS_UNDO\n\
         systemctl reset-failed {UNIT}.timer {UNIT}.service 2>/dev/null || true\n\
         systemd-run --quiet --collect --unit={UNIT} --on-active={UNDO_AFTER_SECONDS} \
         --timer-property=AccuracySec=1s /bin/sh {UNDO}"
    ))
}

/// Keeps the change, unless the server has already taken it back.
fn disarm_undo() -> String {
    format!(
        "systemctl is-active -q {UNIT}.timer && systemctl stop {UNIT}.timer || \
         {{ echo 'the server has already undone the change' >&2; exit 1; }}\n\
         rm -rf {UNDO} {BEFORE} {APPLIED} {APPLIED_CONF} || echo 'a backup stays on the server' >&2"
    )
}

/// Runs the undo now instead of waiting for the timer.
async fn undo(exec: &dyn Exec) -> Result<(), String> {
    root(exec, format!("systemctl stop {UNIT}.timer 2>/dev/null; [ ! -e {UNDO} ] || sh {UNDO}")).await.map(drop)
}

#[derive(Debug, PartialEq, Eq)]
pub enum TrustError {
    /// The server lists another CA key, which writing ours would cut off.
    OtherAuthority,
    /// An earlier change was never tested and the server has yet to undo it.
    Pending,
    /// Nothing was left changed.
    Undone(String),
    /// The change failed and could not be taken back now. The server's timer may still do it.
    NotUndone(String),
    /// The server does not trust this authority.
    NotTrusted,
}

/// Backs up what the server has, after undoing an earlier change that was never tested. Returns whether sshd was
/// set to trust the authority.
async fn prepare(exec: &dyn Exec, ca_key: &str) -> Result<bool, TrustError> {
    let blob = ca_key.split(' ').nth(1).unwrap_or_default();
    let seen = root(
        exec,
        format!(
            "set -e; ! systemctl is-active -q {UNIT}.timer {UNIT}.service || {{ echo pending; exit 0; }}\n\
             [ ! -e {UNDO} ] || sh {UNDO} >&2\n\
             [ ! -e {INPUTS}/ca.pub ] || [ \"$(awk '{{print $2}}' {INPUTS}/ca.pub)\" = '{blob}' ] || \
             {{ echo other; exit 0; }}\n\
             rm -rf {BEFORE} {APPLIED} {APPLIED_CONF}; [ ! -e {INPUTS} ] || cp -a {INPUTS} {BEFORE}\n\
             [ ! -e {SSHD_FILES} ] || cp -a {SSHD_FILES} {APPLIED}\n\
             [ ! -e {CONFIG} ] || {{ cp -p {CONFIG} {APPLIED_CONF}; echo trusted; }}"
        ),
    )
    .await
    .map_err(TrustError::Undone)?;
    match seen.trim() {
        "other" => Err(TrustError::OtherAuthority),
        "pending" => Err(TrustError::Pending),
        seen => Ok(seen == "trusted"),
    }
}

/// Sets the undo timer, writes the inputs with `change`, applies the blueprint and calls `login`. Any failure is
/// undone over `exec`, or by the server's timer when `exec` is gone. Returns what `change` printed.
async fn guarded<Login>(
    exec: &dyn Exec, trusted_before: bool, change: String, login: Login,
) -> Result<String, TrustError>
where
    Login: Future<Output = Result<(), String>>,
{
    let outcome = async {
        root(exec, arm_undo(trusted_before)?).await?;
        let said = root(exec, change).await?;
        run_blueprint(exec).await?;
        login.await?;
        root(exec, disarm_undo()).await?;
        Ok::<_, String>(said)
    }
    .await;
    match outcome {
        Ok(said) => Ok(said),
        Err(why) => match undo(exec).await {
            Ok(()) => Err(TrustError::Undone(why)),
            Err(undo) => Err(TrustError::NotUndone(format!("{why}\n{undo}"))),
        },
    }
}

/// Writes the inputs, applies the blueprint, then calls `login` to log in with a certificate. Returns the other
/// accounts that now list the owner instead of roles.
pub async fn trust_server<Login>(exec: &dyn Exec, trust: &Trust<'_>, login: Login) -> Result<Vec<String>, TrustError>
where
    Login: Future<Output = Result<(), String>>,
{
    // These are pasted into a root shell, so they are checked here and not only where they were typed.
    let plain = |key: &str| key_line(key).as_deref() == Some(key);
    let names = !trust.users.is_empty() && trust.users.iter().all(|name| valid_name(name)) && valid_name(trust.me);
    if !(plain(trust.ca_key) && plain(trust.recovery_key) && valid_account(trust.account) && names) {
        return Err(TrustError::Undone("not a plain key, account or user".into()));
    }
    let trusted_before = prepare(exec, trust.ca_key).await?;
    let moved = guarded(exec, trusted_before, write_inputs(trust), login).await?;
    Ok(moved.lines().map(String::from).collect())
}

/// Adds `serials` to the revocation list of a server that trusts the authority, then calls `login` to log in with
/// a certificate that is not among them. An undone change takes back the input, never the list sshd reads.
pub async fn revoke_server<Login>(
    exec: &dyn Exec, ca_key: &str, serials: &[u64], login: Login,
) -> Result<(), TrustError>
where
    Login: Future<Output = Result<(), String>>,
{
    if key_line(ca_key).as_deref() != Some(ca_key) {
        return Err(TrustError::Undone("not a plain key".into()));
    }
    if !prepare(exec, ca_key).await? {
        return Err(TrustError::NotTrusted);
    }
    let change = format!("set -e; umask 022; i={INPUTS}\n{}", add_revoked(serials));
    guarded(exec, true, change, login).await.map(drop)
}

#[cfg(test)]
mod tests;
