//! The past plans, put together from their audit entries: nothing else is stored.

use std::collections::BTreeSet;

use porthmos_core::{AuditOutcome, AuditRecord, AuditStatus};

use crate::app::audit_field as field;

/// How a past plan last ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
    Undone,
    UndoFailed,
    /// Approved, and the end never reached the log: Porthmos closed during the run.
    Unknown,
}

pub struct PastPlan {
    id: String,
    pub(crate) name: String,
    pub(crate) server: String,
    pub(crate) result: Outcome,
    /// Oldest first, so the first is the approval.
    pub(crate) entries: Vec<AuditRecord>,
}

#[derive(Default)]
pub struct History {
    /// Newest first.
    pub(crate) plans: Vec<PastPlan>,
    pub(crate) status: Option<AuditStatus>,
    /// The entries are sealed and there is no key to tell the plans apart.
    pub(crate) locked: bool,
    pub(crate) open: BTreeSet<usize>,
}

/// The id and blueprint name in `plan=ID version=N blueprint=NAME`.
fn parts(summary: &str) -> Option<(&str, &str)> {
    let (id, rest) = summary.strip_prefix("plan=")?.split_once(' ')?;
    Some((id, rest.split_once("blueprint=")?.1))
}

fn result(record: &AuditRecord) -> Outcome {
    let ok = record.outcome == AuditOutcome::Ok;
    match record.action.as_str() {
        "plan.apply" if ok => Outcome::Done,
        // A health entry is written only for a server that did not pass.
        "plan.apply" | "plan.health" => Outcome::Failed,
        "plan.revert" if ok => Outcome::Undone,
        "plan.revert" => Outcome::UndoFailed,
        _ => Outcome::Unknown,
    }
}

impl History {
    /// Takes the plan entries of the log, newest first.
    pub(crate) fn read(&mut self, records: Vec<AuditRecord>, status: AuditStatus) {
        self.status = Some(status);
        self.open.clear();
        self.plans.clear();
        self.locked = records.iter().any(|record| record.payload.get("connection").is_none());
        if self.locked {
            return;
        }
        for record in records.into_iter().rev() {
            let summary = field(&record, "summary").to_string();
            // An entry without an id is a plan of its own.
            let (id, name) = parts(&summary)
                .map_or_else(|| (format!("#{}", record.seq), summary.clone()), |(id, name)| (id.into(), name.into()));
            let server = field(&record, "connection").to_string();
            let at = self.plans.iter().position(|plan| plan.id == id && plan.server == server);
            let mut plan = match at {
                Some(at) => self.plans.remove(at),
                None => PastPlan { id, name, server, result: Outcome::Unknown, entries: Vec::new() },
            };
            plan.result = result(&record);
            plan.entries.push(record);
            // The plan with the latest entry comes first.
            self.plans.insert(0, plan);
        }
    }

    pub(crate) fn toggle(&mut self, at: usize) {
        if !self.open.remove(&at) {
            self.open.insert(at);
        }
    }
}
