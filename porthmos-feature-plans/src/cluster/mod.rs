//! A k3s cluster as one plan: the server, then on each agent the settings it joins with and the agent itself.
//!
//! The join token is read from the server only when the step that writes it runs, goes to the agent on
//! standard input, and is kept nowhere.

use std::sync::Arc;

use porthmos_blueprint::{Blueprint, K3S_AGENT, K3S_SERVER};
use porthmos_error::Error;
use porthmos_exec::{Command, CommandOutput, CommandStream, Exec, ExecError, Invocation, Privilege};
use porthmos_vfs::async_trait;
use zeroize::Zeroizing;

/// The name of the plan, as the audit log and the history have it.
pub const NAME: &str = "k3s-cluster";
/// Runs on the server, as root, for each agent that joins.
pub const READ_TOKEN: &str = "cat /var/lib/rancher/k3s/server/node-token";
/// Runs on the server, as root, once the cluster is up.
pub const LIST_NODES: &str = "/usr/local/bin/k3s kubectl get nodes --no-headers";

/// The part of a plan that runs one blueprint on one server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub connection: String,
    pub blueprint: Box<Blueprint>,
    /// Its one step gets the join token of the first part's server as its input.
    pub takes_token: bool,
}

/// One node as the server lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub status: String,
    pub roles: String,
    pub version: String,
}

/// An IPv4 address or a host name: it becomes part of a command.
pub fn is_address(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 253
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        && !text.starts_with('-')
}

/// The step that tells an agent where the server is and how to join. Settings already in the file are kept.
fn join(address: &str) -> Result<Blueprint, Error> {
    let line = format!("server: https://{address}:6443");
    Blueprint::parse(&format!(
        r#"format = 1
name = "k3s-join"
version = 1

[[steps]]
id = "k3s-join"
title = "Write the server's address and the join token to /etc/rancher/k3s/config.yaml"
root = true
check = '''
f=/etc/rancher/k3s/config.yaml
grep -qxF '{line}' "$f" 2>/dev/null && grep -q '^toke[n]: .' "$f"'''
action = '''
f=/etc/rancher/k3s/config.yaml
if grep -qE '^(server|token|token-file):' "$f" 2>/dev/null; then echo "Refusing: $f already has a server or a token; it was not changed." >&2; exit 1; fi
IFS= read -r t && [ -n "$t" ] || {{ echo 'Refusing: no join token arrived.' >&2; exit 1; }}
umask 077
mkdir -p /etc/rancher/k3s && touch "$f" && chmod 600 "$f" || exit 1
[ -z "$(tail -c 1 "$f")" ] || echo >> "$f"
printf '%s\n%s: %s\n' '{line}' token "$t" >> "$f"'''
verify = '''
[ "$(stat -c %a /etc/rancher/k3s/config.yaml)" = 600 ]'''
reverse = '''
f=/etc/rancher/k3s/config.yaml
grep -qxF '{line}' "$f" && sed -i -e '\|^{line}$|d' -e '/^toke[n]:/d' "$f" || exit 1
[ -s "$f" ] || rm "$f"'''
"#
    ))
}

/// The parts of a new cluster: `server` first, then each of `agents`, which reach it at `address`.
pub fn cluster(server: &str, address: &str, agents: &[String]) -> Result<Vec<Part>, Error> {
    let distinct = agents.iter().enumerate().all(|(at, agent)| agent != server && !agents[..at].contains(agent));
    if agents.is_empty() || !distinct || !is_address(address) {
        return Err(Error::new("plans.cluster_invalid"));
    }
    let part = |connection: &str, blueprint: Blueprint, takes_token| Part {
        connection: connection.into(),
        blueprint: Box::new(blueprint),
        takes_token,
    };
    let join = join(address)?;
    let agent = Blueprint::parse(&K3S_AGENT.replace("\r\n", "\n"))?;
    let mut parts = vec![part(server, Blueprint::parse(&K3S_SERVER.replace("\r\n", "\n"))?, false)];
    for name in agents {
        parts.push(part(name, join.clone(), true));
        parts.push(part(name, agent.clone(), false));
    }
    Ok(parts)
}

pub(crate) fn nodes(listing: &str) -> Vec<Node> {
    listing
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace().map(String::from);
            let (name, status, roles) = (words.next()?, words.next()?, words.next()?);
            let version = words.nth(1)?;
            Some(Node { name, status, roles, version })
        })
        .collect()
}

/// An agent's connection that gives `action` the server's join token on standard input.
pub(crate) struct WithToken {
    pub inner: Arc<dyn Exec>,
    pub server: Arc<dyn Exec>,
    pub action: String,
}

impl WithToken {
    async fn token(&self, command: &Command) -> Result<Option<Zeroizing<Vec<u8>>>, ExecError> {
        if !matches!(&command.invocation, Invocation::Shell(line) if *line == self.action) {
            return Ok(None);
        }
        let output = self.server.run(&Command::shell(READ_TOKEN).privilege(Privilege::Root)).await?;
        let token = Zeroizing::new(output.stdout);
        if output.status != Some(0) || token.is_empty() {
            return Err(Error::new("plans.no_join_token"));
        }
        Ok(Some(token))
    }
}

#[async_trait]
impl Exec for WithToken {
    async fn run_with_input(&self, command: &Command, input: &[u8]) -> Result<CommandOutput, ExecError> {
        let token = self.token(command).await?;
        self.inner.run_with_input(command, token.as_deref().map_or(input, |token| token)).await
    }

    async fn open_stream(&self, command: &Command, input: &[u8]) -> Result<CommandStream, ExecError> {
        let token = self.token(command).await?;
        self.inner.open_stream(command, token.as_deref().map_or(input, |token| token)).await
    }
}

#[cfg(test)]
mod tests;
