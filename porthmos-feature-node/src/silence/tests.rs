use std::sync::Arc;

use porthmos_exec::FakeExec;

use super::*;

const NOW: u64 = 1_800_000_000;

fn says(exec: &FakeExec, stdout: &str) {
    exec.push(Ok(CommandOutput { stdout: stdout.into(), stderr: Vec::new(), status: Some(0) }));
}

fn hello(capability: &str) -> String {
    format!(
        r#"{{"type":"hello","api_versions":{{"start":1,"end":1}},"product_version":"porthmos-node 1","capabilities":["{capability}"]}}"#
    )
}

fn server() -> Arc<FakeExec> {
    let exec = FakeExec::new();
    says(&exec, "deploy\n");
    says(&exec, &format!("{NOW}\n"));
    exec
}

fn names() -> Vec<String> {
    vec!["web".into(), "db".into()]
}

/// What the desktop sent in its `call`th command.
fn sent(exec: &FakeExec, call: usize) -> Value {
    let input = exec.calls()[call].input.clone();
    serde_json::from_slice(input.split(|byte| *byte == b'\n').nth(1).expect("a question")).unwrap()
}

#[tokio::test]
async fn an_answer_that_is_not_ours_or_no_answer_is_not_success() {
    for answer in [r#"{"type":"check_silenced","operation_id":"other","revision":1}"#, "rubbish", ""] {
        let exec = server();
        says(&exec, &format!("{}\n{answer}\n", hello("silence")));
        let done = silence(exec.as_ref(), &names(), Length::Day).await;
        assert_eq!((done.applied, done.failure), (0, Some(Failure::NoAnswer)), "{answer}");
        assert_eq!(exec.calls().len(), 3, "the rest is not tried");
    }
    let exec = server();
    says(&exec, "");
    assert_eq!(silence(exec.as_ref(), &names(), Length::Day).await.failure, Some(Failure::Node(Node::Silent)));
}

#[tokio::test]
async fn a_node_that_refuses_or_cannot_silence_says_so() {
    let exec = server();
    says(&exec, &format!("{}\n{{\"type\":\"refused\",\"code\":\"node.needs_owner\"}}\n", hello("silence")));
    let done = silence(exec.as_ref(), &names(), Length::Week).await;
    assert_eq!(done.failure, Some(Failure::Refused("node.needs_owner".into())));
    assert_eq!(done.until, (NOW + 7 * 86_400) * 1000);
    let asked = sent(&exec, 2);
    assert_eq!((asked["type"].as_str(), asked["name"].as_str()), (Some("silence_check"), Some("web")));
    assert_eq!(asked["until"], "2027-01-22T08:00:00Z");

    let exec = server();
    says(&exec, &format!("{}\n", hello("checks")));
    assert_eq!(silence(exec.as_ref(), &names(), Length::Hour).await.failure, Some(Failure::NotOffered));
}

#[test]
fn only_the_confirmation_of_the_same_operation_counts() {
    let output = |id: &str| CommandOutput {
        stdout: format!(
            "{}\n{{\"type\":\"check_silenced\",\"operation_id\":\"{id}\",\"revision\":2}}\n",
            hello("silence")
        )
        .into(),
        stderr: Vec::new(),
        status: Some(0),
    };
    assert_eq!(confirmed(&output("a"), "a"), Ok(()));
    assert_eq!(confirmed(&output("b"), "a"), Err(Failure::NoAnswer));
}
