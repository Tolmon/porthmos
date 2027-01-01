use iced::Task;
use porthmos_core::{AuditRecord, AuditStatus, Command, Envelope};
use porthmos_feature_plans::{BUILT_IN, Phase, PlanCommand, PlanState, Problem, StepState};

use super::history::Outcome;
use super::*;
use crate::features::Effect;

type Dialog = Box<porthmos_feature_plans::manifest::Draft>;

fn shell() -> Shell<'static, Dialog> {
    Shell::new(vec!["web".into()], Some("web".into()), &[])
}

/// The kinds of the commands a message sent to the engine.
fn sent(plans: &mut Plans, message: Message) -> Vec<&'static str> {
    let mut shell = shell();
    let _: Task<Message> = plans.update(&mut shell, message);
    let effects: Vec<Effect<Dialog>> = shell.into_effects(|dialog| dialog);
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Command(Command::Feature(envelope)) => Some(match envelope.payload::<PlanCommand>()? {
                PlanCommand::Check { .. } => "check",
                PlanCommand::Apply { .. } => "apply",
                PlanCommand::Revert { .. } => "revert",
                PlanCommand::Stop { .. } => "stop",
                PlanCommand::Continue { .. } => "continue",
                PlanCommand::Internal(_) => "internal",
            }),
            _ => None,
        })
        .collect()
}

fn state(phase: Phase, steps: Vec<StepState>) -> PlanState {
    let count = steps.len();
    PlanState {
        run: 1,
        connection: "web".into(),
        phase,
        needed: vec![true; count],
        steps,
        output: vec![String::new(); count],
        can_apply: true,
        can_undo: true,
        nodes: None,
        ran: 0,
        unhealthy: Vec::new(),
        problem: None,
    }
}

#[test]
fn nothing_is_sent_until_the_person_approves_each_stage() {
    let mut plans = Plans::default();
    assert!(sent(&mut plans, Message::Bundled(0)).is_empty(), "showing a plan runs nothing");
    assert!(sent(&mut plans, Message::Approve).is_empty(), "a plan that was never checked cannot run");
    assert_eq!(sent(&mut plans, Message::Check), ["check"]);
    assert_eq!(sent(&mut plans, Message::Approve), ["apply"]);
    assert!(sent(&mut plans, Message::ApproveRevert).is_empty(), "undo must be shown first");
    assert!(sent(&mut plans, Message::AskRevert).is_empty());
    assert_eq!(sent(&mut plans, Message::ApproveRevert), ["revert"]);
}

#[test]
fn a_paused_rollout_is_held_until_the_person_continues_or_stops() {
    let mut plans = Plans::default();
    sent(&mut plans, Message::Bundled(0));
    assert!(sent(&mut plans, Message::Continue).is_empty(), "nothing is paused before the checks");
    sent(&mut plans, Message::Check);
    let count = plans.chosen.as_ref().unwrap().steps.len();
    let paused = state(Phase::Paused, vec![StepState::Changed; count]);
    let _ = plans.event(&mut shell(), &Envelope::new(PLANS_ID, paused));
    assert!(plans.busy());
    sent(&mut plans, Message::Close);
    assert!(plans.chosen.is_some());
    assert_eq!(sent(&mut plans, Message::Continue), ["continue"]);
    assert_eq!(sent(&mut plans, Message::Stop), ["stop"]);
}

#[test]
fn a_running_plan_cannot_be_closed_and_stale_states_are_ignored() {
    let mut plans = Plans::default();
    sent(&mut plans, Message::Bundled(0));
    sent(&mut plans, Message::Check);
    let count = plans.chosen.as_ref().unwrap().steps.len();
    let running = state(Phase::Applying, vec![StepState::Waiting; count]);
    let mut other = running.clone();
    other.run = 9;
    let mut shell = shell();
    let _ = plans.event(&mut shell, &Envelope::new(PLANS_ID, other));
    assert!(!plans.busy());
    let _ = plans.event(&mut shell, &Envelope::new(PLANS_ID, running));
    assert!(plans.busy());
    sent(&mut plans, Message::Close);
    assert!(plans.chosen.is_some());
}

#[test]
fn a_failure_lists_what_changed_and_what_an_undo_would_reverse() {
    let blueprint = Blueprint::parse(BUILT_IN[0]).unwrap();
    let mut steps = vec![StepState::Waiting; blueprint.steps().len()];
    // ufw (reversible), firewall-allow-ssh (not reversible), then a failure.
    steps[..3].copy_from_slice(&[StepState::Changed, StepState::Changed, StepState::Failed]);
    let mut failed = state(Phase::Failed, steps);
    failed.problem = Some(Problem { step: Some(2), code: "blueprint.command_failed".into(), text: String::new() });
    assert_eq!(view::changed(&failed), [0, 1]);
    assert_eq!(view::undoable(blueprint.steps(), &failed), (vec![0], vec![1]));
    assert_eq!(view::status(Some(&failed), 2).1, "failed");
    assert_eq!(view::progress(&failed), (2, failed.steps.len()));
}

#[test]
fn a_file_that_is_not_a_blueprint_is_refused_with_why() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.toml");
    std::fs::write(&file, "format = 1\n").unwrap();
    assert!(parse_file(&file).is_err());
    assert!(parse_file(dir.path()).is_err());
    std::fs::write(&file, BUILT_IN[0].replace('\n', "\r\n")).unwrap();
    assert_eq!(parse_file(&file).unwrap().name(), "docker-host");
}

#[test]
fn every_built_in_blueprint_but_the_certificate_one_is_offered_under_its_own_name() {
    assert_eq!(BUNDLED.len(), BUILT_IN.len() - 1);
    assert!(BUNDLED.iter().all(|blueprint| blueprint.name() != "ssh-ca"));
    for (at, blueprint) in BUNDLED.iter().enumerate() {
        assert!(!view::bundled_title(blueprint.name()).starts_with("gui."), "{}", blueprint.name());
        let mut plans = Plans::default();
        sent(&mut plans, Message::Bundled(at));
        assert_eq!(plans.chosen.unwrap().parts[0].blueprint.name(), blueprint.name());
    }
}

fn record(seq: u64, action: &str, ok: bool, payload: serde_json::Value) -> AuditRecord {
    serde_json::from_value(serde_json::json!({
        "v": 2, "seq": seq, "time": "1970-01-01T00:00:00Z", "actor": "user", "action": action,
        "outcome": if ok { "ok" } else { "failed" }, "payload": payload, "prev": "", "hash": "",
    }))
    .expect("a record")
}

fn entry(seq: u64, action: &str, ok: bool, server: &str, summary: &str) -> AuditRecord {
    record(seq, action, ok, serde_json::json!({ "connection": server, "summary": summary }))
}

#[test]
fn the_history_is_one_row_per_plan_with_how_it_last_ended() {
    let one = "plan=1 version=1 blueprint=caddy";
    let two = "plan=2 version=1 blueprint=my own plan";
    let mut plans = Plans::default();
    // Newest first, as the engine reads the log.
    let records = vec![
        entry(5, "plan.revert", true, "web", one),
        entry(4, "plan.approve", true, "web", one),
        entry(3, "plan.approve", true, "db", two),
        entry(2, "plan.apply", false, "web", one),
        entry(1, "plan.approve", true, "web", one),
    ];
    plans.audit_arrived(records, AuditStatus::Intact { records: 5 });

    let rows: Vec<_> =
        plans.history.plans.iter().map(|plan| (plan.name.as_str(), plan.server.as_str(), plan.result)).collect();
    assert_eq!(rows, [("caddy", "web", Outcome::Undone), ("my own plan", "db", Outcome::Unknown)]);
    let seqs: Vec<u64> = plans.history.plans[0].entries.iter().map(|record| record.seq).collect();
    assert_eq!(seqs, [1, 2, 4, 5]);
    assert!(sent(&mut plans, Message::Entries(0)).is_empty());
    assert!(plans.history.open.contains(&0));
}

#[test]
fn sealed_entries_are_not_guessed_at() {
    let mut plans = Plans::default();
    let sealed = record(1, "plan.apply", true, serde_json::json!({ "summary": "sealed" }));
    plans.audit_arrived(vec![sealed], AuditStatus::Intact { records: 1 });
    assert!(plans.history.locked && plans.history.plans.is_empty());
}

#[test]
fn a_route_can_be_added_only_once_the_form_is_complete() {
    use porthmos_feature_plans::manifest::{Manifest, Problem, Snapshot, Tls};

    let mut repository = manifest::Repository::default();
    let folder = std::path::PathBuf::from("manifest");
    let _ = repository.update(manifest::Message::Picked(Some(folder.clone())));
    let app = porthmos_feature_plans::manifest::App {
        image: "shop:1".into(),
        build: None,
        hosts: vec![],
        ports: vec![],
        env: Default::default(),
        files: Default::default(),
    };
    let environment = |apps| porthmos_feature_plans::manifest::Environment {
        apply: Default::default(),
        drift: Default::default(),
        blueprints: Default::default(),
        apps,
        routes: Default::default(),
    };
    let manifest = Manifest {
        name: "shop".into(),
        hosts: vec![],
        environments: [
            ("dev".to_string(), environment(Default::default())),
            ("prod".to_string(), environment([("web".to_string(), app)].into())),
        ]
        .into(),
    };
    let snapshot = Box::new(Snapshot { commit: "c".repeat(40), manifest });
    let elsewhere = manifest::Message::Loaded("other".into(), Ok(snapshot.clone()));
    let _ = repository.update(elsewhere);
    assert!(repository.snapshot.is_none(), "an answer about another folder is dropped");
    let _ = repository.update(manifest::Message::Loaded(folder.clone(), Ok(snapshot)));

    let _ = repository.update(manifest::Message::Host(" shop.example.com ".into()));
    let _ = repository.update(manifest::Message::Port("0".into()));
    assert_eq!(repository.route(), None);
    let _ = repository.update(manifest::Message::Port("8080".into()));
    let route = repository.route().unwrap();
    assert_eq!(
        (route.environment.as_str(), route.app.as_str(), route.host.as_str()),
        ("prod", "web", "shop.example.com")
    );
    assert_eq!(route.tls, Tls::Auto);

    let _ = repository.update(manifest::Message::Add);
    assert_eq!(repository.route(), None, "one change at a time");
    let _ = repository.update(manifest::Message::Prepared(folder, Err(Problem::RouteExists)));
    assert!(repository.route().is_some(), "what was typed stays after a refusal");

    use porthmos_feature_plans::manifest::Change;
    assert_eq!(repository.image_change(), None);
    let _ = repository.update(manifest::Message::Image(" shop:2 ".into()));
    let image = Change::ChangeImage { environment: "prod".into(), app: "web".into(), image: "shop:2".into() };
    assert_eq!(repository.image_change(), Some(image));
    let _ = repository.update(manifest::Message::Name("db".into()));
    let _ = repository.update(manifest::Message::NewImage("db:1".into()));
    assert_eq!(repository.new_app(), None, "no server ticked");
    let _ = repository.update(manifest::Message::On("web1".into(), true));
    assert!(repository.new_app().is_some(), "ports are optional");
    let _ = repository.update(manifest::Message::Ports("web".into()));
    assert_eq!(repository.new_app(), None);
}

#[test]
fn a_cluster_is_shown_only_when_its_form_is_complete_and_runs_nothing_until_checked() {
    let open: Vec<String> = ["web", "db", "cache"].map(String::from).into();
    let mut plans = Plans::default();
    let tell = |plans: &mut Plans, message| {
        let mut shell: Shell<'static, Dialog> = Shell::new(open.clone(), Some("web".into()), &[]);
        let _ = plans.update(&mut shell, message);
        shell.into_effects(|dialog| dialog).len()
    };
    assert_eq!(tell(&mut plans, Message::Agent("db".into(), true)), 0);
    // The server cannot also be an agent.
    tell(&mut plans, Message::Agent("web".into(), true));
    tell(&mut plans, Message::Agent("cache".into(), true));
    tell(&mut plans, Message::Cluster);
    assert!(plans.chosen.is_none(), "no address yet");
    tell(&mut plans, Message::Address(" 10.0.0.11 ".into()));
    assert_eq!(tell(&mut plans, Message::Cluster), 0);
    let chosen = plans.chosen.as_ref().unwrap();
    assert!(chosen.is_cluster() && chosen.server() == "web");
    assert_eq!(plans.agents(), ["db", "cache"]);
    assert_eq!(chosen.steps.len(), chosen.part_of.len());
    assert_eq!(tell(&mut plans, Message::Check), 1);
}

#[test]
fn a_rollout_takes_only_the_ticked_servers_and_keeps_them_once_checked() {
    let mut open: Vec<String> = (0..25).map(|at| format!("host{at:02}")).collect();
    let mut plans = Plans::default();
    let tell = |plans: &mut Plans, open: &[String], message| {
        let mut shell: Shell<'static, Dialog> = Shell::new(open.to_vec(), Some("host00".into()), &[]);
        let _ = plans.update(&mut shell, message);
        shell.into_effects(|dialog| dialog).len()
    };
    tell(&mut plans, &open, Message::Bundled(0));
    tell(&mut plans, &open, Message::AllServers(true));
    tell(&mut plans, &open, Message::Wave("ten".into()));
    assert_eq!(tell(&mut plans, &open, Message::Check), 0, "no wave size, nothing runs");
    tell(&mut plans, &open, Message::Wave("10".into()));
    assert_eq!(tell(&mut plans, &open, Message::Check), 1);
    // A server connected later does not join, and the ticks are closed.
    open.push("late".into());
    tell(&mut plans, &open, Message::More("late".into(), true));
    let chosen = plans.chosen.as_ref().unwrap();
    assert_eq!((chosen.parts.len(), chosen.rollout, chosen.server()), (25, Some(10), "host00"));
    assert!(!chosen.is_cluster() && !chosen.more.contains("late"));
    assert!(view::title(&plans).contains("25"));
}

#[test]
fn a_group_or_tag_ticks_its_connected_servers() {
    let target = porthmos_core::Target {
        name: "db".into(),
        host: "h".into(),
        port: 22,
        username: "u".into(),
        password: None,
        options: Default::default(),
    };
    let mut db = porthmos_core::profiles::ConnectionEntry::discovered("sftp", target);
    db.tags = vec!["data".into()];
    let entries = [db];
    let mut plans = Plans::default();
    let mut tell = |message| {
        let open = vec!["web".into(), "db".into(), "cache".into()];
        let mut shell: Shell<'_, Dialog> = Shell::new(open, Some("web".into()), &entries);
        let _ = plans.update(&mut shell, message);
        plans.chosen.as_ref().map(|chosen| chosen.more.iter().cloned().collect::<Vec<_>>())
    };
    tell(Message::Bundled(0));
    assert_eq!(tell(Message::Pick((true, "data".into()))), Some(vec!["db".to_string()]));
}

/// Draws the page off screen: the group and tag buttons wrap instead of sticking out of a small window.
#[tokio::test]
async fn the_group_and_tag_buttons_fit_a_small_window() {
    use iced::advanced::renderer::Headless;
    use iced_runtime::user_interface::{Cache, UserInterface};

    #[derive(Default)]
    struct Texts(Vec<(String, iced::Rectangle)>);
    impl iced::advanced::widget::Operation for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
            self.0.push((text.to_string(), bounds));
        }
    }

    let mut plans = Plans::default();
    let open: Vec<String> = vec!["web".into(), "db".into()];
    let mut shell: Shell<'_, Dialog> = Shell::new(open, Some("web".into()), &[]);
    let _ = plans.update(&mut shell, Message::Bundled(0));
    plans.labels = (0..12)
        .map(|at| crate::features::labels::Label {
            id: (true, at.to_string()),
            name: format!("#{at}-{}", "t".repeat(100)),
            servers: Default::default(),
        })
        .collect();

    let mut renderer =
        <iced::Renderer as Headless>::new(porthmos_ui::SANS, iced::Pixels(13.0), Some("tiny-skia")).await.unwrap();
    let palette = crate::theme::palette_for(&Default::default());
    for width in [1100.0, 420.0] {
        let window = iced::Size::new(width, 900.0);
        let mut ui = UserInterface::build(view::body(&plans, &palette), window, Cache::new(), &mut renderer);
        let mut texts = Texts::default();
        ui.operate(&renderer, &mut texts);
        let labels: Vec<_> = texts.0.iter().filter(|(text, _)| text.starts_with('#')).collect();
        assert_eq!(labels.len(), 12);
        assert!(labels.iter().all(|(_, at)| at.width > 0.0 && at.x + at.width <= width), "{width} {labels:?}");
    }
}
