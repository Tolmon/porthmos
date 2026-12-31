//! A `hello` each way through `porthmos-node bridge`, then one `discovery` question to a Node that answers it.

use std::time::Duration;

use porthmos_api::discovery::Virtualization;
use porthmos_api::{
    API_VERSIONS, EVENTS_CAPABILITY, Hello, MAX_MESSAGE_BYTES, Message, checks, control, decode, discovery, encode,
    logs, metrics, negotiate, secret, write,
};
use porthmos_exec::{Command, CommandOutput, Exec};
use porthmos_ops::Subject;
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

/// Our `hello` as the line it is sent as.
pub(crate) fn greeting() -> Option<Vec<u8>> {
    let hello = Hello::new(concat!("porthmos ", env!("CARGO_PKG_VERSION")));
    let mut line = encode(&Message::Hello(hello)).ok()?;
    line.push(b'\n');
    Some(line)
}

pub(crate) async fn run(exec: &dyn Exec, command: Command, input: &[u8]) -> Option<CommandOutput> {
    timeout(TIMEOUT, exec.run_with_input(&command, input)).await.ok()?.ok()
}

pub(crate) fn bridge() -> Command {
    Command::new("porthmos-node").arg("bridge")
}

async fn greet(exec: &dyn Exec) -> Node {
    let Some(line) = greeting() else {
        return Node::Silent;
    };
    run(exec, bridge(), &line).await.map_or(Node::Unreachable, |output| read(&output))
}

/// The Node only answers a question that claims the account it sees on its socket, so that is asked first.
async fn ask_host(exec: &dyn Exec) -> Option<Host> {
    let account = run(exec, Command::new("id").arg("-un"), &[]).await?;
    let account = String::from_utf8(account.stdout).ok()?;
    let question = discovery::Message::Discovery { subject: Subject::user(account.trim_end_matches('\n')) };
    let mut input = greeting()?;
    // `encode` refuses a name that is empty, too long or holds a control character.
    input.extend(discovery::encode(&question).ok()?);
    input.push(b'\n');
    let output = run(exec, bridge(), &input).await?;
    // The Node's `hello` comes first.
    let answer = output.stdout.split(|byte| *byte == b'\n').nth(1)?;
    if let Ok(discovery::Message::DiscoveryReport { report }) = discovery::decode(answer) {
        return Some(match report {
            None => Host::NotYet,
            Some(report) => report.virtualization.map_or(Host::NotRead, Host::Reported),
        });
    }
    match decode(answer) {
        Ok(Message::Refused { code, .. }) => Some(Host::Refused(code)),
        _ => None,
    }
}

pub(crate) fn read(output: &CommandOutput) -> Node {
    let first = output.stdout.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let message = (first.len() <= MAX_MESSAGE_BYTES).then(|| decode(first).ok()).flatten();
    match message {
        Some(Message::Hello(theirs)) => match negotiate(&API_VERSIONS, &theirs) {
            Ok(_) => {
                let has = |name: &&str| theirs.capabilities.iter().any(|capability| capability == name);
                let missing = Part::ALL.into_iter().filter(|part| !part.capabilities().iter().all(has)).collect();
                Node::Ready { version: theirs.product_version, missing, host: Host::NotOffered }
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
