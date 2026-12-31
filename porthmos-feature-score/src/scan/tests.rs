use porthmos_exec::{CommandOutput, FakeExec};
use porthmos_monitor::{PortsSnapshot, Socket, SocketProtocol, SocketState};

use super::*;
use crate::{Job, Problem, Reason, Schedule, Severity, State, Tool};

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

fn backups(lines: &str) -> String {
    format!("porthmos:begin backups\n{lines}porthmos:end backups\n")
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
    let found = answer(SSHD, "ok\t/a") + &backups("job\trestic\tsystem-timer\ndone\n");
    let fine = report(Some(&snapshot(&[])), &found);
    assert_eq!((fine.checked(), fine.score()), (4, Some(100)));
    let none = report(Some(&snapshot(&[])), &(answer(SSHD, "ok\t/a") + &backups("done\n")));
    assert_eq!(none.score(), Some(100 - Severity::Medium.points()));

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

#[test]
fn backups_are_none_found_only_when_everything_was_read() {
    let read = |lines: &str| super::backups::read(&backups(lines));
    let none = read("done\n");
    assert_eq!((none.state, &none.findings[0].problem), (State::Checked, &Problem::NoBackupJob));
    for (lines, state) in [
        ("unread\troot\ndone\n", State::Unknown(Reason::BackupsNeedRoot)),
        ("unread\tfile\ndone\n", State::Unknown(Reason::BackupsUnreadable)),
        ("job\trestic -p secret\tsystem-cron\ndone\n", State::Unknown(Reason::BackupsUnreadable)),
        ("", State::Unknown(Reason::Unreadable)),
        ("job\tborg\tuser-cron\n", State::Unknown(Reason::Unreadable)),
        ("job\tborg\tuser-cron\nunread\troot\ndone\n", State::Partial(Reason::BackupsNeedRoot)),
    ] {
        let found = read(lines);
        assert_eq!((found.state, found.findings.len()), (state, 0), "{lines:?}");
    }
    let found = read("job\tborgmatic\tsystem-timer\njob\tborgmatic\tsystem-timer\ndone\n");
    assert_eq!(found.jobs, [Job { tool: Tool::Borgmatic, schedule: Schedule::SystemTimer }]);
}

/// A sample server's files, in a folder of their own that is removed afterwards.
#[cfg(unix)]
struct Tree(std::path::PathBuf);

#[cfg(unix)]
impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("porthmos-score-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tree = Self(root);
        for (path, text) in [("etc/passwd", "ann:x:1000:1000::/home/ann:/bin/sh\n")].iter().chain(files) {
            let path = tree.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        tree
    }

    /// What `backups.sh` prints for it. The tests may run without root, so that line is left out.
    fn scan(&self) -> Vec<String> {
        use std::io::Write;
        use std::process::Stdio;
        let mut sh = std::process::Command::new("sh")
            .arg("-s")
            .env("LC_ALL", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let script = format!("R='{}'\n{}", self.0.display(), include_str!("backups.sh"));
        sh.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
        let output = String::from_utf8(sh.wait_with_output().unwrap().stdout).unwrap();
        assert!(!output.contains("hunter2"), "a password left the script: {output}");
        output.lines().filter(|line| *line != "unread\troot").map(str::to_string).collect()
    }
}

#[cfg(unix)]
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
#[test]
fn the_script_finds_cron_jobs_and_the_scripts_they_run() {
    let tree = Tree::new(
        "cron",
        &[
            ("etc/crontab", "RESTIC_PASSWORD=hunter2\n17 * * * * root run-parts /etc/cron.hourly\n"),
            ("etc/cron.d/borgmatic", "0 3 * * * root PATH=$PATH:/usr/local/bin /usr/bin/borgmatic --verbosity -1\n"),
            ("etc/cron.daily/db", "#!/bin/sh\nexport BORG_PASSPHRASE=hunter2\nborg --verbose \\\n  create ::x /srv\n"),
            ("var/spool/cron/crontabs/ann", "@daily RESTIC_PASSWORD=hunter2 /usr/local/bin/nightly.sh hunter2\n"),
            ("usr/local/bin/nightly.sh", "#!/bin/bash\nrestic -r sftp:u:hunter2@h:/r backup /home\n"),
        ],
    );
    assert_eq!(
        tree.scan(),
        ["job\tborg\tsystem-cron", "job\tborgmatic\tsystem-cron", "job\trestic\tuser-cron", "done"]
    );
}

#[cfg(unix)]
#[test]
fn the_script_finds_only_enabled_timers_of_the_system_and_of_users() {
    let service = |command: &str| format!("[Service]\nEnvironment=RESTIC_PASSWORD=hunter2\nExecStart={command}\n");
    let restic = service("-/usr/bin/restic --password-command 'echo hunter2' backup /etc");
    let profile = service("/usr/bin/resticprofile --name %i run-schedule backup@%i");
    let own = service("%h/bin/save");
    let off = service("/usr/bin/borg create ::x /");
    let tree = Tree::new(
        "timers",
        &[
            ("etc/systemd/system/nightly.timer", "[Timer]\nOnCalendar=daily\nUnit=save.service\n"),
            ("etc/systemd/system/save.service", &restic),
            ("etc/systemd/system/timers.target.wants/nightly.timer", ""),
            ("usr/lib/systemd/system/profile@.timer", "[Timer]\nOnCalendar=daily\n"),
            ("usr/lib/systemd/system/profile@.service", &profile),
            ("etc/systemd/system/timers.target.wants/profile@web.timer", ""),
            ("etc/systemd/system/off.timer", "[Timer]\nOnCalendar=daily\n"),
            ("etc/systemd/system/off.service", &off),
            ("home/ann/.config/systemd/user/home.timer", "[Timer]\nOnCalendar=daily\n"),
            ("home/ann/.config/systemd/user/home.service", &own),
            ("home/ann/.config/systemd/user/timers.target.wants/home.timer", ""),
            ("home/ann/bin/save", "#!/bin/sh\nautorestic backup -a\n"),
        ],
    );
    assert_eq!(
        tree.scan(),
        ["job\tautorestic\tuser-timer", "job\trestic\tsystem-timer", "job\tresticprofile\tsystem-timer", "done"]
    );
}

#[cfg(unix)]
#[test]
fn the_script_does_not_take_other_commands_for_backup_jobs() {
    let tree = Tree::new(
        "none",
        &[(
            "etc/cron.d/other",
            "# 0 1 * * * root restic backup /\n\
             0 1 * * * root restic forget --tag backup --prune\n\
             0 2 * * * root borg prune ::\n\
             0 3 * * * root borgmatic check\n\
             0 4 * * * root which borg create\n\
             0 5 * * * root rm -r /var/log/borgmatic; echo restic backup done\n",
        )],
    );
    assert_eq!(tree.scan(), ["done"]);
}

#[tokio::test]
async fn the_inventory_lists_certificates_even_when_the_ports_cannot_be_read() {
    let exec = FakeExec::new();
    exec.push(ok("rubbish"));
    exec.push(ok(&answer("", "ok\t/a\nsoon\t/b\nexpired\t/c\nunread\t/d\nnonsense")));
    let found = inventory(exec.as_ref()).await.unwrap();
    assert_eq!(found.ports, Part { state: State::Unknown(Reason::Sockets), items: vec![] });
    let listed: Vec<(&str, Expiry)> =
        found.certificates.items.iter().map(|one| (one.path.as_str(), one.expiry)).collect();
    assert_eq!(listed, [("/a", Expiry::Valid), ("/b", Expiry::Soon), ("/c", Expiry::Expired)]);
    assert_eq!(found.certificates.state, State::Partial(Reason::CertificatesUnreadable));
}
