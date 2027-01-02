//! How a server's checks stand: one `checks` question through `porthmos-node bridge`. The report names each check, its
//! group and its state, not what it tries, so nothing here can change one (see `silence`).

use porthmos_api::checks::{self, Report};
use porthmos_client::{Failure, account};
use porthmos_exec::Exec;

use crate::probe::{Node, client};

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
    ask(exec).await.unwrap_or_else(Checks::from)
}

async fn ask(exec: &dyn Exec) -> Result<Checks, Failure> {
    let question = checks::Message::Checks { subject: account(exec).await? };
    // `encode` refuses a name that is empty, too long or holds a control character.
    let question = checks::encode(&question).map_err(|_| Failure::NoAnswer)?;
    let answer = client(exec).ask(Some(checks::CAPABILITY), &question).await?;
    // `decode` holds the count and the texts to their bounds.
    match checks::decode(&answer) {
        Ok(checks::Message::ChecksReport { report }) => Ok(report.map_or(Checks::NotYet, Checks::Read)),
        _ => Err(Failure::NoAnswer),
    }
}

impl From<Failure> for Checks {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Node(why) => Checks::Node(why.into()),
            Failure::NotOffered => Checks::NotOffered,
            Failure::Refused(code) => Checks::Refused(code),
            Failure::NoAnswer => Checks::NoAnswer,
        }
    }
}

#[cfg(test)]
mod tests;
