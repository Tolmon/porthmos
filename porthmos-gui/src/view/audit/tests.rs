use crate::theme::palette_for;
use porthmos_core::{AuditOutcome, AuditStatus};

use super::*;
use crate::app::audit_record;

#[test]
fn a_damaged_log_is_said_in_the_error_colour() {
    let palette = palette_for(&crate::theme::ThemeSettings::default());
    for status in [
        AuditStatus::Broken { at_line: 3, reason: "r".into() },
        AuditStatus::Recovered { records: 4, faults: vec![2] },
        AuditStatus::Unavailable,
    ] {
        assert_eq!(status_color(&status, &palette), palette.err);
        assert!(!status_text(&status).starts_with("gui."), "{status:?}");
    }
    assert_eq!(status_color(&AuditStatus::Intact { records: 1 }, &palette), palette.fg_muted);
}

#[test]
fn every_outcome_has_words_and_trouble_is_red() {
    let palette = palette_for(&crate::theme::ThemeSettings::default());
    for outcome in [
        AuditOutcome::Ok,
        AuditOutcome::Failed,
        AuditOutcome::Denied,
        AuditOutcome::Cancelled,
        AuditOutcome::Approved,
        AuditOutcome::Declined,
        AuditOutcome::Requested,
    ] {
        assert!(!outcome_text(outcome).starts_with("gui."), "{outcome:?}");
    }
    assert_eq!(outcome_color(AuditOutcome::Denied, &palette), palette.err);
    let [_, _, place, action] = columns(&audit_record(1, "web"));
    assert!(place.starts_with("web"), "{place}");
    assert_eq!(action, "Run command");
}

#[test]
fn the_actor_filter_separates_your_actions_from_the_agents() {
    use porthmos_core::AuditActor;

    let mut state = crate::app::AuditState::default();
    let mut yours = audit_record(1, "web");
    yours.actor = AuditActor::User;
    state.records = vec![yours];

    state.actor = Some(AuditSide::You);
    assert_eq!(state.shown().count(), 1);
    state.actor = Some(AuditSide::Agent);
    assert_eq!(state.shown().count(), 0);
}

#[test]
fn ids_and_key_value_notes_are_shown_in_words_and_unknown_ones_are_kept() {
    let said = |action: &str, summary: &str| {
        let mut record = audit_record(1, "web");
        record.action = action.into();
        record.payload["summary"] = summary.into();
        (action_name(action), summary_text(&record))
    };

    let (name, summary) = said("plan.apply", "plan=17 version=2 blueprint=my own plan");
    assert_eq!((name.as_str(), summary.as_str()), ("Run plan", "my own plan, version 2"));
    let made = said("hetzner.create", "name=web-1 type=cx23 location=fsn1 image=ubuntu-24.04 request=ab12").1;
    assert_eq!(made, "web-1: cx23 in fsn1, ubuntu-24.04");
    assert_eq!(said("hetzner.delete", "server=7 name=web-1").1, "web-1 (server 7)");
    let trust = said("ssh_ca.trust", "account=deploy roles=operator,admin").1;
    assert_eq!(trust, "Account deploy, roles operator, admin");
    assert_eq!(said("run_command", "run_command command: df -h").1, "df -h");
    let turn = said("model_turn", "provider=p model=m messages=3 tools=2 in=10 out=5 cached=0").1;
    assert!(turn.contains("tokens in: 10") && !turn.contains('='), "{turn}");
    assert_eq!(said("result_review", "tool=read_file bytes=40").1, "Read file, 40 bytes");
    assert_eq!(said("from_the_future", "a=b"), ("from_the_future".to_string(), "a=b".to_string()));
}

#[test]
fn every_tool_the_agent_can_call_has_a_name() {
    for id in [
        "run_command",
        "write_file",
        "get_service_status",
        "plan.health",
        "plan.revert",
        "ssh_ca.trust",
        "hetzner.create",
        "hetzner.delete",
        "chain_break",
    ] {
        assert_ne!(action_name(id), id);
    }
}
