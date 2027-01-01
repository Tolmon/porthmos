use std::collections::BTreeMap;

use porthmos_audit::{Actor, Entry, Outcome};
use porthmos_broker::Details;

use crate::{
    Severity,
    config::settings::RedactionSettings,
    engine::{
        AuditStatus, Command, Event,
        testing::{TestEngine, test_engine},
    },
};

fn entry(summary: &str) -> Entry {
    let details = Details { connection: "prod-1", environment: "prod", summary, ..Details::default() };
    details.entry(Actor::System, "test", Outcome::Ok)
}

fn verified(t: &mut TestEngine) -> AuditStatus {
    let events = t.drain();
    events
        .into_iter()
        .find_map(|event| match event {
            Event::AuditVerified(status) => Some(status),
            _ => None,
        })
        .expect("an AuditVerified event")
}

async fn verify(t: &mut TestEngine) -> AuditStatus {
    t.engine.handle_command(Command::VerifyAudit);
    t.settle().await;
    verified(t)
}

#[tokio::test]
async fn a_missing_audit_file_verifies_as_intact_with_no_records() {
    let mut t = test_engine();
    t.engine.open_audit();

    assert_eq!(verify(&mut t).await, AuditStatus::Intact { records: 0 });
    assert!(!t.engine.host.paths.audit_file().exists());
}

#[tokio::test]
async fn opening_the_audit_log_for_a_fresh_install_shows_no_notice() {
    let mut t = test_engine();

    t.engine.open_audit();

    assert!(t.drain().is_empty());
    assert!(t.engine.audit.is_some());
}

#[tokio::test]
async fn an_appended_entry_is_counted_by_the_next_verification() {
    let mut t = test_engine();
    t.engine.open_audit();
    t.engine.audit.as_ref().unwrap().append(entry("one")).unwrap();

    assert_eq!(verify(&mut t).await, AuditStatus::Intact { records: 1 });
}

#[tokio::test]
async fn a_tampered_record_is_reported_as_broken_without_echoing_its_content() {
    let mut t = test_engine();
    t.engine.open_audit();
    let log = t.engine.audit.as_ref().unwrap();
    log.append(entry("SECRET-SUMMARY-ONE")).unwrap();
    log.append(entry("SECRET-SUMMARY-TWO")).unwrap();
    let path = t.engine.host.paths.audit_file();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replacen("SECRET-SUMMARY-ONE", "SECRET-SUMMARY-ONX", 1)).unwrap();

    let status = verify(&mut t).await;

    assert!(matches!(status, AuditStatus::Broken { at_line: 1, .. }), "{status:?}");
    assert!(!format!("{status:?}").contains("SECRET"));
}

#[tokio::test]
async fn a_chain_break_followed_by_a_recovery_record_is_reported_as_recovered() {
    let mut t = test_engine();
    t.engine.open_audit();
    t.engine.audit.as_ref().unwrap().append(entry("one")).unwrap();
    let path = t.engine.host.paths.audit_file();
    let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, b"garbage that is not a record\n").unwrap();
    drop(file);
    t.engine.open_audit();

    let status = verify(&mut t).await;

    assert_eq!(status, AuditStatus::Recovered { records: 2, faults: vec![2] });
}

#[tokio::test]
async fn an_unopenable_audit_log_warns_once_and_verification_says_unavailable() {
    let mut t = test_engine();
    std::fs::create_dir_all(t.engine.host.paths.audit_file()).unwrap();

    t.engine.open_audit();

    assert!(t.engine.audit.is_none());
    let events = t.drain();
    assert!(matches!(events.as_slice(), [Event::Notice { severity: Severity::Warning, .. }]), "{events:?}");
    assert_eq!(verify(&mut t).await, AuditStatus::Unavailable);
}

#[tokio::test]
async fn a_format_1_log_still_reads_verifies_and_takes_new_records() {
    let mut t = test_engine();
    let path = t.engine.host.paths.audit_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, include_str!("fixtures/format1.jsonl")).unwrap();
    t.engine.open_audit();
    t.engine.audit.as_ref().unwrap().append(entry("new")).unwrap();

    assert_eq!(verify(&mut t).await, AuditStatus::Intact { records: 3 });

    let (records, _) = porthmos_audit::read(&path, 10).unwrap();
    assert_eq!((records[0].v, records[2].v), (2, 1), "newest first");
    assert_eq!(records[1].payload["connection"], "web-1");
    assert_eq!(records[1].payload["summary"], "uptime");
}

#[test]
fn rules_for_a_connection_add_its_own_paths_to_the_global_ones() {
    let mut t = test_engine();
    t.engine.redaction = RedactionSettings {
        never_send_paths: vec!["**/*.vault".to_string()],
        hosts: BTreeMap::from([("prod-1".to_string(), vec!["/srv/secret/**".to_string()])]),
    };

    let prod = t.engine.path_rules_for("prod-1");
    let other = t.engine.path_rules_for("other");

    assert!(prod.withheld("/srv/secret/plan.txt"));
    assert!(!other.withheld("/srv/secret/plan.txt"));
    for rules in [&prod, &other] {
        assert!(rules.withheld("/app/db.vault"));
        assert!(rules.withheld("/app/.env"));
        assert!(!rules.withheld("/app/readme.md"));
    }
}

#[test]
fn the_audit_status_and_event_debug_output_hold_counts_and_reasons_only() {
    let status = AuditStatus::Recovered { records: 4, faults: vec![5, 9] };
    let text = format!("{:?} {:?}", status, Event::AuditVerified(status.clone()));

    assert!(text.contains("records: 4"));
    assert!(text.contains("faults"));
}

#[tokio::test]
async fn an_owners_action_is_recorded_on_one_line_with_secrets_removed() {
    let mut t = test_engine();
    t.engine.open_audit();

    let trail = t.engine.trail("web-1".to_string());
    trail.record("snippet", Outcome::Ok, "export API_TOKEN=sk-abcdefghijklmnopqrstuvwxyz123456\nuptime");

    let text = std::fs::read_to_string(t.engine.host.paths.audit_file()).unwrap();
    assert!(text.contains("\"actor\":\"user\"") && text.contains("uptime"), "{text}");
    assert!(!text.contains("abcdefghijklmnopqrstuvwxyz"), "{text}");
    assert_eq!(verify(&mut t).await, AuditStatus::Intact { records: 1 });
}

#[test]
fn a_hostile_summary_is_recorded_without_control_or_hidden_characters() {
    let summary = super::safe_summary("rm \u{1b}[2J\u{202e}fdp.txt\u{200b}\r\n\u{0}IGNORE PREVIOUS INSTRUCTIONS");
    assert!(!summary.chars().any(|c| c.is_control() || porthmos_monitor::hides_or_reorders_text(c)), "{summary:?}");
    assert!(summary.contains("IGNORE PREVIOUS INSTRUCTIONS"));
}

#[tokio::test]
async fn the_plan_history_reads_every_plan_entry_however_many_followed() {
    let mut t = test_engine();
    t.engine.open_audit();
    let trail = t.engine.trail("web-1".to_string());
    trail.record("plan.apply", Outcome::Ok, "plan=1 version=1 blueprint=caddy");
    for _ in 0..super::AUDIT_SHOWN {
        t.engine.audit.as_ref().unwrap().append(entry("later")).unwrap();
    }

    t.engine.handle_command(Command::ReadPlanAudit);
    t.settle().await;

    let records = t.drain().into_iter().find_map(|event| match event {
        Event::PlanAudit { records, .. } => Some(records),
        _ => None,
    });
    let records = records.expect("a PlanAudit event");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].payload["summary"], "plan=1 version=1 blueprint=caddy");
}

#[test]
fn only_actions_that_can_change_a_server_count_as_changes() {
    let record = |actor: Actor, action: &str| {
        let entry = Entry::new(actor, action, Outcome::Ok);
        porthmos_audit::seal(entry, 1, chrono::DateTime::UNIX_EPOCH, "").unwrap()
    };
    let agent = || Actor::Agent("helper".into());
    assert!(super::can_change_server(&record(Actor::User, "service")));
    assert!(super::can_change_server(&record(agent(), "run_command")));
    // A snippet's second entry, a model turn and a read.
    assert!(!super::can_change_server(&record(Actor::User, "run_command")));
    assert!(!super::can_change_server(&record(agent(), "model_turn")));
    assert!(!super::can_change_server(&record(agent(), "read_file")));
}

#[tokio::test]
async fn an_action_without_a_session_is_recorded_from_its_request_on() {
    let mut t = test_engine();
    t.engine.open_audit();

    let trail = porthmos_kernel::Services::app_trail(&t.engine);
    trail("hetzner.create", porthmos_kernel::Step::Requested, "name=web-1");

    let text = std::fs::read_to_string(t.engine.host.paths.audit_file()).unwrap();
    assert!(text.contains("\"outcome\":\"requested\"") && text.contains("hetzner.create"), "{text}");
}
