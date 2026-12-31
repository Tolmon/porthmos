use chrono::Utc;
use porthmos_core::Envelope;
use porthmos_feature_node::{Checked, Report};

use super::*;
use crate::features::node::view::body;
use crate::features::node::{Tab, tests};
use crate::features::{FeatureView, Shell};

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
