use std::sync::Arc;

use porthmos_api::MAX_MESSAGE_BYTES;
use porthmos_exec::{CommandOutput, FakeExec};

use super::*;

const NOW: u64 = 1_800_000_000;
const TO: u64 = NOW * 1000;

fn says(exec: &FakeExec, stdout: &str) {
    exec.push(Ok(CommandOutput { stdout: stdout.into(), stderr: Vec::new(), status: Some(0) }));
}

/// A server that answers the account, the time and then each of `answers` after its hello.
fn server(answers: &[String]) -> Arc<FakeExec> {
    let exec = FakeExec::new();
    says(&exec, "deploy\n");
    says(&exec, &format!("{NOW}\n"));
    for answer in answers {
        says(&exec, &format!("{{\"type\":\"hello\"}}\n{answer}\n"));
    }
    exec
}

fn page(samples: &str, next: Option<u64>) -> String {
    let next = next.map(|next| format!(",\"next\":{next}")).unwrap_or_default();
    format!("{{\"type\":\"metrics_page\",\"samples\":[{samples}]{next}}}")
}

fn sample(at: u64) -> String {
    format!(
        "{{\"at\":{at},\"cpu_percent\":250.0,\
         \"memory\":{{\"total\":100,\"available\":40,\"swap_total\":0,\"swap_free\":0}},\
         \"interfaces\":[{{\"name\":\"eth0\",\"rx_per_second\":5,\"tx_per_second\":7}},\
         {{\"name\":\"docker0\",\"rx_per_second\":900}},{{\"name\":\"eth1\",\"rx_per_second\":1}}],\
         \"containers\":[{{\"name\":\"web\",\"state\":\"running\",\"cpu_millicores\":1500,\"memory_bytes\":9,\"rx_per_second\":11,\"tx_per_second\":13}},\
         {{\"name\":\"old\",\"state\":\"running\"}}]}}"
    )
}

#[tokio::test]
async fn the_pages_of_a_range_are_followed_and_added_up() {
    let (first, second) = (TO - 120_000, TO - 60_000);
    let exec = server(&[page(&sample(first), Some(second)), page(&sample(second), None)]);
    let History::Read(figures) = history(exec.as_ref(), Range::Hour).await else { panic!("figures") };
    assert_eq!((figures.from, figures.to, figures.partial), (TO - HOUR, TO, false));
    let point = Point {
        at: first,
        cpu_percent: Some(100.0),
        memory_used: Some(60),
        memory_total: Some(100),
        received: Some(6),
        sent: Some(7),
    };
    assert_eq!(figures.points[0], point);
    assert_eq!(figures.points[1].at, second);
    let used =
        Usage { at: second, cpu_millicores: Some(1500), memory_bytes: Some(9), received: Some(11), sent: Some(13) };
    assert_eq!(figures.containers["web"][1], used);
    // As from a Node that does not record a container's traffic: unknown, not zero.
    assert_eq!(figures.containers["old"][1], Usage { at: second, ..Usage::default() });

    let calls = exec.calls();
    assert_eq!(calls[3].command, Command::new("porthmos-node").arg("bridge"));
    let asked = calls[3].input.split(|byte| *byte == b'\n').nth(1).expect("a question");
    let subject = Subject::user("deploy");
    let expected = metrics::Message::Metrics { subject, from: second, to: TO, step: Some(MINUTE) };
    assert_eq!(metrics::decode(asked).expect("a question"), expected);
}

#[tokio::test]
async fn a_node_cannot_keep_the_page_asking_or_add_what_was_not_asked_for() {
    // A cursor that stays put, after a sample from long before the range.
    let exec = server(&[page(&sample(1), Some(TO - HOUR))]);
    let History::Read(figures) = history(exec.as_ref(), Range::Hour).await else { panic!("figures") };
    assert!(figures.points.is_empty() && figures.partial);
    assert_eq!(exec.calls().len(), 3);

    let endless: Vec<String> = (1..=MAX_PAGES as u64 + 5).map(|n| page("", Some(TO - HOUR + n))).collect();
    let exec = server(&endless);
    let History::Read(figures) = history(exec.as_ref(), Range::Hour).await else { panic!("figures") };
    assert!(figures.partial);
    assert_eq!(exec.calls().len(), 2 + MAX_PAGES);
}

#[tokio::test]
async fn what_is_not_a_page_is_told_apart() {
    let refused = "{\"type\":\"refused\",\"code\":\"node.denied\"}".to_string();
    let cases = [
        (refused, History::Refused("node.denied".into())),
        ("Welcome!".to_string(), History::NoAnswer),
        ("x".repeat(MAX_MESSAGE_BYTES + 1), History::NoAnswer),
        (page("{\"at\":2},{\"at\":1}", None), History::NoAnswer),
    ];
    for (answer, expected) in cases {
        assert_eq!(history(server(&[answer]).as_ref(), Range::Day).await, expected);
    }
}
