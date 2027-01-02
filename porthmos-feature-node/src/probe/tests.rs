use porthmos_api::{MAX_MESSAGE_BYTES, Message, decode};
use porthmos_exec::{ExecError, FakeExec};
use porthmos_ops::Subject;

use super::*;

fn output(stdout: &str, stderr: &str, status: u32) -> Result<CommandOutput, ExecError> {
    Ok(CommandOutput { stdout: stdout.into(), stderr: stderr.into(), status: Some(status) })
}

async fn found(result: Result<CommandOutput, ExecError>) -> Node {
    let exec = FakeExec::new();
    exec.push(result);
    probe(exec.as_ref()).await
}

fn hello(versions: (u32, u32), capabilities: &str) -> String {
    let (from, to) = versions;
    format!(
        "{{\"type\":\"hello\",\"api_versions\":{{\"start\":{from},\"end\":{to}}},\
         \"product_version\":\"porthmos-node 0.1.0\",\"capabilities\":[{capabilities}]}}\n"
    )
}

#[tokio::test]
async fn an_old_node_lacks_what_it_does_not_advertise() {
    let exec = FakeExec::new();
    exec.push(output(&hello((1, 1), r#""events","control","secret_write","later_thing""#), "", 0));
    let version = "porthmos-node 0.1.0".to_string();
    let missing = vec![Part::Discovery, Part::Metrics, Part::Checks, Part::Logs, Part::Write, Part::Secrets];
    assert_eq!(probe(exec.as_ref()).await, Node::Ready { version, missing, host: Host::NotOffered });

    let call = exec.calls().remove(0);
    assert_eq!(call.command, Command::new("porthmos-node").arg("bridge"));
    let sent = call.input.strip_suffix(b"\n").expect("one line");
    assert!(matches!(decode(sent), Ok(Message::Hello(_))), "only a hello is sent");
}

#[tokio::test]
async fn a_node_with_everything_lacks_nothing() {
    let all = r#""events","control","discovery","write","metrics","checks","logs","secret_write","secret_list""#;
    let node = found(output(&hello((1, 1), all), "", 0)).await;
    assert!(matches!(node, Node::Ready { missing, .. } if missing.is_empty()));
}

#[tokio::test]
async fn a_node_of_other_wire_versions_is_not_used() {
    assert!(matches!(found(output(&hello((2, 3), ""), "", 0)).await, Node::TooNew { .. }));
}

#[tokio::test]
async fn what_is_not_a_hello_is_told_apart() {
    let cases = [
        (output("", "sh: porthmos-node: not found\n", 127), Node::Absent),
        (output("", "cannot reach the Node at /run/x: Permission denied (os error 13)\n", 1), Node::Denied),
        (output("", "cannot reach the Node at /run/x: Connection refused (os error 111)\n", 1), Node::Silent),
        (output("{\"type\":\"refused\",\"code\":\"node.busy\"}\n", "", 0), Node::Refused("node.busy".into())),
        (output("Welcome to web-1!\n", "", 0), Node::Silent),
        (output(&"x".repeat(MAX_MESSAGE_BYTES + 1), "", 0), Node::Silent),
        (output(&hello((1, 1), "\"bad\\u001bname\""), "", 0), Node::Silent),
        (Err(ExecError::new("exec.ssh_channel_failed")), Node::Unreachable),
    ];
    for (answer, expected) in cases {
        assert_eq!(found(answer).await, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_that_never_answers_is_given_up_on() {
    let exec = FakeExec::new();
    exec.hang();
    assert_eq!(probe(exec.as_ref()).await, Node::Unreachable);
}

/// A Node that answers `discovery`: its hello, then `account`, then what it says to the question.
async fn asked(account: &str, answer: &str) -> (Host, Vec<(Command, Vec<u8>)>) {
    let greeting = hello((1, 1), r#""discovery""#);
    let exec = FakeExec::new();
    exec.push(output(&greeting, "", 0));
    exec.push(output(account, "", 0));
    exec.push(output(&format!("{greeting}{answer}"), "", 0));
    let Node::Ready { host, .. } = probe(exec.as_ref()).await else { panic!("a Node") };
    (host, exec.calls().into_iter().map(|call| (call.command, call.input)).collect())
}

fn report(body: &str) -> String {
    format!("{{\"type\":\"discovery_report\"{body}}}\n")
}

#[tokio::test]
async fn the_host_is_asked_as_the_account_the_node_sees() {
    let answer = report(r#","report":{"at":1,"virtualization":{"cpu":true,"kvm":true,"libvirt":false}}"#);
    let (host, calls) = asked("deploy\n", &answer).await;
    let expected = Virtualization { cpu: Some(true), kvm: true, nested: None, libvirt: false };
    assert_eq!(host, Host::Reported(expected));
    assert_eq!(calls[1].0, Command::new("id").arg("-un"));
    let mut lines = calls[2].1.split(|byte| *byte == b'\n');
    assert!(matches!(decode(lines.next().unwrap()), Ok(Message::Hello(_))));
    let question = discovery::decode(lines.next().unwrap()).expect("a question");
    assert_eq!(question, discovery::Message::Discovery { subject: Subject::user("deploy") });
}

#[tokio::test]
async fn what_is_not_a_report_of_virtualization_is_no_report() {
    let cases = [
        (report(""), Host::NotYet),
        (report(r#","report":{"at":1}"#), Host::NotRead),
        (
            "{\"type\":\"refused\",\"code\":\"node.identity_mismatch\"}\n".into(),
            Host::Refused("node.identity_mismatch".into()),
        ),
        (report(r#","report":{"at":1,"virtualization":{"kvm":"yes"}}"#), Host::NoAnswer),
        (report(r#","report":{"at":1,"virtualization":{"libvirt":true}}"#), Host::NoAnswer),
        ("x".repeat(MAX_MESSAGE_BYTES + 1), Host::NoAnswer),
        (String::new(), Host::NoAnswer),
    ];
    for (answer, expected) in cases {
        assert_eq!(asked("deploy\n", &answer).await.0, expected);
    }
}

#[tokio::test]
async fn a_strange_account_name_is_not_sent() {
    for account in ["", "a\u{1b}b\n", "two\nlines\n"] {
        let (host, calls) = asked(account, "").await;
        assert_eq!((host, calls.len()), (Host::NoAnswer, 2), "{account:?}");
    }
}
