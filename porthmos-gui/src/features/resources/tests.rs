use iced::Task;
use porthmos_core::{Command, Envelope};
use porthmos_feature_resources::{Listing, Owner, Refusal, ResourcesCommand};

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
                ResourcesCommand::Listed(_) => None,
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
    assert!(resources.current().is_some() && !resources.waiting());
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
