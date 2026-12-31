//! One `hello` each way through `porthmos-node bridge`.

use std::time::Duration;

use porthmos_api::{
    API_VERSIONS, EVENTS_CAPABILITY, Hello, MAX_MESSAGE_BYTES, Message, checks, control, decode, discovery, encode,
    logs, metrics, negotiate, secret, write,
};
use porthmos_exec::{Command, CommandOutput, Exec};
use tokio::time::timeout;

const TIMEOUT: Duration = Duration::from_secs(20);
/// What a shell exits with when it finds no such program.
const NOT_FOUND: u32 = 127;
/// `EACCES`, as the bridge prints it in any language: the account is not in the `porthmos` group.
const DENIED: &[u8] = b"(os error 13)";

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

pub async fn probe(exec: &dyn Exec) -> Node {
    let hello = Hello::new(concat!("porthmos ", env!("CARGO_PKG_VERSION")));
    let Ok(mut line) = encode(&Message::Hello(hello)) else {
        return Node::Silent;
    };
    line.push(b'\n');
    let command = Command::new("porthmos-node").arg("bridge");
    match timeout(TIMEOUT, exec.run_with_input(&command, &line)).await {
        Ok(Ok(output)) => read(&output),
        _ => Node::Unreachable,
    }
}

fn read(output: &CommandOutput) -> Node {
    let first = output.stdout.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let message = (first.len() <= MAX_MESSAGE_BYTES).then(|| decode(first).ok()).flatten();
    match message {
        Some(Message::Hello(theirs)) => match negotiate(&API_VERSIONS, &theirs) {
            Ok(_) => {
                let has = |name: &&str| theirs.capabilities.iter().any(|capability| capability == name);
                let missing = Part::ALL.into_iter().filter(|part| !part.capabilities().iter().all(has)).collect();
                Node::Ready { version: theirs.product_version, missing }
            }
            Err(error) if &*error.code == "api.peer_too_old" => Node::TooOld { version: theirs.product_version },
            Err(_) => Node::TooNew { version: theirs.product_version },
        },
        Some(Message::Refused { code, .. }) => Node::Refused(code),
        _ if output.status == Some(NOT_FOUND) => Node::Absent,
        _ if output.stderr.windows(DENIED.len()).any(|bytes| bytes == DENIED) => Node::Denied,
        _ => Node::Silent,
    }
}

#[cfg(test)]
mod tests;
