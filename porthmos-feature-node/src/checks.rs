//! How a server's checks stand: one `checks` question through `porthmos-node bridge`. The report names each check, its
//! group and its state, not what it tries, so nothing here can change one (see `silence`).

use porthmos_api::checks::{self, Report};
use porthmos_api::{MAX_MESSAGE_BYTES, Message, decode};
use porthmos_exec::{Command, Exec};
use porthmos_ops::Subject;

use crate::probe::{Node, Part, bridge, greeting, read, run};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checks {
    Read(Report),
    /// The Node has read none, as just after a start.
    NotYet,
    /// The Node does not answer `checks`: it needs an update.
    NotOffered,
    /// No Node that could be asked.
    Node(Node),
    /// The Node refused the question; only its code.
    Refused(String),
    /// Nothing that can be read came back.
    NoAnswer,
}

pub async fn checks(exec: &dyn Exec) -> Checks {
    ask(exec).await.unwrap_or(Checks::Node(Node::Unreachable))
}

/// `None` when a command did not run or did not end in time.
async fn ask(exec: &dyn Exec) -> Option<Checks> {
    let account = run(exec, Command::new("id").arg("-un"), &[]).await?;
    let Ok(account) = String::from_utf8(account.stdout) else {
        return Some(Checks::NoAnswer);
    };
    let question = checks::Message::Checks { subject: Subject::user(account.trim_end_matches('\n')) };
    let mut input = greeting()?;
    // `encode` refuses a name that is empty, too long or holds a control character.
    let Ok(question) = checks::encode(&question) else {
        return Some(Checks::NoAnswer);
    };
    input.extend(question);
    input.push(b'\n');
    let output = run(exec, bridge(), &input).await?;
    match read(&output) {
        Node::Ready { missing, .. } if missing.contains(&Part::Checks) => return Some(Checks::NotOffered),
        Node::Ready { .. } => {}
        node => return Some(Checks::Node(node)),
    }
    // The Node's `hello` comes first. `decode` holds the count and the texts to their bounds.
    let answer = output.stdout.split(|byte| *byte == b'\n').nth(1).unwrap_or_default();
    if answer.len() > MAX_MESSAGE_BYTES {
        return Some(Checks::NoAnswer);
    }
    Some(match checks::decode(answer) {
        Ok(checks::Message::ChecksReport { report }) => report.map_or(Checks::NotYet, Checks::Read),
        _ => match decode(answer) {
            Ok(Message::Refused { code, .. }) => Checks::Refused(code),
            _ => Checks::NoAnswer,
        },
    })
}

#[cfg(test)]
mod tests;
