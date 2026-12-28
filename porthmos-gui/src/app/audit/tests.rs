use porthmos_core::{AuditOutcome, AuditRecord, AuditStatus, Command, Event};

use super::super::Message;
use crate::shortcuts::Action;
use crate::testing::Harness;
use crate::workspace::Workspace;

// `AuditRecord` cannot be built field by field outside its crate, so it is read like a line of the log.
pub(crate) fn record(seq: u64, connection: &str) -> AuditRecord {
    serde_json::from_value(serde_json::json!({
        "v": 2,
        "seq": seq,
        "time": "1970-01-01T00:00:00Z",
        "actor": "agent:assistant",
        "action": "run_command",
        "outcome": "ok",
        "payload": { "connection": connection, "environment": "", "summary": "uptime" },
        "prev": "",
        "hash": "",
    }))
    .expect("a record")
}

#[test]
fn the_page_reads_the_log_and_filters_by_connection() {
    let mut harness = Harness::new();
    harness.sent();

    harness.press(Message::ActionRequested(Action::ShowAudit));

    assert_eq!(harness.app.workspace(), Workspace::Audit);
    assert!(matches!(harness.sent().as_slice(), [Command::ReadAudit]));
    harness.feed(Event::AuditRead {
        records: vec![record(1, "web"), record(0, "db")],
        status: AuditStatus::Intact { records: 2 },
    });
    assert_eq!(harness.app.audit().connections(), ["db", "web"]);

    harness.press(Message::AuditConnectionChosen(Some("db".into())));
    assert_eq!(harness.app.audit().shown().map(|record| record.seq).collect::<Vec<_>>(), [0]);
    harness.press(Message::AuditConnectionChosen(None));
    assert_eq!(harness.app.audit().shown().count(), 2);
}

#[test]
fn the_page_filters_by_result_and_copies_what_is_shown() {
    let mut harness = Harness::new();
    harness.press(Message::ActionRequested(Action::ShowAudit));
    let mut failed = record(2, "web");
    failed.outcome = AuditOutcome::Failed;
    failed.payload["summary"] = "boom".into();
    harness
        .feed(Event::AuditRead { records: vec![record(1, "web"), failed], status: AuditStatus::Intact { records: 2 } });

    harness.press(Message::AuditOutcomeChosen(Some(AuditOutcome::Failed)));

    assert_eq!(harness.app.audit().shown().count(), 1);
    let text = harness.app.audit().shown_text();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("boom") && text.contains("run_command"), "{text}");
}

#[test]
fn a_calls_asked_and_approved_rows_fold_into_the_row_that_ends_it() {
    let mut harness = Harness::new();
    harness.press(Message::ActionRequested(Action::ShowAudit));
    let step = |seq, outcome| {
        let mut step = record(seq, "web");
        step.outcome = outcome;
        step
    };
    let mut other = record(5, "web");
    other.action = "read_file".into();
    harness.feed(Event::AuditRead {
        records: vec![
            step(1, AuditOutcome::Requested),
            step(2, AuditOutcome::Approved),
            step(3, AuditOutcome::Ok),
            step(4, AuditOutcome::Requested),
            other,
        ],
        status: AuditStatus::Intact { records: 5 },
    });

    let seqs = |harness: &Harness| harness.app.audit().shown().map(|record| record.seq).collect::<Vec<_>>();
    assert_eq!(seqs(&harness), [3, 4, 5], "a request still waiting on its answer stays");

    harness.press(Message::AuditFoldToggled);
    assert_eq!(seqs(&harness), [1, 2, 3, 4, 5]);
}
