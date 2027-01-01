//! The systemd services that somebody set up on the server: those whose unit file is an ordinary file in
//! `/etc/systemd/system`. Distribution packages keep theirs elsewhere. All of the answer is untrusted text.

use std::time::Duration;

use porthmos_exec::{Command, Exec};
use tokio::time::timeout;

const TIMEOUT: Duration = Duration::from_secs(60);

/// More than this is refused rather than shown in part.
pub const MAX_SERVICES: usize = 500;

/// Sent to `sh -s`. The names come from the server's own glob and stay quoted in its shell, after `--`.
/// Links (masks and aliases) and templates are left out; `systemctl show` without a name would show the manager.
const SCRIPT: &str = r#"export LC_ALL=C
[ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1 || { echo porthmos:no-systemd; exit 0; }
cd /etc/systemd/system || exit 1
set --
for unit in *.service; do
  case $unit in *@.service) continue;; esac
  if [ -f "$unit" ] && [ ! -L "$unit" ]; then set -- "$@" "$unit"; fi
done
[ $# -gt 0 ] || exit 0
systemctl show --no-pager --property=Id,ActiveState,SubState -- "$@"
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    /// systemd's words: `active`, `inactive`, `failed`, and `running`, `exited`, `dead` and so on.
    pub active: String,
    pub sub: String,
}

/// Why there is no list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceRefusal {
    NoSystemd,
    TooMany,
    Unreadable,
}

pub(crate) async fn services(exec: &dyn Exec) -> Result<Vec<Service>, ServiceRefusal> {
    let command = Command::new("sh").arg("-s");
    let ran = timeout(TIMEOUT, exec.run_with_input(&command, SCRIPT.as_bytes())).await;
    let output = ran.map_err(|_| ServiceRefusal::Unreadable)?.map_err(|_| ServiceRefusal::Unreadable)?;
    if output.status != Some(0) {
        return Err(ServiceRefusal::Unreadable);
    }
    parse(&String::from_utf8_lossy(&output.stdout))
}

/// One block of `Key=value` lines for each unit, with an empty line between.
pub(crate) fn parse(text: &str) -> Result<Vec<Service>, ServiceRefusal> {
    if text.trim_end() == "porthmos:no-systemd" {
        return Err(ServiceRefusal::NoSystemd);
    }
    let mut found = Vec::new();
    for block in text.split("\n\n").filter(|block| !block.trim().is_empty()) {
        if found.len() == MAX_SERVICES {
            return Err(ServiceRefusal::TooMany);
        }
        found.push(service(block).ok_or(ServiceRefusal::Unreadable)?);
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

fn service(block: &str) -> Option<Service> {
    let (mut name, mut active, mut sub) = (None, None, None);
    for line in block.lines().filter(|line| !line.is_empty()) {
        let (key, value) = line.split_once('=')?;
        let slot = match key {
            "Id" => &mut name,
            "ActiveState" => &mut active,
            "SubState" => &mut sub,
            _ => return None,
        };
        if slot.replace(value.to_string()).is_some() {
            return None;
        }
    }
    let name = name.filter(|name| name.ends_with(".service"))?;
    Some(Service { name, active: active?, sub: sub? })
}

#[cfg(test)]
mod tests;
