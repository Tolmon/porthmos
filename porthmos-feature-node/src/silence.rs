//! Silencing checks: one `silence_check` through `porthmos-node bridge` for each, which changes only when the silence
//! ends. The message is written here: the pinned `porthmos-api` does not hold it yet.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, SecondsFormat};
use porthmos_api::{MAX_MESSAGE_BYTES, Message, decode};
use porthmos_exec::{Command, CommandOutput, Exec};
use porthmos_ops::Subject;
use serde_json::{Value, json};

use crate::probe::{Node, bridge, greeting, read, run};

/// What a Node advertises when it answers `silence_check`.
const CAPABILITY: &str = "silence";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    Hour,
    Day,
    /// The most a Node takes.
    Week,
}

impl Length {
    pub const ALL: [Length; 3] = [Length::Hour, Length::Day, Length::Week];

    pub fn duration(self) -> Duration {
        let hours = match self {
            Length::Hour => 1,
            Length::Day => 24,
            Length::Week => 7 * 24,
        };
        Duration::from_secs(hours * 3600)
    }
}

/// Why a check is not known to be silenced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The Node cannot silence: it needs an update.
    NotOffered,
    /// No Node that could be asked.
    Node(Node),
    /// The Node refused; only its code.
    Refused(String),
    /// Nothing that says it was done came back. It may have been.
    NoAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Silence {
    /// Checks the Node said it silenced, of `total`.
    pub applied: usize,
    pub total: usize,
    /// In milliseconds since the Unix epoch, by the server's clock.
    pub until: u64,
    /// What stopped it; `None` when every check is silenced.
    pub failure: Option<Failure>,
}

/// Silences the checks `names` for `length`, stopping at the first that is not confirmed.
pub async fn silence(exec: &dyn Exec, names: &[String], length: Length) -> Silence {
    let mut done = Silence { applied: 0, total: names.len(), until: 0, failure: None };
    done.failure = apply(exec, names, length, &mut done).await.err();
    done
}

fn unreachable() -> Failure {
    Failure::Node(Node::Unreachable)
}

async fn text(exec: &dyn Exec, command: Command) -> Result<String, Failure> {
    let output = run(exec, command, &[]).await.ok_or_else(unreachable)?;
    let text = String::from_utf8(output.stdout).map_err(|_| Failure::NoAnswer)?;
    Ok(text.trim_end_matches('\n').to_string())
}

async fn apply(exec: &dyn Exec, names: &[String], length: Length, done: &mut Silence) -> Result<(), Failure> {
    let account = text(exec, Command::new("id").arg("-un")).await?;
    // The server's clock: the Node refuses a silence that ends too far ahead of it.
    let now: u64 = text(exec, Command::new("date").arg("+%s")).await?.parse().map_err(|_| Failure::NoAnswer)?;
    let end = now.checked_add(length.duration().as_secs()).and_then(|end| i64::try_from(end).ok());
    let end = end.and_then(|end| DateTime::from_timestamp(end, 0)).ok_or(Failure::NoAnswer)?;
    done.until = u64::try_from(end.timestamp_millis()).map_err(|_| Failure::NoAnswer)?;
    let until = end.to_rfc3339_opts(SecondsFormat::Secs, true);
    let subject = Subject::user(account);
    // The same id is never run twice.
    let started = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    for (number, name) in names.iter().enumerate() {
        let id = format!("silence-{started}-{number}");
        let question = json!({
            "type": "silence_check", "subject": &subject, "operation_id": &id, "epoch": 0,
            "name": name, "until": &until,
        });
        let mut input = greeting().ok_or(Failure::NoAnswer)?;
        input.extend(question.to_string().into_bytes());
        input.push(b'\n');
        let output = run(exec, bridge(), &input).await.ok_or_else(unreachable)?;
        confirmed(&output, &id)?;
        done.applied += 1;
    }
    Ok(())
}

/// Only a `check_silenced` of our own operation says it was done.
fn confirmed(output: &CommandOutput, id: &str) -> Result<(), Failure> {
    match read(output) {
        Node::Ready { .. } => {}
        node => return Err(Failure::Node(node)),
    }
    let mut lines = output.stdout.split(|byte| *byte == b'\n');
    let hello = lines.next().and_then(|line| decode(line).ok());
    if !matches!(hello, Some(Message::Hello(hello)) if hello.capabilities.iter().any(|one| one == CAPABILITY)) {
        return Err(Failure::NotOffered);
    }
    let answer = lines.next().filter(|line| line.len() <= MAX_MESSAGE_BYTES).ok_or(Failure::NoAnswer)?;
    if let Ok(Message::Refused { code, .. }) = decode(answer) {
        return Err(Failure::Refused(code));
    }
    let answer: Value = serde_json::from_slice(answer).map_err(|_| Failure::NoAnswer)?;
    if answer["type"] == "check_silenced" && answer["operation_id"] == id { Ok(()) } else { Err(Failure::NoAnswer) }
}

#[cfg(test)]
mod tests;
