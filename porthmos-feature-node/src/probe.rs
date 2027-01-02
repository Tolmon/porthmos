//! A `hello` each way through `porthmos-node bridge`, then one `discovery` question to a Node that answers it.

use std::time::Duration;

use porthmos_api::discovery::Virtualization;
use porthmos_api::{EVENTS_CAPABILITY, Hello, checks, control, discovery, logs, metrics, secret, write};
use porthmos_client::{Client, Failure, Unusable, account};
use porthmos_exec::{Command, CommandOutput, Exec};
use tokio::time::timeout;

/// How long the commands beside the Node's are given.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Something a Node can do, which the desktop may need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Discovery,
    Metrics,
    Checks,
    Logs,
    Control,
    Write,
    Events,
    Secrets,
}

impl Part {
    pub const ALL: [Part; 8] = [
        Part::Discovery,
        Part::Metrics,
        Part::Checks,
        Part::Logs,
        Part::Control,
        Part::Write,
        Part::Events,
        Part::Secrets,
    ];

    fn capabilities(self) -> &'static [&'static str] {
        match self {
            Part::Discovery => &[discovery::CAPABILITY],
            Part::Metrics => &[metrics::CAPABILITY],
            Part::Checks => &[checks::CAPABILITY],
            Part::Logs => &[logs::CAPABILITY],
            Part::Control => &[control::CAPABILITY],
            Part::Write => &[write::CAPABILITY],
            Part::Events => &[EVENTS_CAPABILITY],
            Part::Secrets => &[secret::CAPABILITY, secret::LIST_CAPABILITY],
        }
    }
}

/// What was found on a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// `version` is the Node's own text: checked for length and control characters, not for truth.
    Ready {
        version: String,
        missing: Vec<Part>,
        host: Host,
    },
    /// It speaks no wire version this desktop does.
    TooOld {
        version: String,
    },
    TooNew {
        version: String,
    },
    /// No `porthmos-node` on the server.
    Absent,
    /// The account may not open the Node's socket.
    Denied,
    /// The Node answered with a refusal; only its code.
    Refused(String),
    /// The program is there and no Node answered through it.
    Silent,
    /// The command did not run or did not end in time.
    Unreachable,
}

/// What the Node said about the server it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    Reported(Virtualization),
    /// The Node does not answer `discovery`.
    NotOffered,
    /// It has no reading yet, as just after a start.
    NotYet,
    /// Its reading says nothing about virtual machines.
    NotRead,
    /// It refused the question; only its code.
    Refused(String),
    /// Nothing that can be read came back.
    NoAnswer,
}

pub async fn probe(exec: &dyn Exec) -> Node {
    let mut node = greet(exec).await;
    if let Node::Ready { missing, host, .. } = &mut node
        && !missing.contains(&Part::Discovery)
    {
        *host = ask_host(exec).await.unwrap_or(Host::NoAnswer);
    }
    node
}

pub(crate) fn client(exec: &dyn Exec) -> Client<'_, dyn Exec + '_> {
    Client::new(exec, concat!("porthmos ", env!("CARGO_PKG_VERSION")))
}

pub(crate) async fn run(exec: &dyn Exec, command: Command, input: &[u8]) -> Option<CommandOutput> {
    timeout(TIMEOUT, exec.run_with_input(&command, input)).await.ok()?.ok()
}

async fn greet(exec: &dyn Exec) -> Node {
    match client(exec).hello().await {
        Ok(theirs) => ready(theirs),
        Err(why) => why.into(),
    }
}

/// The Node only answers a question that claims the account it sees on its socket, so that is asked first.
async fn ask_host(exec: &dyn Exec) -> Option<Host> {
    let question = discovery::Message::Discovery { subject: account(exec).await.ok()? };
    // `encode` refuses a name that is empty, too long or holds a control character.
    let question = discovery::encode(&question).ok()?;
    let answer = match client(exec).ask(None, &question).await {
        Ok(answer) => answer,
        Err(Failure::Refused(code)) => return Some(Host::Refused(code)),
        Err(_) => return None,
    };
    match discovery::decode(&answer) {
        Ok(discovery::Message::DiscoveryReport { report: None }) => Some(Host::NotYet),
        Ok(discovery::Message::DiscoveryReport { report: Some(report) }) => {
            Some(report.virtualization.map_or(Host::NotRead, Host::Reported))
        }
        _ => None,
    }
}

fn ready(theirs: Hello) -> Node {
    let has = |name: &&str| theirs.capabilities.iter().any(|capability| capability == name);
    let missing = Part::ALL.into_iter().filter(|part| !part.capabilities().iter().all(has)).collect();
    Node::Ready { version: theirs.product_version, missing, host: Host::NotOffered }
}

impl From<Unusable> for Node {
    fn from(why: Unusable) -> Self {
        match why {
            Unusable::TooOld { version } => Node::TooOld { version },
            Unusable::TooNew { version } => Node::TooNew { version },
            Unusable::Absent => Node::Absent,
            Unusable::Denied => Node::Denied,
            Unusable::Refused(code) => Node::Refused(code),
            Unusable::Silent => Node::Silent,
            Unusable::Unreachable => Node::Unreachable,
        }
    }
}

#[cfg(test)]
mod tests;
