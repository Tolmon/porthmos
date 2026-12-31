use porthmos_exec::{CommandOutput, FakeExec};
use porthmos_monitor::{PortsSnapshot, Socket, SocketProtocol, SocketState};

use super::*;
use crate::{Problem, Reason, Severity};

/// Trimmed `sshd -T` of a stock install.
const SSHD: &str = "port 22\npermitrootlogin without-password\npasswordauthentication no\n\
permitemptypasswords no\nkbdinteractiveauthentication no\nusepam yes\nmaxauthtries 6\n\
ciphers chacha20-poly1305@openssh.com,aes256-gcm@openssh.com\nmacs hmac-sha2-256,hmac-sha1\n\
kexalgorithms curve25519-sha256,diffie-hellman-group16-sha512";

fn answer(ssh: &str, certificates: &str) -> String {
    let part = |name: &str, body: &str| {
        let body = if body.is_empty() { String::new() } else { format!("{body}\n") };
        format!("porthmos:begin {name}\n{body}porthmos:end {name}\n")
    };
    part("ports", "") + &part("ssh", ssh) + &part("certificates", certificates)
}

fn snapshot(sockets: &[(SocketProtocol, &str)]) -> PortsSnapshot {
    let listening = sockets
        .iter()
        .map(|&(protocol, local)| Socket {
            protocol,
            local: local.into(),
            remote: "0.0.0.0:0".into(),
            state: SocketState::Listen,
            owner: None,
        })
        .collect();
    PortsSnapshot { listening, connections: vec![], interfaces: vec![], uid: 1000, problems: vec![] }
}

#[test]
fn only_risky_services_that_leave_the_machine_are_found() {
    use SocketProtocol::{Tcp, Udp};
    let open = snapshot(&[
        (Tcp, "0.0.0.0:22"),
        (Tcp, "127.0.0.1:5432"),
        (Tcp, "[::1]:6379"),
        (Tcp, "[::]:3306"),
        (Udp, "0.0.0.0:3306"),
        (Tcp, "192.0.2.7:2375"),
    ]);
    let found = report(Some(&open), &answer(SSHD, ""));
    let ports: Vec<u16> = found.areas[0]
        .findings
        .iter()
        .filter_map(|f| match f.problem {
            Problem::Port { port, .. } => Some(port),
            _ => None,
        })
        .collect();
    assert_eq!(ports, [2375, 3306]);
}

#[test]
fn a_stock_sshd_has_no_findings_and_a_weak_one_has_them_all() {
    let stock = ssh::read(&answer(SSHD, ""));
    assert_eq!((stock.state, stock.findings.len()), (State::Checked, 0));
    let weak = "permitrootlogin yes\npasswordauthentication yes\npermitemptypasswords yes\nmaxauthtries 20\n\
ciphers aes128-cbc\nmacs hmac-md5\nkexalgorithms diffie-hellman-group14-sha1";
    let found = ssh::read(&answer(weak, ""));
    assert_eq!(found.findings.len(), 5);
    assert!(found.findings.iter().any(|f| matches!(&f.problem, Problem::WeakAlgorithms(a) if a.len() == 3)));
    let keyboard = SSHD.replace("kbdinteractiveauthentication no", "kbdinteractiveauthentication yes");
    assert_eq!(ssh::read(&answer(&keyboard, "")).findings[0].problem, Problem::KeyboardPassword);
}

#[test]
fn what_cannot_be_read_is_unknown_and_never_fine() {
    let cut = "porthmos:begin ssh\npermitrootlogin no\n";
    for text in ["", cut, &answer("garbage", ""), &answer("", "")] {
        assert!(matches!(ssh::read(text).state, State::Unknown(Reason::Unreadable)), "{text:?}");
    }
    assert_eq!(ssh::read(&answer("porthmos:no-access", "")).state, State::Unknown(Reason::SshNeedsRoot));

    let state = |lines: &str| certificates::read(&answer(SSHD, lines)).state;
    assert_eq!(state(""), State::Unknown(Reason::NoCertificates));
    assert_eq!(state("no-openssl"), State::Unknown(Reason::NoOpenssl));
    assert_eq!(state("unread\t/etc/letsencrypt"), State::Unknown(Reason::CertificatesUnreadable));
    assert_eq!(state("ok\t/a\nunread\t/b"), State::Partial(Reason::CertificatesUnreadable));
    assert_eq!(state("ok\t/a\nnonsense"), State::Partial(Reason::CertificatesUnreadable));
    assert_eq!(certificates::read("porthmos:begin certificates\nok\t/a\n").state, State::Unknown(Reason::Unreadable));

    let nothing = report(None, "");
    assert_eq!((nothing.checked(), nothing.score()), (0, None));
    assert!(matches!(report(Some(&snapshot(&[])), "").areas[0].state, State::Partial(_)), "no readability mark");
}

#[test]
fn the_score_takes_points_off_what_was_found_and_stops_at_zero() {
    let fine = report(Some(&snapshot(&[])), &answer(SSHD, "ok\t/a"));
    assert_eq!((fine.checked(), fine.score()), (3, Some(100)));
    assert_eq!(fine.areas[3].state, State::NotChecked);

    let some = report(Some(&snapshot(&[])), &answer(SSHD, "expired\t/a\nexpired\t/b\nsoon\t/c"));
    assert_eq!(some.score(), Some(100 - Severity::High.points() - Severity::Medium.points()));

    use SocketProtocol::Tcp;
    let open = snapshot(&[(Tcp, "0.0.0.0:2375"), (Tcp, "0.0.0.0:3306"), (Tcp, "0.0.0.0:6379"), (Tcp, "0.0.0.0:23")]);
    assert_eq!(report(Some(&open), "").score(), Some(0));
}

fn ok(stdout: &str) -> Result<CommandOutput, porthmos_exec::ExecError> {
    Ok(CommandOutput { stdout: stdout.into(), stderr: vec![], status: Some(0) })
}

#[tokio::test]
async fn a_server_that_answers_nothing_is_refused() {
    let exec = FakeExec::new();
    exec.push(ok("rubbish"));
    exec.push(Ok(CommandOutput { stdout: vec![], stderr: vec![], status: Some(1) }));
    assert_eq!(scan(exec.as_ref()).await, Err(Refusal::Unreadable));
}
