use iced::Task;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Operation;
use iced_runtime::user_interface::{Cache, UserInterface};
use porthmos_core::{AuditStatus, Command, Envelope};
use porthmos_feature_resources::{
    Announced, AppEntry, Apps, Certificate, Container, Event, Expiry, HeldRoute, Inspected, Inventory,
    InventoryRefusal, Listener, Listing, Owner, Part, Reason, Refusal, ResourcesCommand, Routed, Routes, Service,
    State, Told, Worked, Workloads,
};

use super::view::{self, owner};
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
    assert!(resources.waiting(), "services and apps are still on the way");
    let worked = Worked { run: 1, found: None };
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, worked));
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

fn containers(run: u64, names: &[&str]) -> Listing {
    let containers = names
        .iter()
        .map(|name| Container {
            name: name.to_string(),
            image: "nginx:1".into(),
            state: "running".into(),
            owner: Owner::Discovered,
        })
        .collect();
    Listing { run, result: Ok(containers) }
}

#[test]
fn a_search_reads_a_few_servers_at_a_time_and_keeps_every_failure() {
    let open: Vec<String> = (0..6).map(|at| format!("s{at}")).chain(["s0".into()]).collect();
    let mut search = search::Search::default();
    assert!(search.start(&open).is_empty(), "no text, nothing is read");
    search.query = "Web".into();
    let first = search.start(&open);
    assert_eq!((first.len(), search.servers.len()), (search::AT_ONCE, 6));
    assert!(search.start(&open).is_empty(), "not while one runs");

    // A server gives up its place only when both of its answers are in.
    assert!(search.listed(&Listing { run: first[0].0, result: Err(Refusal::NoAccess) }).is_empty());
    assert!(search.listed(&Listing { run: first[0].0, result: Err(Refusal::NoDocker) }).is_empty(), "twice");
    assert!(search.inspected(&ports(first[0].0, vec![])).is_empty(), "the services are still on the way");
    let next = search.worked(&services(first[0].0, &[]));
    assert_eq!(next.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(), ["s4"]);
    assert_eq!(search.servers[0].containers, Some(Err(Refusal::NoAccess)));
    assert!(search.servers[0].done() && search.servers[0].failed());

    // Closing does not free the places of requests the engine still works on.
    search.close();
    search.query = "web".into();
    assert_eq!(search.start(&open).len(), 0);
    assert!(search.listed(&containers(first[1].0, &[])).is_empty());
    assert!(search.inspected(&ports(first[1].0, vec![])).is_empty());
    assert_eq!(search.worked(&Worked { run: first[1].0, found: None }).len(), 1);

    let Listing { result: Ok(found), .. } = containers(0, &["my-WEB", "db"]) else { unreachable!() };
    assert_eq!(search.matches(&found).iter().map(|one| one.name.as_str()).collect::<Vec<_>>(), ["my-WEB"]);
    search.query = "NGINX".into();
    assert_eq!(search.matches(&found).len(), 2, "the image counts too");
}

fn services(run: u64, names: &[&str]) -> Worked {
    let service = |name: &&str| Service { name: name.to_string(), active: "active".into(), sub: "running".into() };
    let services = Ok(names.iter().map(service).collect());
    Worked { run, found: Some(Workloads { services, apps: Apps::Read { entries: vec![], truncated: false } }) }
}

#[test]
fn a_search_can_be_limited_to_a_group_or_tag_of_the_open_servers() {
    let entry = |name: &str, group: Option<&str>, tags: &[&str]| {
        let target = porthmos_core::Target {
            name: name.into(),
            host: "h".into(),
            port: 22,
            username: "u".into(),
            password: None,
            options: Default::default(),
        };
        let mut entry = porthmos_core::profiles::ConnectionEntry::discovered("sftp", target);
        entry.group = group.map(str::to_string);
        entry.tags = tags.iter().map(|tag| tag.to_string()).collect();
        entry
    };
    let entries = [
        entry("web", Some("prod/eu"), &["Edge"]),
        entry("db", Some("prod"), &["edge"]),
        entry("closed", Some("lab"), &["edge"]),
    ];
    let open = vec!["web".to_string(), "db".into()];
    let found = crate::features::labels::labels(&entries, &open);
    let listed: Vec<(&str, usize)> = found.iter().map(|label| (label.name.as_str(), label.servers.len())).collect();
    assert_eq!(listed, [("prod", 2), ("prod/eu", 1), ("#Edge", 2)]);

    let mut resources = Resources::default();
    let mut tell = |message, entries: &[porthmos_core::profiles::ConnectionEntry]| {
        let mut shell: Shell<'_, ()> = Shell::new(open.clone(), None, entries);
        let _ = resources.update(&mut shell, message);
        let servers: Vec<String> = resources.search.servers.iter().map(|server| server.name.clone()).collect();
        (resources.search.scope.clone(), servers)
    };
    tell(Message::Scope(Some((false, "prod/eu".into()))), &entries);
    tell(Message::Query("x".into()), &entries);
    assert_eq!(tell(Message::Search, &entries).1, ["web"]);
    assert_eq!(tell(Message::Query("y".into()), &[]).0, None, "a label no server has is dropped");
}

#[test]
fn services_are_found_by_name() {
    let mut search = search::Search::default();
    search.query = "SHOP".into();
    let Some(Workloads { services: Ok(all), .. }) = services(0, &["shop-api.service", "cron.service"]).found else {
        unreachable!()
    };
    assert_eq!(search.services(&all).len(), 1);
}

fn listener(port: u16, program: Option<&str>) -> Listener {
    Listener { port, udp: false, address: "0.0.0.0".into(), program: program.map(str::to_string) }
}

fn ports(run: u64, items: Vec<Listener>) -> Inspected {
    let certificates = Part { state: State::Checked, items: vec![] };
    let ports = Part { state: State::Checked, items };
    Inspected { run, result: Ok(Inventory { ports, certificates }) }
}

#[test]
fn ports_are_found_by_exact_number_or_program_name() {
    let all = [listener(22, Some("SSHd")), listener(2222, None), listener(80, Some("nginx"))];
    let mut search = search::Search::default();
    let mut found = |text: &str| {
        search.query = text.into();
        let numbers: Vec<u16> = search.listeners(&all).iter().map(|one| one.port).collect();
        (numbers, search.hidden_programs(&all))
    };
    assert_eq!(found(" 22 "), (vec![22], false));
    assert_eq!(found("sshD"), (vec![22], true));
    assert_eq!(found("redis"), (vec![], true));
}

#[test]
fn a_search_asks_for_its_lists_and_leaves_the_page_alone() {
    let mut resources = Resources::default();
    assert_eq!(sent(&mut resources, Message::Refresh), [(1, "web".to_string())]);
    sent(&mut resources, Message::Query("$(reboot)".into()));
    let asked = sent(&mut resources, Message::Search);
    assert_eq!(asked.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(), ["web", "db"]);
    for (run, _) in &asked {
        answer(&mut resources, *run);
        assert!(resources.search.running(), "the ports are still on the way");
        let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, ports(*run, vec![])));
        let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, services(*run, &[])));
    }
    assert!(resources.current().is_none() && resources.inspected().is_none(), "search answers are not the page's");
    assert!(!resources.search.running());
}

fn entries() -> Vec<AppEntry> {
    serde_json::from_value(serde_json::json!([
        {"entry": "project", "project": "shop", "environment": "prod"},
        {"entry": "app", "project": "shop", "name": "web", "state": "applied", "spec": {"image": "nginx:1"}},
        {"entry": "app", "project": "shop", "name": "planned"},
        {"entry": "app", "project": "other", "name": "x\u{202e}", "state": "failed"},
    ]))
    .expect("entries")
}

#[test]
fn only_deployed_node_apps_are_listed_and_owned_only_with_a_whole_id() {
    let entries = entries();
    let found = workloads::deployed(&entries);
    assert_eq!(found.iter().map(|(_, app)| app.name.as_str()).collect::<Vec<_>>(), ["web", "x\u{202e}"]);
    assert!(matches!(found[0].0, Owner::Porthmos(_)));
    assert_eq!(found[1].0, Owner::Unknown);
}

#[tokio::test]
async fn services_and_apps_fit_a_small_window() {
    let mut resources = Resources::default();
    sent(&mut resources, Message::Refresh);
    let long = format!("{}\u{202e}.service", "x".repeat(300));
    let services = Ok(vec![Service { name: long, active: "active".into(), sub: "running".into() }]);
    let apps = Apps::Read { entries: entries(), truncated: true };
    let worked = Worked { run: 1, found: Some(Workloads { services, apps }) };
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, worked));
    let wanted = ["Services", "Apps deployed by Porthmos Node", "shop / web", "Applied \u{b7} nginx:1"];
    drawn(&resources, &wanted.map(str::to_string)).await;
}

/// Draws the page off screen: nothing may stick out sideways, also in a small window.
#[tokio::test]
async fn the_search_results_fit_a_small_window() {
    let mut resources = Resources::default();
    sent(&mut resources, Message::Query("web".into()));
    let asked = sent(&mut resources, Message::Search);
    let long = format!("web-{}", "x".repeat(300));
    let listing = containers(asked[0].0, &[&long, "web\u{202e}\nforged"]);
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, listing));
    answer(&mut resources, asked[1].0);
    let listeners = vec![listener(80, Some(&long)), listener(81, None)];
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, ports(asked[0].0, listeners)));
    let failed = Inspected { run: asked[1].0, result: Err(InventoryRefusal::Unreadable) };
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, failed));

    let found = services(asked[0].0, &["web\u{202e}.service"]);
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, found));
    resources.labels = vec![crate::features::labels::Label {
        id: (true, "t".into()),
        name: format!("#{}", "t".repeat(300)),
        servers: Default::default(),
    }];

    let unread = "\u{25b2} Ports and certificates could not be read. Try again.".to_string();
    let wanted = [view::progress(&resources.search), "db".into(), "tcp 80".into(), unread, "Close search".into()];
    drawn(&resources, &wanted).await;
}

async fn drawn(resources: &Resources, wanted: &[String]) {
    let mut renderer =
        <iced::Renderer as Headless>::new(porthmos_ui::SANS, iced::Pixels(13.0), Some("tiny-skia")).await.unwrap();
    let palette = crate::theme::palette_for(&Default::default());
    for width in [1100.0, 420.0] {
        let window = iced::Size::new(width, 900.0);
        let body = view::body(resources, &palette);
        let mut ui = UserInterface::build(body, window, Cache::new(), &mut renderer);
        let mut texts = Texts::default();
        ui.operate(&renderer, &mut texts);
        assert!(texts.0.iter().all(|(text, _)| !text.contains('\u{202e}')), "server text is cleaned");
        for wanted in wanted {
            let (_, at) = texts.0.iter().find(|(text, _)| text == wanted).unwrap_or_else(|| panic!("{wanted}"));
            assert!(at.width > 0.0 && at.x + at.width <= width, "{wanted} {at:?}");
        }
        assert!(texts.0.iter().all(|(_, at)| at.x + at.width <= width), "{width}");
    }
}

#[derive(Default)]
struct Texts(Vec<(String, iced::Rectangle)>);

impl Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        self.0.push((text.to_string(), bounds));
    }
}

#[tokio::test]
async fn the_nodes_routes_and_changes_fit_a_small_window() {
    let mut resources = Resources::default();
    sent(&mut resources, Message::Refresh);
    let long = format!("{}\u{202e}", "x".repeat(300));
    let route = HeldRoute { item: "shop/prod".into(), host: long.clone(), app: "web".into(), port: 80 };
    assert!(matches!(node::owner(&route), Owner::Porthmos(_)));
    assert_eq!(node::owner(&HeldRoute { item: "by hand".into(), ..route.clone() }), Owner::Unknown);
    let held = Routes { routes: vec![route], complete: true };
    let event = |seq, kind: &str| Event { seq, at: 0, source: "node".into(), kind: kind.into(), about: long.clone() };
    let events = vec![event(1, "deploy.applied"), event(2, "repo.read"), event(3, "reconcile.failed")];
    let newest: Vec<u64> = node::changes(&events).iter().map(|event| event.seq).collect();
    assert_eq!(newest, [3, 1]);
    let routed = Routed { run: 1, found: Some(Ok(held)) };
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, routed));
    let told = Told { run: 1, found: Some(Ok(Announced { events, complete: true })) };
    let _ = resources.event(&mut shell("web"), &Envelope::new(RESOURCES_ID, told));
    let wanted = ["Routes", "web:80", "Changes announced by the Node", "reconcile.failed"];
    drawn(&resources, &wanted.map(str::to_string)).await;
}
