//! The two commands and the reading of their answers. All of an answer is untrusted text.

use std::time::Duration;

use porthmos_exec::{Command, Exec};
use porthmos_monitor::{ParsedPorts, PortsSnapshot, SHELL_COMMAND, Token, parse_ports, ports_command};
use tokio::time::timeout;

use crate::{Refusal, Report};

mod backups;
mod certificates;
mod inventory;
mod ports;
mod ssh;

pub use inventory::{Certificate, Expiry, Inventory, Listener, Part, inventory};

const TIMEOUT: Duration = Duration::from_secs(60);

/// Sent to `sh -s`. It only reads. `sudo -n` is used to read what needs root; it never asks for a password.
const SCRIPT: &str = concat!(
    include_str!("check.sh"),
    include_str!("ssh.sh"),
    include_str!("certificates.sh"),
    "echo 'porthmos:begin backups'\nunset R\n$S sh -s <<'PORTHMOS_BACKUPS'\n",
    include_str!("backups.sh"),
    "PORTHMOS_BACKUPS\necho 'porthmos:end backups'\n",
);

async fn run(exec: &dyn Exec, command: Command, input: &[u8]) -> Option<Vec<u8>> {
    let output = timeout(TIMEOUT, exec.run_with_input(&command, input)).await.ok()?.ok()?;
    (output.status == Some(0)).then_some(output.stdout)
}

/// The listening sockets; `None` when they could not be read at all.
async fn sockets(exec: &dyn Exec) -> Result<Option<Box<PortsSnapshot>>, Refusal> {
    let token = Token::new();
    let sockets = run(exec, Command::shell(SHELL_COMMAND), ports_command(&token).as_bytes()).await;
    let parsed = sockets.map(|output| parse_ports(&output, &token));
    if matches!(parsed, Some(ParsedPorts::Unsupported { .. })) {
        return Err(Refusal::NotLinux);
    }
    Ok(match parsed {
        Some(ParsedPorts::Linux(snapshot)) => Some(snapshot),
        _ => None,
    })
}

async fn script(exec: &dyn Exec, text: &str) -> Option<String> {
    let answer = run(exec, Command::new("sh").arg("-s"), text.as_bytes()).await;
    answer.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) async fn scan(exec: &dyn Exec) -> Result<Report, Refusal> {
    let snapshot = sockets(exec).await?;
    let answer = script(exec, SCRIPT).await;
    if snapshot.is_none() && answer.is_none() {
        return Err(Refusal::Unreadable);
    }
    Ok(report(snapshot.as_deref(), answer.as_deref().unwrap_or_default()))
}

fn report(snapshot: Option<&PortsSnapshot>, answer: &str) -> Report {
    Report {
        areas: [ports::read(snapshot, answer), ssh::read(answer), certificates::read(answer), backups::read(answer)],
    }
}

/// The lines between `porthmos:begin NAME` and `porthmos:end NAME`; `None` when either mark is missing, so a cut
/// answer is never taken for a whole one.
fn section<'a>(answer: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let mut lines = answer.lines();
    let begin = format!("porthmos:begin {name}");
    lines.find(|line| *line == begin)?;
    let end = format!("porthmos:end {name}");
    let mut found = Vec::new();
    for line in lines {
        if line == end {
            return Some(found);
        }
        found.push(line);
    }
    None
}

#[cfg(test)]
mod tests;
