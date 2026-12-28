use std::fmt;

use porthmos_audit::{Actor, AuditLog, Entry, Outcome};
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

impl Details<'_> {
    pub fn entry(self, actor: Actor, action: impl Into<String>, outcome: Outcome) -> Entry {
        let Details { connection, environment, summary, duration_ms, output_bytes, redactions } = self;
        Entry::new(actor, action, outcome).with_payload(json!({
            "connection": connection,
            "environment": environment,
            "summary": summary,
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
