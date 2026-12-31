use porthmos_exec::{ExecError, FakeExec};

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
    assert_eq!(probe(exec.as_ref()).await, Node::Ready { version, missing });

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
