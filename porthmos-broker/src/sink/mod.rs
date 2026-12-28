use std::fmt;

use porthmos_audit::{Actor, AuditLog, Entry, MAX_TEXT_CHARS, Outcome};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SinkError;

impl fmt::Display for SinkError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the audit log could not be written")
    }
}

impl std::error::Error for SinkError {}

/// The payload of every entry Porthmos writes. The keys are those of format 1 records, so old and new rows read alike.
#[derive(Default)]
pub struct Details<'a> {
    pub connection: &'a str,
    pub environment: &'a str,
    pub summary: &'a str,
    pub duration_ms: u64,
    pub output_bytes: u64,
    pub redactions: u32,
}

// The log refuses a long text or a control character, and a refused entry leaves the action unrecorded. The end
// is kept because notes such as who approved it are added there.
fn fitted(text: &str) -> String {
    const TAIL: usize = 60;
    let clean: Vec<char> = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if clean.len() <= MAX_TEXT_CHARS {
        return clean.into_iter().collect();
    }
    let head = &clean[..MAX_TEXT_CHARS - TAIL - 1];
    head.iter().chain(&['…']).chain(&clean[clean.len() - TAIL..]).collect()
}

impl Details<'_> {
    pub fn entry(self, actor: Actor, action: impl Into<String>, outcome: Outcome) -> Entry {
        let Details { connection, environment, summary, duration_ms, output_bytes, redactions } = self;
        Entry::new(actor, action, outcome).with_payload(json!({
            "connection": fitted(connection),
            "environment": fitted(environment),
            "summary": fitted(summary),
            "duration_ms": duration_ms,
            "output_bytes": output_bytes,
            "redactions": redactions,
        }))
    }
}

pub trait AuditSink: Send + Sync {
    fn append(&self, entry: Entry) -> Result<(), SinkError>;
}

impl AuditSink for AuditLog {
    fn append(&self, entry: Entry) -> Result<(), SinkError> {
        AuditLog::append(self, entry).map(|_| ()).map_err(|_| SinkError)
    }
}

#[cfg(test)]
mod tests;
