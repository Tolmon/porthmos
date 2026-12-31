use chrono::Utc;
use porthmos_core::{Command, Envelope};
use porthmos_feature_node::{Checked, Failure, Hushed, Length, NodeCommand, Report, Silence};

use super::*;
use crate::features::node::view::body;
use crate::features::node::{Hush, Tab, tests};
use crate::features::{Effect, FeatureView, Shell};

const HOSTS: [&str; 5] = ["web1", "web2", "web3", "web4", "web5"];

fn shell() -> Shell<'static, ()> {
    Shell::new(HOSTS.map(String::from).to_vec(), Some("web1".into()), &[])
}

fn check(name: &str, group: &str, state: CheckState) -> Check {
    Check {
        name: name.into(),
        group: group.into(),
        state,
        why: Some("HTTP status 500".into()),
        since: None,
        silenced_until: None,
    }
}

fn read(checks: Vec<Check>) -> Option<Checks> {
    Some(Checks::Read(Report { checks, truncated: false }))
}

/// The page on its alerts tab, after `answers` came for the first hosts.
fn page(answers: Vec<Option<Checks>>) -> NodePage {
    let mut page = NodePage::default();
    let _ = page.update(&mut shell(), Message::Tab(Tab::Alerts));
    for (host, checks) in HOSTS.iter().zip(answers) {
        answer(&mut page, 1, host, checks);
    }
    page
}

fn answer(page: &mut NodePage, run: u64, host: &str, checks: Option<Checks>) {
    let checked = Checked { run, connection: host.into(), checks };
    let _ = page.event(&mut shell(), &Envelope::new(crate::features::node::NODE_ID, checked));
}

fn failing(name: &str) -> Option<Checks> {
    read(vec![check(name, "shop", CheckState::Failing), check("disk", "disk", CheckState::Passing)])
}

#[test]
fn a_group_failing_on_five_hosts_is_one_alert() {
    let page = page(HOSTS.map(|_| failing("errors in log")).to_vec());
    let found = alerts(&page);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].group, "shop");
    assert_eq!(found[0].servers.iter().map(|(server, _)| *server).collect::<Vec<_>>(), HOSTS);
    assert!(HOSTS.iter().all(|host| gap(&page, host).is_none()));
}

#[test]
fn a_server_that_was_not_read_is_named_and_a_late_answer_dropped() {
    let mut page = page(vec![
        failing("a"),
        None,
        Some(Checks::Node(Node::Unreachable)),
        Some(Checks::Read(Report { checks: Vec::new(), truncated: true })),
    ]);
    assert_eq!(page.checking(), 1);
    assert_eq!(gap(&page, "web1"), None);
    for host in &HOSTS[1..4] {
        assert!(gap(&page, host).is_some_and(|gap| gap.contains(host)), "{host}");
    }
    let _ = page.update(&mut shell(), Message::Refresh);
    answer(&mut page, 1, "web5", failing("late"));
    assert_eq!((page.checking(), alerts(&page).len()), (5, 0));
}

#[test]
fn only_a_silence_still_ahead_is_shown() {
    let mut quiet = check("web", "shop", CheckState::Failing);
    quiet.silenced_until = Some(60_000);
    assert_eq!(silenced(&quiet, 1, &Utc).as_deref(), Some("1970-01-01 00:01"));
    assert_eq!(silenced(&quiet, 60_000, &Utc), None);
    quiet.silenced_until = Some(u64::MAX);
    assert_eq!(silenced(&quiet, 1, &Utc), None);
}

#[tokio::test]
async fn the_alert_and_the_unread_server_are_drawn_in_a_small_window() {
    let mut answers = HOSTS.map(|_| failing(&"long check name ".repeat(8))).to_vec();
    answers[4] = Some(Checks::Node(Node::Unreachable));
    let page = page(answers);
    let palette = crate::theme::palette_for(&Default::default());
    for width in [1100.0, 420.0] {
        let texts = tests::drawn_element(body(&page, &palette), width).await;
        for wanted in ["shop", "Failing on 4 of 5 connected servers", "web5 could not be asked."] {
            let (_, at) = texts.iter().find(|(text, _)| text == wanted).unwrap_or_else(|| panic!("{wanted} {width}"));
            assert!(at.width > 0.0 && at.x + at.width <= width, "{wanted} {at:?}");
        }
        assert!(texts.iter().all(|(_, at)| at.x + at.width <= width), "{width}");
    }
}

/// The `silence` commands a message sends, as run, server and check names.
fn silences(page: &mut NodePage, message: Message) -> Vec<(u64, String, Vec<String>)> {
    let mut shell = shell();
    let _ = page.update(&mut shell, message);
    shell
        .into_effects(|()| ())
        .into_iter()
        .map(|effect| match effect {
            Effect::Command(Command::Feature(envelope)) => match envelope.payload() {
                Some(NodeCommand::Silence { run, connection, names, .. }) => (*run, connection.clone(), names.clone()),
                _ => panic!("not a silence"),
            },
            other => panic!("{other:?}"),
        })
        .collect()
}

fn hushed(page: &mut NodePage, run: u64, server: &str, silence: Option<Silence>) {
    let answer = Hushed { run, connection: server.into(), group: "shop".into(), silence };
    let _ = page.event(&mut shell(), &Envelope::new(crate::features::node::NODE_ID, answer));
}

#[tokio::test]
async fn a_silence_goes_to_each_failing_server_and_only_a_confirmed_one_reads_as_done() {
    let mut longer = check("web", "shop", CheckState::Failing);
    longer.silenced_until = Some(u64::MAX);
    let mut page =
        page(vec![failing("a"), failing("b"), failing("c"), read(vec![longer]), Some(Checks::Node(Node::Unreachable))]);
    let sent = silences(&mut page, Message::Silence("shop".into(), Length::Day));
    let servers: Vec<_> = sent.iter().map(|(_, server, names)| (server.as_str(), names.len())).collect();
    assert_eq!(servers, [("web1", 1), ("web2", 1), ("web3", 1)], "not the passing, unread or longer silenced");
    assert!(silences(&mut page, Message::Refresh).is_empty() && page.silencing(), "answers are on the way");

    let done = |applied, failure| Some(Silence { applied, total: 1, until: 60_000, failure });
    hushed(&mut page, sent[0].0, "web1", done(1, None));
    hushed(&mut page, sent[1].0, "web2", done(0, Some(Failure::Node(Node::Unreachable))));
    hushed(&mut page, sent[2].0 + 9, "web3", done(1, None));
    let of = |server: &str| page.hushed[&("shop".to_string(), server.to_string())].1.clone();
    assert_eq!(of("web3"), Hush::Waiting, "another request's answer");
    assert!(outcome("web1", &of("web1"), &Utc).1);
    for hush in [of("web2"), of("web3"), Hush::Done(None)] {
        let (line, done) = outcome("web2", &hush, &Utc);
        assert!(!done && !line.contains("until"), "{line}");
    }

    let palette = crate::theme::palette_for(&Default::default());
    let _ = page.update(&mut shell(), Message::Offer("shop".into()));
    let texts = tests::drawn_element(body(&page, &palette), 420.0).await;
    for wanted in ["Silence…", "24 hours", "web1: silenced until", "web5: not silenced"] {
        let (_, at) = texts.iter().find(|(text, _)| text.starts_with(wanted)).unwrap_or_else(|| panic!("{wanted}"));
        assert!(at.width > 0.0 && at.x + at.width <= 420.0, "{wanted} {at:?}");
    }
}
