use porthmos_feature_node::{AppChange, AppPort};

use super::super::tests::{answered, complete, drawn, update};
use super::super::{Envelope, FeatureView, NODE_ID, Tab};
use super::*;
use porthmos_feature_node::{Listed, NodeCommand};

fn entries() -> Vec<AppEntry> {
    let spec = AppSpec {
        image: "nginx:1".into(),
        ports: vec![AppPort { host: 8080, container: 80 }],
        env: vec!["TOKEN".into()],
    };
    let project = AppProject {
        project: "shop".into(),
        environment: "prod".into(),
        plan: Some("3f9a".into()),
        ..AppProject::default()
    };
    let app = App {
        project: "shop".into(),
        name: "web\u{202e}".into(),
        state: Some("failed".into()),
        code: Some("deploy.start_failed".into()),
        spec: Some(spec.clone()),
        pending: Some(AppChange { change: "changed".into(), spec: Some(spec) }),
        ..App::default()
    };
    vec![AppEntry::Project(project), AppEntry::App(app)]
}

#[tokio::test]
async fn apps_are_asked_when_shown_and_drawn_with_state_and_codes() {
    let mut page = answered(complete());
    let effects = update(&mut page, Message::Tab(Tab::Apps));
    assert_eq!(effects.len(), 1);
    assert!(update(&mut page, Message::Tab(Tab::Apps)).is_empty(), "already asked");
    let run = page.apps_run;
    let late = Listed { run: run - 1, apps: Some(Apps::NoAnswer) };
    let _ = page.event(&mut super::super::tests::shell(), &Envelope::new(NODE_ID, late));
    assert_eq!(page.apps(), None);
    let read = Apps::Read { entries: entries(), truncated: true };
    let listed = Listed { run, apps: Some(read) };
    let _ = page.event(&mut super::super::tests::shell(), &Envelope::new(NODE_ID, listed));
    for width in [1100.0, 480.0] {
        let texts = drawn(&page, width).await;
        for wanted in ["Apps", "shop · prod", "Failed", "Failure code: deploy.start_failed", "Image: nginx:1"] {
            let (_, at) = texts.iter().find(|(text, _)| text == wanted).unwrap_or_else(|| panic!("{wanted} {width}"));
            assert!(at.width > 0.0 && at.x + at.width <= width, "{wanted} {at:?}");
        }
        assert!(!texts.iter().any(|(text, _)| text.contains('\u{202e}')));
    }
    update(&mut page, Message::Connection("db".into()));
    assert_eq!(page.apps(), None, "the apps of another server");
}

#[test]
fn an_app_being_built_is_not_shown_as_pulling() {
    let palette = crate::theme::palette_for(&Default::default());
    let of = |image: &str| {
        let spec = AppSpec { image: image.into(), ..AppSpec::default() };
        state(&App { state: Some("pulling".into()), spec: Some(spec), ..App::default() }, &palette).0
    };
    assert_eq!(of("build https://example.com/a.git commit abc"), "Building");
    assert_eq!(of("nginx:1"), "Pulling");
}

#[test]
fn an_unknown_state_is_shown_as_named_and_an_old_node_says_so() {
    let palette = crate::theme::palette_for(&Default::default());
    let app = App { state: Some("paused".into()), ..App::default() };
    assert_eq!(app_lines(&app, &palette)[0].0, "paused");
    assert!(failure(&Apps::NotOffered, "web").is_some_and(|line| line.contains("too old")));
    let mut page = answered(complete());
    let effects = update(&mut page, Message::Tab(Tab::Apps));
    assert!(
        matches!(super::super::tests::command(&effects), NodeCommand::Apps { connection, .. } if connection == "web")
    );
}
