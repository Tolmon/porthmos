use chrono::{DateTime, TimeZone, Utc};
use porthmos_audit::{Actor, AuditLog, Entry, Outcome, Verdict, verify};

use super::*;

fn fixed_clock() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap()
}

fn entry(outcome: Outcome) -> Entry {
    let details = Details {
        connection: "web",
        environment: "prod",
        summary: "get_server_info",
        duration_ms: 3,
        output_bytes: 10,
        redactions: 0,
    };
    details.entry(Actor::Agent("diagnostics".to_string()), "get_server_info", outcome)
}

#[test]
fn audit_log_sink_writes_a_verifiable_chain() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("audit.jsonl");
    let log = AuditLog::open(&path, fixed_clock).unwrap();
    let sink: &dyn AuditSink = &log;
    sink.append(entry(Outcome::Requested)).unwrap();
    sink.append(entry(Outcome::Ok)).unwrap();
    assert_eq!(verify(&path).unwrap(), Verdict::Intact { records: 2 });
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("\"outcome\":\"requested\""));
    assert!(lines[1].contains("\"outcome\":\"ok\""));
}

#[test]
fn audit_log_sink_reports_a_rejected_entry_as_a_sink_error() {
    let folder = tempfile::tempdir().unwrap();
    let log = AuditLog::open(&folder.path().join("audit.jsonl"), fixed_clock).unwrap();
    let mut bad = entry(Outcome::Ok);
    bad.payload["summary"] = "line one\nline two".into();
    assert_eq!(AuditSink::append(&log, bad), Err(SinkError));
}

#[test]
fn audit_log_sink_reports_an_unwritable_file_as_a_sink_error() {
    let folder = tempfile::tempdir().unwrap();
    let blocker = folder.path().join("later-a-file");
    let log = AuditLog::open(&blocker.join("audit.jsonl"), fixed_clock).unwrap();
    std::fs::write(&blocker, b"").unwrap();
    assert_eq!(AuditSink::append(&log, entry(Outcome::Ok)), Err(SinkError));
}

#[test]
fn sink_error_says_only_that_the_log_could_not_be_written() {
    assert_eq!(SinkError.to_string(), "the audit log could not be written");
    assert_eq!(format!("{SinkError:?}"), "SinkError");
}

#[test]
fn a_long_or_odd_text_is_cut_so_the_entry_is_still_written() {
    let connection = format!("web\n{}", "x".repeat(600));
    let summary = format!("{}; outcome unknown", "y".repeat(600));
    let details = Details { connection: &connection, summary: &summary, ..Details::default() };
    let folder = tempfile::tempdir().unwrap();
    let log = AuditLog::open(&folder.path().join("audit.jsonl"), fixed_clock).unwrap();
    let record = log.append(details.entry(Actor::User, "probe", Outcome::Ok)).unwrap();
    assert!(record.payload["connection"].as_str().unwrap().starts_with("web x"));
    assert!(record.payload["summary"].as_str().unwrap().ends_with("; outcome unknown"));
}
