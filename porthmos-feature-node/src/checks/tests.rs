use std::sync::Arc;

use porthmos_api::checks::{MAX_CHECKS, State};
use porthmos_exec::{CommandOutput, FakeExec};
use porthmos_ops::Subject;

use super::*;

const HELLO: &str = r#"{"type":"hello","api_versions":{"start":1,"end":1},"product_version":"porthmos-node 1","capabilities":["checks"]}"#;

fn says(exec: &FakeExec, stdout: &str, status: u32) {
    exec.push(Ok(CommandOutput { stdout: stdout.into(), stderr: Vec::new(), status: Some(status) }));
}

fn server(answer: &str) -> Arc<FakeExec> {
    let exec = FakeExec::new();
    says(&exec, "deploy\n", 0);
    says(&exec, &format!("{HELLO}\n{answer}\n"), 0);
    exec
}

fn report(checks: &[String]) -> String {
    format!(r#"{{"type":"checks_report","report":{{"checks":[{}]}}}}"#, checks.join(","))
}

fn check(name: &str) -> String {
    format!(r#"{{"name":"{name}","group":"shop","state":"failing"}}"#)
}

#[tokio::test]
async fn the_report_is_read_after_the_hello() {
    let exec = server(&report(&[check("web")]));
    let Checks::Read(read) = checks(exec.as_ref()).await else { panic!("a report") };
    assert_eq!((read.checks[0].group.as_str(), read.checks[0].state), ("shop", State::Failing));
    let asked = exec.calls()[1].input.clone();
    let asked = asked.split(|byte| *byte == b'\n').nth(1).expect("a question").to_vec();
    assert_eq!(checks::decode(&asked).unwrap(), checks::Message::Checks { subject: Subject::user("deploy") });
}

#[tokio::test]
async fn a_report_past_its_bounds_or_unreadable_is_no_answer() {
    for bad in [report(&vec![check("web"); MAX_CHECKS + 1]), report(&[check("a\\nb")]), "rubbish".into()] {
        assert_eq!(checks(server(&bad).as_ref()).await, Checks::NoAnswer, "{:.60}", bad);
    }
}

#[tokio::test]
async fn a_server_that_cannot_be_asked_says_why() {
    let refused = server(r#"{"type":"refused","code":"node.no_role"}"#);
    assert_eq!(checks(refused.as_ref()).await, Checks::Refused("node.no_role".into()));
    let absent = FakeExec::new();
    says(&absent, "deploy\n", 0);
    says(&absent, "", 127);
    assert_eq!(checks(absent.as_ref()).await, Checks::Node(Node::Absent));
    let old = FakeExec::new();
    says(&old, "deploy\n", 0);
    says(&old, &HELLO.replace("\"checks\"", "\"logs\""), 0);
    assert_eq!(checks(old.as_ref()).await, Checks::NotOffered);
    assert_eq!(checks(server(r#"{"type":"checks_report"}"#).as_ref()).await, Checks::NotYet);
}
