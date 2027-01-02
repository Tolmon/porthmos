use porthmos_api::MAX_MESSAGE_BYTES;
use porthmos_api::discovery::{Message, Report, Service, encode};
use porthmos_exec::{CommandOutput, FakeExec};

use super::*;

const NOW: u64 = 1_800_000_000;
const HELLO: &str = "{\"type\":\"hello\",\"api_versions\":{\"start\":1,\"end\":1},\
                     \"product_version\":\"porthmos-node 0.1.0\",\"capabilities\":[\"discovery\"]}\n";

fn service(name: &str, boot: Option<&str>) -> Service {
    Service {
        name: name.into(),
        description: "Web server".into(),
        load: "loaded".into(),
        active: "active".into(),
        sub: "running".into(),
        boot: boot.map(Into::into),
    }
}

fn report(age: u64, services: Vec<Service>) -> Report {
    Report { at: (NOW - age) * 1000, services: Some(services), ..Report::default() }
}

async fn asked(bridge: &str, status: u32) -> Option<String> {
    let exec = FakeExec::new();
    for (stdout, status) in [(format!("sam\n1000\n{NOW}\n"), 0), (bridge.to_string(), status)] {
        exec.push(Ok(CommandOutput { stdout: stdout.into_bytes(), stderr: Vec::new(), status: Some(status) }));
    }
    services(exec, "t0".into()).await
}

async fn answered(report: Report) -> Option<String> {
    let line = encode(&Message::DiscoveryReport { report: Some(Box::new(report)) }).unwrap();
    asked(&format!("{HELLO}{}\n", String::from_utf8(line).unwrap()), 0).await
}

#[tokio::test]
async fn a_recent_whole_list_is_written_as_the_parser_reads_it() {
    let listing =
        answered(report(5, vec![service("nginx.service", Some("enabled")), service("a.service", None)])).await;

    let expected = "@@t0:os\nLinux\n@@t0:uid\n1000\n@@t0:systemd\nyes\n\
                    @@t0:units\nnginx.service loaded active running Web server\n\
                    a.service loaded active running Web server\n\
                    @@t0:files\nnginx.service enabled\n@@t0:end\n";
    assert_eq!(listing.as_deref(), Some(expected));
}

#[tokio::test]
async fn an_old_cut_empty_or_shifted_list_is_not_used() {
    let one = || vec![service("a.service", None)];
    let cut = Report { truncated: true, ..report(5, one()) };
    let without = Report { services: None, ..report(5, one()) };
    let spaced = report(5, vec![service("a b.service", None)]);
    for unusable in [report(MAX_AGE_SECONDS + 1, one()), cut, without, report(5, Vec::new()), spaced] {
        assert_eq!(answered(unusable).await, None);
    }
}

#[tokio::test]
async fn no_node_gives_nothing() {
    assert_eq!(asked("", 127).await, None);
    assert_eq!(asked("Welcome!\n", 0).await, None);
    assert_eq!(asked(&format!("{HELLO}{{\"type\":\"refused\",\"code\":\"node.denied\"}}\n"), 0).await, None);
    assert_eq!(asked(&format!("{HELLO}{}\n", "x".repeat(MAX_MESSAGE_BYTES + 1)), 0).await, None);
}
