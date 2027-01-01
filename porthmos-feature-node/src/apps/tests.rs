use std::sync::Arc;

use porthmos_exec::{CommandOutput, FakeExec};

use super::*;

const HELLO: &str = r#"{"type":"hello","api_versions":{"start":1,"end":1},"product_version":"porthmos-node 1","capabilities":["apps"]}"#;

fn says(exec: &FakeExec, stdout: &str) {
    exec.push(Ok(CommandOutput { stdout: stdout.into(), stderr: Vec::new(), status: Some(0) }));
}

fn server(answers: &[&str]) -> Arc<FakeExec> {
    let exec = FakeExec::new();
    says(&exec, "deploy\n");
    for answer in answers {
        says(&exec, &format!("{HELLO}\n{answer}\n"));
    }
    exec
}

#[tokio::test]
async fn pages_are_asked_from_where_the_last_ended() {
    let first = r#"{"type":"apps_page","entries":[{"entry":"project","project":"shop","environment":"prod","plan":"3f"}],"next":{"project":"shop"}}"#;
    let last = r#"{"type":"apps_page","entries":[{"entry":"app","project":"shop","name":"web","state":"failed","code":"deploy.start_failed","spec":{"image":"nginx:1","ports":[{"host":8080,"container":80}],"env":["TOKEN"]}}]}"#;
    let exec = server(&[first, last]);
    let Apps::Read { entries, truncated: false } = apps(exec.as_ref()).await else { panic!("apps") };
    let [AppEntry::Project(project), AppEntry::App(app)] = &entries[..] else { panic!("{entries:?}") };
    assert_eq!((project.plan.as_deref(), app.code.as_deref()), (Some("3f"), Some("deploy.start_failed")));
    assert_eq!(app.spec.as_ref().map(|spec| spec.env.clone()), Some(vec!["TOKEN".to_string()]));
    let asked = exec.calls()[2].input.clone();
    let asked = asked.split(|byte| *byte == b'\n').nth(1).expect("a question");
    let asked: Value = serde_json::from_slice(asked).unwrap();
    assert_eq!((&asked["type"], &asked["after"]["project"]), (&json!("apps"), &json!("shop")));
}

#[tokio::test]
async fn a_server_that_never_ends_is_cut_off() {
    let more = r#"{"type":"apps_page","entries":[],"next":{"project":"a"}}"#;
    let read = apps(server(&[more; MAX_PAGES]).as_ref()).await;
    assert_eq!(read, Apps::Read { entries: Vec::new(), truncated: true });
}

#[tokio::test]
async fn values_too_many_entries_and_rubbish_are_no_answer() {
    let values = r#"{"type":"apps_page","entries":[{"entry":"app","project":"s","name":"w","spec":{"image":"i","env":{"TOKEN":"secret"}}}]}"#;
    let one = r#"{"entry":"project","project":"s","environment":"p"}"#;
    let many = format!(r#"{{"type":"apps_page","entries":[{}]}}"#, vec![one; MAX_PER_PAGE + 1].join(","));
    for bad in [values, &many, "rubbish", r#"{"type":"checks_report"}"#] {
        assert_eq!(apps(server(&[bad]).as_ref()).await, Apps::NoAnswer, "{bad:.60}");
    }
}

#[tokio::test]
async fn an_older_node_or_a_refusal_says_so() {
    let refused = server(&[r#"{"type":"refused","code":"node.no_role"}"#]);
    assert_eq!(apps(refused.as_ref()).await, Apps::Refused("node.no_role".into()));
    let old = FakeExec::new();
    says(&old, "deploy\n");
    says(&old, &HELLO.replace("\"apps\"", "\"logs\""));
    assert_eq!(apps(old.as_ref()).await, Apps::NotOffered);
}
