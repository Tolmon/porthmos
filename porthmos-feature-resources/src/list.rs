//! The one command and the reading of its answer. All of the answer is untrusted text.

use std::collections::BTreeMap;
use std::time::Duration;

use porthmos_exec::{Command, Exec};
use porthmos_manifest::{ManifestId, Owner};
use tokio::time::timeout;

/// A server that says nothing must not hold a place in a search for ever.
const TIMEOUT: Duration = Duration::from_secs(60);

/// More than this is refused rather than shown in part.
pub const MAX_CONTAINERS: usize = 1000;

/// The labels that say Porthmos installed a container, and for which manifest entry.
const PROJECT: &str = "io.porthmos.project";
const ENVIRONMENT: &str = "io.porthmos.environment";
const APP: &str = "io.porthmos.app";

/// Labels that other managers put on what they run.
const MANAGED_ELSEWHERE: [&str; 4] =
    ["com.docker.compose.project", "com.docker.swarm.service.name", "io.kubernetes.pod.name", "PODMAN_SYSTEMD_UNIT"];

/// Sent to `sh -s`. Every field is written as JSON, so a name or a label cannot forge a column or a line.
/// `sudo -n` is the fallback the containers page also uses; it never asks for a password.
const SCRIPT: &str = r#"export LC_ALL=C
command -v docker >/dev/null 2>&1 || { echo porthmos:no-docker; exit 0; }
D=docker
if ! $D ps -q >/dev/null 2>&1; then
  if sudo -n docker ps -q >/dev/null 2>&1; then D='sudo -n docker'
  else echo porthmos:no-access; exit 0; fi
fi
ids=$($D ps -aq --no-trunc) || exit 1
[ -n "$ids" ] || exit 0
$D inspect --type container --format '{{json .Name}}	{{json .Config.Image}}	{{json .State.Status}}	{{json .Config.Labels}}' $ids
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub name: String,
    pub image: String,
    /// Docker's word: `running`, `exited` and so on.
    pub state: String,
    pub owner: Owner,
}

/// Why there is no list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NotConnected,
    NoDocker,
    NoAccess,
    TooMany,
    /// The command failed, or its answer could not be read.
    Unreadable,
}

pub(crate) async fn list(exec: &dyn Exec) -> Result<Vec<Container>, Refusal> {
    let command = Command::new("sh").arg("-s");
    let ran = timeout(TIMEOUT, exec.run_with_input(&command, SCRIPT.as_bytes())).await;
    let output = ran.map_err(|_| Refusal::Unreadable)?.map_err(|_| Refusal::Unreadable)?;
    if output.status != Some(0) {
        return Err(Refusal::Unreadable);
    }
    parse(&String::from_utf8_lossy(&output.stdout))
}

pub(crate) fn parse(text: &str) -> Result<Vec<Container>, Refusal> {
    match text.trim_end() {
        "porthmos:no-docker" => return Err(Refusal::NoDocker),
        "porthmos:no-access" => return Err(Refusal::NoAccess),
        _ => {}
    }
    let mut found = Vec::new();
    for line in text.lines() {
        if found.len() == MAX_CONTAINERS {
            return Err(Refusal::TooMany);
        }
        // A line that cannot be read fails the whole list: a part of it must not pass for all of it.
        found.push(container(line).ok_or(Refusal::Unreadable)?);
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

fn container(line: &str) -> Option<Container> {
    let mut fields = line.split('\t');
    let mut text = || serde_json::from_str::<String>(fields.next()?).ok();
    let (name, image, state) = (text()?, text()?, text()?);
    let labels = fields.next()?;
    let owner = serde_json::from_str::<Option<BTreeMap<String, String>>>(labels)
        .map_or(Owner::Unknown, |labels| owner(&labels.unwrap_or_default()));
    let name = name.strip_prefix('/').map(str::to_string).unwrap_or(name);
    fields.next().is_none().then_some(Container { name, image, state, owner })
}

/// Porthmos's own labels win; an incomplete or malformed set of them is [`Owner::Unknown`], never a guess.
/// Anyone who can start a container can set them, so they are a claim: nothing may change a server on their
/// strength alone.
fn owner(labels: &BTreeMap<String, String>) -> Owner {
    let ours = [PROJECT, ENVIRONMENT, APP].map(|key| labels.get(key));
    if ours.iter().any(Option::is_some) {
        let valid = |text: &&String| {
            (1..=63).contains(&text.len())
                && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        return match ours.map(|value| value.filter(valid).cloned()) {
            [Some(project), Some(environment), Some(name)] => {
                Owner::Porthmos(ManifestId { project, environment, name })
            }
            _ => Owner::Unknown,
        };
    }
    if MANAGED_ELSEWHERE.iter().any(|key| labels.contains_key(*key)) { Owner::Other } else { Owner::Discovered }
}

#[cfg(test)]
mod tests;
