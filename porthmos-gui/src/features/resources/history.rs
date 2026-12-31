//! What Porthmos changed on servers, read from its audit log: nothing else is stored.

use std::collections::HashSet;

use porthmos_core::{AuditOutcome, AuditRecord, AuditStatus};

use crate::app::{AuditState, audit_field as field};

#[derive(Default)]
pub struct History {
    /// Newest first, one row for each change that was started.
    records: Vec<AuditRecord>,
    /// `None` until the log has been read.
    pub(crate) status: Option<AuditStatus>,
    /// The entries are sealed and there is no key to tell the servers apart.
    pub(crate) locked: bool,
}

impl History {
    /// Takes the entries of actions that can change a server, newest first.
    pub(crate) fn read(&mut self, records: Vec<AuditRecord>, status: AuditStatus) {
        self.status = Some(status);
        self.locked = records.iter().any(|record| record.payload.get("connection").is_none());
        let log = AuditState { records, ..AuditState::default() };
        // A plan's approval says something only when no end of the run followed it.
        let mut ended = HashSet::new();
        self.records = log
            .shown()
            // Asked, declined and denied calls changed nothing.
            .filter(|record| {
                !matches!(record.outcome, AuditOutcome::Requested | AuditOutcome::Declined | AuditOutcome::Denied)
            })
            .filter(|record| {
                let plan = (field(record, "connection").to_string(), field(record, "summary").to_string());
                match record.action.as_str() {
                    "plan.apply" | "plan.revert" => {
                        ended.insert(plan);
                        true
                    }
                    "plan.approve" => !ended.remove(&plan),
                    _ => true,
                }
            })
            .cloned()
            .collect();
    }

    pub(crate) fn of<'a>(&'a self, server: &'a str) -> impl Iterator<Item = &'a AuditRecord> {
        self.records.iter().filter(move |record| field(record, "connection") == server)
    }
}
