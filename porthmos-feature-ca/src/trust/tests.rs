use std::sync::atomic::{AtomicBool, Ordering};

use porthmos_exec::{CommandOutput, ExecError, FakeExec};

use super::*;

const CA: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB9dG4kjRhQTtWTVzd2t27+t0DEHBPW7iOD23TUiYLio";

fn exit(status: u32, stdout: &str) -> CommandOutput {
    CommandOutput { status: Some(status), stdout: stdout.into(), stderr: Vec::new() }
}

/// A server whose preflight answers `seen`, and whose blueprint check fails until the action has run.
fn server(seen: &'static str) -> std::sync::Arc<FakeExec> {
    let exec = FakeExec::new();
    let applied = std::sync::atomic::AtomicBool::new(false);
    let blueprint = blueprint().unwrap();
    let step = blueprint.steps()[0].clone();
    exec.respond_with(move |command| {
        use std::sync::atomic::Ordering::SeqCst;
        let porthmos_exec::Invocation::Shell(line) = &command.invocation else {
            return Ok(exit(0, "ID=debian\n"));
        };
        Ok(if *line == step.check {
            exit(u32::from(!applied.load(SeqCst)), "")
        } else if *line == step.action {
            applied.store(true, SeqCst);
            exit(0, "")
        } else if line.contains("echo trusted") {
            exit(0, seen)
        } else {
            exit(0, "")
        })
    });
    exec
}

fn lines(exec: &FakeExec) -> Vec<String> {
    exec.calls()
        .into_iter()
        .filter_map(|call| match call.command.invocation {
            porthmos_exec::Invocation::Shell(line) => Some(line),
            porthmos_exec::Invocation::Program { .. } => None,
        })
        .collect()
}

async fn run(exec: &FakeExec, login: Result<(), String>) -> Result<Vec<String>, TrustError> {
    let users = vec!["anna".to_string()];
    let trust = Trust { ca_key: CA, recovery_key: CA, account: "deploy", users: &users, me: "owner", serials: &[] };
    trust_server(exec, &trust, async { login }).await
}

/// A connection that can be cut.
struct Dropping {
    inner: std::sync::Arc<FakeExec>,
    dropped: AtomicBool,
}

#[porthmos_vfs::async_trait]
impl Exec for Dropping {
    async fn run_with_input(&self, command: &Command, input: &[u8]) -> Result<CommandOutput, ExecError> {
        if self.dropped.load(Ordering::SeqCst) {
            return Ok(exit(255, ""));
        }
        self.inner.run_with_input(command, input).await
    }
}

/// The line that sets the server's timer, with the undo script in it.
fn armed(lines: &[String]) -> usize {
    lines.iter().position(|line| line.contains("systemd-run")).unwrap()
}

fn reverses(line: &str) -> bool {
    line.contains("rm -f \"$f\"")
}

#[tokio::test]
async fn a_tested_login_stops_the_timer_and_drops_the_backup() {
    let exec = server("");
    assert_eq!(run(&exec, Ok(())).await, Ok(Vec::new()));
    let lines = lines(&exec);
    let inputs = lines.iter().position(|line| line.contains("'porthmos-user:anna' > \"$i/principals/deploy\""));
    assert!(armed(&lines) < inputs.unwrap(), "the timer is set before the first change");
    assert_eq!(lines.last().unwrap(), &disarm_undo());
}

#[tokio::test]
async fn a_failed_login_on_a_new_server_removes_the_trust() {
    let exec = server("");
    assert_eq!(run(&exec, Err("refused".into())).await, Err(TrustError::Undone("refused".into())));
    let lines = lines(&exec);
    let script = &lines[armed(&lines)];
    assert!(script.contains(&format!("mv {BEFORE} {INPUTS}")) && reverses(script));
    assert!(lines.last().unwrap().ends_with(&format!("sh {UNDO}")));
}

#[tokio::test]
async fn a_failed_login_on_a_trusted_server_applies_the_old_inputs_again() {
    let exec = server("trusted\n");
    assert!(matches!(run(&exec, Err("refused".into())).await, Err(TrustError::Undone(_))));
    let lines = lines(&exec);
    let script = &lines[armed(&lines)];
    assert!(!reverses(script));
    assert!(script.contains(&format!("mv {APPLIED} {SSHD_FILES}")));
}

#[tokio::test]
async fn a_link_dropped_before_the_test_leaves_the_server_to_undo() {
    let exec = server("");
    let link = Dropping { inner: exec.clone(), dropped: false.into() };
    let users = vec!["anna".to_string()];
    let trust = Trust { ca_key: CA, recovery_key: CA, account: "deploy", users: &users, me: "owner", serials: &[] };
    let outcome = trust_server(&link, &trust, async {
        link.dropped.store(true, Ordering::SeqCst);
        Err("connection lost".to_string())
    })
    .await;
    assert!(matches!(outcome, Err(TrustError::NotUndone(_))), "{outcome:?}");
    let lines = lines(&exec);
    assert!(lines[armed(&lines)].contains(&format!("--unit={UNIT}")));
    assert!(!lines.contains(&disarm_undo()), "the timer still runs");
}

#[tokio::test]
async fn a_server_still_waiting_to_undo_is_left_alone() {
    let exec = server("pending\n");
    assert_eq!(run(&exec, Ok(())).await, Err(TrustError::Pending));
    assert_eq!(lines(&exec).len(), 1);
}

#[tokio::test]
async fn a_server_with_another_authority_is_left_alone() {
    let exec = server("other\n");
    assert_eq!(run(&exec, Ok(())).await, Err(TrustError::OtherAuthority));
    assert_eq!(lines(&exec).len(), 1);
}

#[test]
fn only_a_plain_public_key_and_account_reach_the_server() {
    assert_eq!(key_line(&format!("{CA} it's mine\n")).as_deref(), Some(CA));
    assert_eq!(key_line(&format!("command=\"x\" {CA}")), None);
    assert!(valid_account("root") && valid_account("_svc-1"));
    for bad in ["", "1a", "a b", "a/../b", "a'b", "-a"] {
        assert!(!valid_account(bad), "{bad}");
    }
}

#[tokio::test]
async fn an_account_that_would_reach_the_shell_runs_nothing() {
    let exec = server("");
    let users = vec!["anna".to_string()];
    let trust =
        Trust { ca_key: CA, recovery_key: CA, account: "x\"; reboot", users: &users, me: "owner", serials: &[] };
    assert!(trust_server(exec.as_ref(), &trust, async { Ok(()) }).await.is_err());
    assert!(exec.calls().is_empty());
}

#[cfg(unix)]
#[test]
fn accounts_that_listed_roles_go_to_the_owner_and_others_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let principals = dir.path().join("principals");
    std::fs::create_dir_all(&principals).unwrap();
    for (account, listed) in [("root", "porthmos-role:operator\n"), ("anna", "porthmos-user:anna\n")] {
        std::fs::write(principals.join(account), listed).unwrap();
    }
    let users = vec!["bob".to_string()];
    let trust = Trust { ca_key: CA, recovery_key: CA, account: "bob", users: &users, me: "owner", serials: &[] };
    let script = write_inputs(&trust).replace(INPUTS, dir.path().to_str().unwrap()).replace(" /etc/porthmos ", " ");
    let output = std::process::Command::new("sh").args(["-c", &script]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "root\n");
    let listed = |account| std::fs::read_to_string(principals.join(account)).unwrap();
    assert_eq!(listed("root"), "porthmos-user:owner\n");
    assert_eq!(listed("anna"), "porthmos-user:anna\n");
    assert_eq!(listed("bob"), "porthmos-user:bob\n");
}

#[tokio::test]
async fn revoking_adds_the_serials_under_the_timer_and_tests_a_login() {
    let exec = server("trusted\n");
    assert_eq!(revoke_server(exec.as_ref(), CA, &[3, 7], async { Ok(()) }).await, Ok(()));
    let lines = lines(&exec);
    let added = lines.iter().position(|line| line.contains("'3' '7'")).unwrap();
    assert!(armed(&lines) < added);
    assert_eq!(lines.last().unwrap(), &disarm_undo());

    let exec = server("trusted\n");
    let outcome = revoke_server(exec.as_ref(), CA, &[3], async { Err("refused".into()) }).await;
    assert_eq!(outcome, Err(TrustError::Undone("refused".into())));
}

#[tokio::test]
async fn a_server_that_does_not_trust_the_authority_gets_no_revocation() {
    let exec = server("");
    assert_eq!(revoke_server(exec.as_ref(), CA, &[3], async { Ok(()) }).await, Err(TrustError::NotTrusted));
    assert_eq!(lines(&exec).len(), 1);
}

#[cfg(unix)]
fn sh(script: &str) {
    let output = std::process::Command::new("sh").args(["-c", script]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[cfg(unix)]
#[test]
fn serials_are_added_to_the_servers_list_and_none_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let list = dir.path().join("revoked");
    // No newline at the end, as an editor can leave it.
    std::fs::write(&list, "5\n9").unwrap();
    sh(&format!("set -e; i={}\n{}", dir.path().display(), add_revoked(&[9, 12])));
    let mut listed: Vec<String> = std::fs::read_to_string(&list).unwrap().lines().map(String::from).collect();
    listed.sort();
    assert_eq!(listed, ["12", "5", "9"]);
    assert_eq!(add_revoked(&[]), "");
}

/// Runs the undo of a trusted server in a scratch directory, with `sshd` and `systemctl` left out.
#[cfg(unix)]
#[test]
fn the_undo_restores_the_sshd_settings_and_the_list_they_name_exists() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let list = format!("{root}/list");
    let before = format!("# Porthmos certificate authority\nRevokedKeys {list}\n");
    let script = arm_undo(true).unwrap();
    let body = script.split_once("<<'PORTHMOS_UNDO'\n").unwrap().1.split_once("\nPORTHMOS_UNDO").unwrap().0;
    let body = body
        .replace("/usr/sbin/sshd -t", "true")
        .replace("! systemctl is-active -q ssh", "true")
        .replace(CONFIG, &format!("{root}/conf"))
        .replace(APPLIED_CONF, &format!("{root}/conf.before"))
        .replace(SSHD_FILES, &format!("{root}/sshd"))
        .replace("/etc/porthmos/", &format!("{root}/"));
    std::fs::write(format!("{root}/conf"), "changed\n").unwrap();
    std::fs::write(format!("{root}/conf.before"), &before).unwrap();
    sh(&body);
    assert_eq!(std::fs::read_to_string(format!("{root}/conf")).unwrap(), before);
    assert!(std::path::Path::new(&list).exists(), "sshd would refuse every key");
}

#[tokio::test]
async fn the_accounts_of_a_trusting_server_are_read_and_an_untrusting_one_has_none() {
    let exec = server("trusted\nanna porthmos-user:anna\n");
    // The fake answers this read, which also says "echo trusted", with `seen`.
    let listed_there = listed(exec.as_ref()).await.unwrap();
    assert_eq!(listed_there, Some(vec![("anna".into(), "porthmos-user:anna".into())]));
    assert_eq!(listed(server("").as_ref()).await.unwrap(), None);
}

#[tokio::test]
async fn cleanup_reports_what_was_done_and_left() {
    let exec = FakeExec::new();
    exec.respond_with(|command| {
        let porthmos_exec::Invocation::Shell(line) = &command.invocation else {
            return Ok(exit(0, "ID=debian\n"));
        };
        let said = if line.contains("journalctl") {
            "ended\nended\n"
        } else {
            "kept ops shared\nungrouped carol\nremoved carol\nremoved ops\nkept boss owner\n"
        };
        Ok(exit(0, said))
    });
    let cleanup = Cleanup { ca_key: CA, serials: &[7, 9], user: Some("carol"), login: "porthmos" };
    let cleaned = clean_server(exec.as_ref(), &cleanup).await.unwrap();
    assert_eq!(cleaned.ended, 2);
    assert_eq!(cleaned.removed, ["carol", "ops"]);
    assert_eq!(cleaned.ungrouped, ["carol"]);
    assert_eq!(cleaned.kept, [("ops".into(), Kept::Shared), ("boss".into(), Kept::LastOwner)]);
    let scripts = lines(&exec);
    assert!(scripts[0].contains("serials='7 9'") && scripts[1].contains("porthmos-user:carol"));
}

#[tokio::test]
async fn a_device_touches_no_account_and_a_name_that_is_not_plain_touches_nothing() {
    let exec = server("");
    let cleanup = Cleanup { ca_key: CA, serials: &[7], user: None, login: "porthmos" };
    clean_server(exec.as_ref(), &cleanup).await.unwrap();
    assert!(!lines(&exec)[0].contains("gpasswd"));
    let exec = server("");
    let cleanup = Cleanup { user: Some("a'; reboot"), ..cleanup };
    assert!(clean_server(exec.as_ref(), &cleanup).await.is_err());
    assert!(lines(&exec).is_empty());
}

/// Runs the removal of `bob` against fake account tools. `bob` and `carol` list only him; `owners` is the
/// membership of `porthmos-owner`, and everyone is in the two other groups.
#[cfg(unix)]
fn removing_bob(owners: &str) -> (String, String) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    for folder in ["sshd/principals", "bin", "groups"] {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    std::fs::write(dir.path().join("sshd/principals/bob"), "porthmos-user:bob\n").unwrap();
    for (group, members) in [("porthmos", "bob,carol"), ("porthmos-operator", "bob"), ("porthmos-owner", owners)] {
        std::fs::write(dir.path().join("groups").join(group), format!("{members}\n")).unwrap();
    }
    for (tool, body) in [
        ("getent", format!("echo \"$2:x:1:$(cat {root}/groups/$2)\"")),
        ("id", "echo 1000".to_string()),
        ("gpasswd", format!("echo \"$2 $3\" >> {root}/removed")),
    ] {
        let path = dir.path().join("bin").join(tool);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let script = remove_user("bob", "root")
        .replace(SSHD_FILES, &format!("{root}/sshd"))
        .replace(INPUTS, &format!("{root}/inputs"))
        .replace("/etc/porthmos/", &format!("{root}/"));
    let path = format!("{root}/bin:{}", std::env::var("PATH").unwrap());
    let output = std::process::Command::new("sh").args(["-c", &script]).env("PATH", path).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let said = String::from_utf8(output.stdout).unwrap();
    (said, std::fs::read_to_string(dir.path().join("removed")).unwrap_or_default())
}

#[cfg(unix)]
#[test]
fn the_only_owner_of_the_node_stays_in_every_porthmos_group() {
    let (said, removed) = removing_bob("bob");
    assert_eq!(removed, "", "a role needs the viewer's group, so leaving it takes the owner's away too");
    assert_eq!(said, "kept bob owner\nremoved bob\n");

    let (said, removed) = removing_bob("bob,carol");
    assert_eq!(removed, "bob porthmos\nbob porthmos-operator\nbob porthmos-owner\n");
    assert_eq!(said, "ungrouped bob\nremoved bob\n");
}
