use porthmos_api::discovery::{Cpu, Host, Interface, Memory};
use porthmos_api::processes::Process as Listed;
use porthmos_exec::{CommandOutput, FakeExec};

use super::*;

const NOW: u64 = 1_800_000_000;
const HELLO: &str = "{\"type\":\"hello\",\"api_versions\":{\"start\":1,\"end\":1},\
                     \"product_version\":\"porthmos-node 0.1.0\",\"capabilities\":[\"discovery\",\"processes\"]}\n";

fn report() -> Report {
    let interface = |name: &str| Interface {
        name: name.into(),
        up: None,
        mac: None,
        mtu: None,
        rx_bytes: 1,
        tx_bytes: 1,
        rx_per_second: Some(2),
        tx_per_second: Some(3),
        addresses: Vec::new(),
    };
    Report {
        at: (NOW - 5) * 1000,
        host: Some(Host { hostname: Some("web\u{202e}1".into()), ..Host::default() }),
        cpu: Some(Cpu { cores: Some(2), percent: Some(10.0) }),
        memory: Some(porthmos_api::discovery::Memory { total: 2, available: 1, swap_total: 0, swap_free: 0 }),
        interfaces: vec![interface("lo"), interface("eth0")],
        problems: vec!["containers".into()],
        ..Report::default()
    }
}

fn process(pid: u32) -> Listed {
    Listed { pid, uid: 0, command: "sshd".into(), cpu_percent: Some(1.0), ..Listed::default() }
}

fn page(processes: Vec<Listed>, more: bool) -> processes::Message {
    let at = (NOW - 5) * 1000;
    processes::Message::ProcessesPage { at, uid: 1000, processes, more, truncated: false, problem: None }
}

fn lines(messages: &[Vec<u8>]) -> String {
    messages.iter().fold(HELLO.into(), |all, line| all + std::str::from_utf8(line).unwrap() + "\n")
}

async fn asked(mounts: &str, report: Report, pages: &[processes::Message]) -> Option<(Snapshot, Duration)> {
    let exec = FakeExec::new();
    let report = discovery::Message::DiscoveryReport { report: Some(Box::new(report)) };
    let pages: Vec<_> = pages.iter().map(|page| processes::encode(page).unwrap()).collect();
    for stdout in [format!("sam\n1000\n{NOW}\n{mounts}"), lines(&[discovery::encode(&report).unwrap()]), lines(&pages)]
    {
        exec.push(Ok(CommandOutput { stdout: stdout.into_bytes(), stderr: Vec::new(), status: Some(0) }));
    }
    health(exec).await
}

#[tokio::test]
async fn a_whole_recent_reading_is_the_snapshot_the_probe_would_make() {
    let pages = [page(vec![process(1)], true), page(vec![process(2)], false)];
    let (snapshot, age) = asked("", report(), &pages).await.unwrap();

    assert_eq!(age, Duration::from_secs(5));
    assert_eq!((snapshot.uid, snapshot.host.hostname.as_deref()), (1000, Some("web1")));
    assert_eq!(snapshot.processes.iter().map(|process| process.pid).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(snapshot.interfaces.iter().map(|each| each.name.as_str()).collect::<Vec<_>>(), ["eth0", "lo"]);
}

#[tokio::test]
async fn anything_less_than_the_probe_would_show_gives_nothing() {
    let whole = || vec![page(vec![process(1)], false)];
    assert!(asked("", report(), &whole()).await.is_some());
    assert!(asked("a /tmp/x ext4 rw 0 0\n", report(), &whole()).await.is_none());
    for less in [
        Report { truncated: true, ..report() },
        Report { problems: vec!["disks".into()], ..report() },
        Report { cpu: Some(Cpu { cores: Some(2), percent: None }), ..report() },
        Report { memory: None::<Memory>, ..report() },
        Report { at: (NOW - MAX_AGE_SECONDS - 1) * 1000, ..report() },
    ] {
        assert!(asked("", less.clone(), &whole()).await.is_none(), "{less:?}");
    }
    let one = || page(vec![process(1)], false);
    let processes::Message::ProcessesPage { at, processes, .. } = one() else { unreachable!() };
    let changed = |uid, truncated, problem: Option<&str>| processes::Message::ProcessesPage {
        at,
        uid,
        processes: processes.clone(),
        more: false,
        truncated,
        problem: problem.map(Into::into),
    };
    for less in [
        vec![page(vec![Listed { redacted: true, ..process(1) }], false)],
        vec![page(vec![process(1)], true)],
        vec![page(vec![Listed { cpu_percent: None, ..process(1) }], false)],
        vec![changed(0, false, None)],
        vec![changed(1000, true, None)],
        vec![changed(1000, false, Some("processes.hidden"))],
        vec![],
    ] {
        assert!(asked("", report(), &less).await.is_none(), "{less:?}");
    }
}

#[tokio::test]
async fn a_viewer_is_refused_and_gets_nothing() {
    let exec = FakeExec::new();
    let report = discovery::Message::DiscoveryReport { report: Some(Box::new(report())) };
    for stdout in [
        format!("sam\n1000\n{NOW}\n"),
        lines(&[discovery::encode(&report).unwrap()]),
        format!("{HELLO}{{\"type\":\"refused\",\"code\":\"node.needs_operator\"}}\n"),
    ] {
        exec.push(Ok(CommandOutput { stdout: stdout.into_bytes(), stderr: Vec::new(), status: Some(0) }));
    }
    assert!(health(exec).await.is_none());
}
