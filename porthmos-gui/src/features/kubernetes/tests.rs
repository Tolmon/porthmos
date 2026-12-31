use porthmos_core::{Command, Envelope};
use porthmos_feature_kubernetes::{
    Answer, Cluster, Event, KubeCommand, Namespace, Overview, Refusal, Reply, Risk, Workload,
};
use zeroize::Zeroizing;

use super::view::{refusal, risk};
use super::*;
use crate::features::{Effect, FeatureMessage};
use crate::testing::Harness;

fn shell(active: &str) -> Shell<'static, Modal> {
    Shell::new(vec!["web".into(), "db".into()], Some(active.into()), &[])
}

/// What a message sent to the engine: the request's kind, run and connection.
fn sent(page: &mut Kubernetes, message: Message) -> Vec<(&'static str, u64, String)> {
    let mut shell = shell("web");
    let _: Task<Message> = page.update(&mut shell, message);
    let effects: Vec<Effect<()>> = shell.into_effects(|_| ());
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Command(Command::Feature(envelope)) => match envelope.payload::<KubeCommand>()? {
                KubeCommand::Add { run, connection, .. } => Some(("add", *run, connection.clone())),
                KubeCommand::Load { run, connection, .. } => Some(("load", *run, connection.clone())),
                KubeCommand::Allow { run, connection, .. } => Some(("allow", *run, connection.clone())),
                KubeCommand::Logs { run, connection, .. } => Some(("logs", *run, connection.clone())),
                KubeCommand::Forget { run, connection } => Some(("forget", *run, connection.clone())),
                KubeCommand::Done(_) => None,
            },
            _ => None,
        })
        .collect()
}

fn answer(page: &mut Kubernetes, run: u64, reply: Reply) {
    let _ = page.event(&mut shell("web"), &Envelope::new(KUBERNETES_ID, Answer { run, reply }));
}

/// Cluster text with what a hostile cluster might put in it.
fn overview() -> Overview {
    let long = "a-very-long-name-".repeat(12);
    Overview {
        context: "admin@kubernetes".into(),
        server: "https://10.0.0.1:6443".into(),
        namespace: None,
        namespaces: Ok(vec![Namespace { name: "default".into(), status: "Active".into() }]),
        workloads: Ok(["Deployment", "Pod", "CronJob"]
            .map(|kind| Workload {
                kind: kind.into(),
                namespace: "web".into(),
                name: long.clone(),
                state: "CrashLoopBackOff 1/2\u{202e}".into(),
                restarts: 7,
            })
            .to_vec()),
        events: Ok(vec![Event {
            time: "2026-05-01T11:00:00Z".into(),
            warning: true,
            namespace: "web".into(),
            object: "Pod/api".into(),
            reason: "BackOff".into(),
            message: "Back-off restarting failed container\u{1b}[2J ".repeat(20),
            count: 4,
        }]),
        partial: vec!["jobs.batch is forbidden".into()],
        saved: false,
    }
}

#[test]
fn an_answer_is_shown_only_for_the_server_and_request_it_belongs_to() {
    let mut page = Kubernetes::default();
    assert_eq!(sent(&mut page, Message::Refresh), [("load", 1, "web".to_string())]);
    assert_eq!(sent(&mut page, Message::Connection("db".into())), [("load", 2, "db".to_string())]);
    answer(&mut page, 1, Reply::Cluster(Ok(Cluster::Missing)));
    assert!(page.current().is_none() && page.waiting(), "a late answer about another server");
    answer(&mut page, 2, Reply::Cluster(Ok(Cluster::Loaded(Box::new(overview())))));
    assert!(page.current().is_some());

    let asked = sent(&mut page, Message::Logs("web".into(), "api".into()));
    assert_eq!(asked, [("logs", 3, "db".to_string())]);
    answer(&mut page, 2, Reply::Logs(Ok(vec!["old".into()])));
    assert!(page.logs().unwrap().lines.is_none());
    answer(&mut page, 3, Reply::Logs(Ok(vec!["new".into()])));
    assert_eq!(page.logs().unwrap().lines, Some(Ok(vec!["new".to_string()])));
    assert!(sent(&mut page, Message::Back).is_empty());
    assert!(page.logs().is_none() && page.current().is_some());
}

#[test]
fn a_kubeconfig_picked_for_a_closed_server_goes_nowhere() {
    let mut page = Kubernetes::default();
    let kubeconfig = Kubeconfig::new(Zeroizing::new("kind: Config".into())).unwrap();
    assert!(sent(&mut page, Message::Chosen("gone".into(), Ok(Some(kubeconfig.clone())))).is_empty());
    let asked = sent(&mut page, Message::Chosen("db".into(), Ok(Some(kubeconfig))));
    assert_eq!(asked, [("add", 1, "db".to_string())]);
}

#[test]
fn only_a_regular_file_of_a_kubeconfigs_size_is_read() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("config");
    std::fs::write(&file, "kind: Config").unwrap();
    assert!(read_kubeconfig(&file).is_ok());
    std::fs::write(&file, "x".repeat(MAX_KUBECONFIG_BYTES + 1)).unwrap();
    assert!(read_kubeconfig(&file).is_err());
    assert!(read_kubeconfig(folder.path()).is_err());
}

#[test]
fn a_risk_is_shown_without_control_characters() {
    let line = risk(&Risk::Runs("sh -c 'x'\u{1b}[2K\u{202e}".into()));
    assert!(line.contains("sh -c") && !line.contains('\u{1b}') && !line.contains('\u{202e}'), "{line}");
    assert!(!refusal(&Refusal::Failed("a\u{7}b".into())).contains('\u{7}'));
}

fn states() -> Vec<Reply> {
    vec![
        Reply::Cluster(Ok(Cluster::Missing)),
        Reply::Cluster(Ok(Cluster::Consent(vec![Risk::Runs("aws eks get-token".into())]))),
        Reply::Cluster(Ok(Cluster::Loaded(Box::new(overview())))),
        Reply::Cluster(Err(Refusal::NoKubectl)),
        Reply::Cluster(Err(Refusal::NotConnected)),
    ]
}

#[test]
fn the_page_builds_in_every_state_and_tab() {
    let mut harness = Harness::new();
    harness.feed(porthmos_core::Event::Connected { session: 3, name: "web".into(), shell_available: true });
    let message = |harness: &mut Harness, message: Message| {
        harness.press(crate::app::Message::Feature(FeatureMessage::Kubernetes(message)));
    };
    let mut run = 0;
    for reply in states() {
        message(&mut harness, Message::Refresh);
        run += 1;
        let answer = Answer { run, reply };
        harness.feed(porthmos_core::Event::Feature(Envelope::new(KUBERNETES_ID, answer)));
        let palette = *harness.app.palette();
        for tab in [Tab::Namespaces, Tab::Workloads, Tab::Events] {
            message(&mut harness, Message::Tab(tab));
            let page = harness.app.features().page(KUBERNETES_ID, &palette, 640.0).expect("a page");
            drop(page);
        }
        for lines in [Ok(vec!["started\u{1b}[31m".to_string()]), Err(Refusal::TooLarge)] {
            message(&mut harness, Message::Logs("web".into(), "api".into()));
            run += 1;
            // Ignored where no cluster was asked for.
            let answer = Answer { run, reply: Reply::Logs(lines) };
            harness.feed(porthmos_core::Event::Feature(Envelope::new(KUBERNETES_ID, answer)));
            drop(harness.app.features().page(KUBERNETES_ID, &palette, 640.0));
            message(&mut harness, Message::Back);
        }
    }
}
