//! What listens and which certificates there are, as lists: the same reading the score makes, without judging it.

use porthmos_exec::Exec;
use porthmos_monitor::SocketProtocol;

use super::{certificates, ports, script, sockets};
use crate::{Refusal, State};

/// The head of the score's script and its certificate part; SSH settings and backups are not read.
const SCRIPT: &str = concat!(include_str!("check.sh"), include_str!("certificates.sh"));

/// A socket that accepts traffic. For UDP that includes a program's own socket waiting for answers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Listener {
    pub port: u16,
    pub udp: bool,
    pub address: String,
    /// The process name, when the account may see it. It is the program's own claim.
    pub program: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    Valid,
    /// Within 30 days.
    Soon,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    pub path: String,
    pub expiry: Expiry,
}

/// What was found, and how much of it: an empty `Partial` or `Unknown` part does not mean there is nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part<T> {
    pub state: State,
    pub items: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    pub ports: Part<Listener>,
    pub certificates: Part<Certificate>,
}

pub async fn inventory(exec: &dyn Exec) -> Result<Inventory, Refusal> {
    let snapshot = sockets(exec).await?;
    let answer = script(exec, SCRIPT).await;
    if snapshot.is_none() && answer.is_none() {
        return Err(Refusal::Unreadable);
    }
    let answer = answer.unwrap_or_default();
    let mut listening: Vec<Listener> = snapshot
        .iter()
        .flat_map(|snapshot| &snapshot.listening)
        .filter_map(|socket| {
            let (address, port) = socket.local.rsplit_once(':')?;
            Some(Listener {
                port: port.parse().ok()?,
                udp: socket.protocol == SocketProtocol::Udp,
                address: address.to_string(),
                program: socket.owner.as_ref().map(|(_, name)| name.clone()),
            })
        })
        .collect();
    listening.sort();
    listening.dedup();
    let ports = Part { state: ports::state(snapshot.as_deref(), &answer), items: listening };
    Ok(Inventory { ports, certificates: certificates::list(&answer) })
}
