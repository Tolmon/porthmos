use iced::Task;
use porthmos_core::{AuditStatus, Command, Envelope};
use porthmos_feature_resources::{
    Certificate, Expiry, Inspected, InventoryRefusal, Listener, Listing, Owner, Reason, Refusal, ResourcesCommand,
    State,
};

use super::view::owner;
use super::*;
use crate::features::Effect;

fn shell(active: &str) -> Shell<'static, ()> {
    Shell::new(vec!["web".into(), "db".into()], Some(active.into()), &[])
}

/// The requests a message sent to the engine.
fn sent(resources: &mut Resources, message: Message) -> Vec<(u64, String)> {
    let mut shell = shell("web");
    let _: Task<Message> = resources.update(&mut shell, message);
    let effects: Vec<Effect<()>> = shell.into_effects(|()| ());
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Command(Command::Feature(envelope)) => match envelope.payload::<ResourcesCommand>()? {
                ResourcesCommand::List { run, connection } => Some((*run, connection.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn answer(resources: &mut Resources, run: u64) {
    let listing = Listing { run, result: Err(Refusal::NoDocker) };
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, listing));
}

#[test]
fn an_answer_is_shown_only_for_the_server_and_request_it_belongs_to() {
    let mut resources = Resources::default();
    assert_eq!(sent(&mut resources, Message::Refresh), [(1, "web".to_string())]);
    assert!(resources.waiting());
    assert_eq!(sent(&mut resources, Message::Connection("db".into())), [(2, "db".to_string())]);
    answer(&mut resources, 1);
    assert!(resources.current().is_none(), "a late answer about another server");
    answer(&mut resources, 2);
    assert!(resources.current().is_some());
}

#[test]
fn a_manifest_that_stops_loading_is_dropped_and_only_a_single_choice_is_made_for_the_person() {
    let root = tempfile::tempdir().unwrap();
    let project = "format = 1\nname = \"shop\"\nhosts = [\"web1\"]\n[environments.dev]\n[environments.prod]\n";
    std::fs::write(root.path().join("project.toml"), project).unwrap();
    let mut resources = Resources::default();
    sent(&mut resources, Message::Loaded(Some(read_manifest(root.path().to_path_buf()))));
    assert_eq!((resources.environment.as_deref(), resources.host.as_deref()), (None, Some("web1")));

    std::fs::write(root.path().join("project.toml"), "format = 99\n").unwrap();
    sent(&mut resources, Message::Loaded(Some(read_manifest(root.path().to_path_buf()))));
    assert!(resources.manifest.is_none() && resources.problem.is_some());
}

#[test]
fn the_host_name_does_not_follow_to_another_server() {
    let mut resources = Resources::default();
    sent(&mut resources, Message::Refresh);
    sent(&mut resources, Message::Host("web1".into()));
    // The chosen server is closed; the page falls back to the one that is left.
    let mut only_db = Shell::new(vec!["db".into()], Some("db".into()), &[]);
    let _ = resources.update(&mut only_db, Message::Environment("dev".into()));
    assert_eq!((resources.connection.as_deref(), resources.host), (Some("db"), None));
}

#[test]
fn every_owner_has_its_own_mark_and_word() {
    let id = porthmos_feature_resources::ManifestId { project: "p".into(), environment: "e".into(), name: "n".into() };
    let all = [Owner::Porthmos(id), Owner::Discovered, Owner::Other, Owner::Unknown].map(|one| owner(&one));
    for (at, one) in all.iter().enumerate() {
        assert!(all.iter().skip(at + 1).all(|other| one.0 != other.0 && one.1 != other.1));
    }
}

fn record(seq: u64, action: &str, outcome: &str, server: &str) -> porthmos_core::AuditRecord {
    serde_json::from_value(serde_json::json!({
        "v": 2, "seq": seq, "time": "1970-01-01T00:00:00Z", "actor": "user", "action": action,
        "outcome": outcome, "payload": { "connection": server, "summary": "s" }, "prev": "", "hash": "",
    }))
    .expect("a record")
}

#[test]
fn the_history_keeps_what_was_started_on_the_chosen_server() {
    let mut history = history::History::default();
    // Newest first, as the engine reads the log.
    let records = vec![
        record(9, "plan.approve", "ok", "web"),
        record(8, "delete", "declined", "web"),
        record(7, "delete", "denied", "web"),
        record(6, "delete", "requested", "web"),
        record(5, "service", "failed", "web"),
        record(4, "service", "ok", "db"),
        record(2, "plan.apply", "ok", "web"),
        record(1, "plan.approve", "ok", "web"),
    ];
    history.read(records, AuditStatus::Intact { records: 9 });
    let seqs: Vec<u64> = history.of("web").map(|record| record.seq).collect();
    // The approval of the run that never ended stays; the one its end answers does not.
    assert_eq!(seqs, [9, 5, 2]);
    assert!(!history.locked);

    let sealed = serde_json::json!({
        "v": 2, "seq": 1, "time": "1970-01-01T00:00:00Z", "actor": "user", "action": "delete",
        "outcome": "ok", "payload": { "summary": "sealed" }, "prev": "", "hash": "",
    });
    history.read(vec![serde_json::from_value(sealed).unwrap()], AuditStatus::Intact { records: 1 });
    assert!(history.locked);
}

#[test]
fn ports_and_certificates_belong_to_the_request_and_server_they_were_read_for() {
    let mut resources = Resources::default();
    sent(&mut resources, Message::Refresh);
    let inspected = |run| Inspected { run, result: Err(InventoryRefusal::NotLinux) };
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, inspected(0)));
    assert!(resources.inspected().is_none(), "a late answer");
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, inspected(1)));
    assert!(resources.inspected().is_some() && resources.waiting(), "the containers are still on the way");
    answer(&mut resources, 1);
    assert!(!resources.waiting());
    sent(&mut resources, Message::Connection("db".into()));
    assert!(resources.inspected().is_none());
}

#[test]
fn server_text_is_cleaned_and_an_unread_part_is_said() {
    let one = Listener { port: 22, udp: false, address: "[::]".into(), program: Some("a\nb\u{202e}".into()) };
    let (title, detail) = network::port(&one);
    assert_eq!(title, "tcp 22");
    assert!(!detail.contains(['\n', '\u{202e}']), "{detail}");
    let certificate = Certificate { path: "/a\u{202e}".into(), expiry: Expiry::Expired };
    assert!(!network::certificate(&certificate).0.contains('\u{202e}'));
    assert!(network::coverage(State::Checked).is_empty());
    assert_eq!(network::coverage(State::Partial(Reason::Sockets)).len(), 2);
    assert_eq!(network::coverage(State::Unknown(Reason::NoOpenssl)).len(), 1);
}
