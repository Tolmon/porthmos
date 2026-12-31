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

async fn run(exec: &FakeExec, login: Result<(), String>) -> Result<(), TrustError> {
    let roles = vec!["operator".to_string()];
    let trust = Trust { ca_key: CA, recovery_key: CA, account: "deploy", roles: &roles };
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
    assert_eq!(run(&exec, Ok(())).await, Ok(()));
    let lines = lines(&exec);
    let inputs = lines.iter().position(|line| line.contains("'porthmos-role:operator' > \"$i/principals/deploy\""));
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
    assert!(script.contains(&blueprint().unwrap().steps()[0].action));
}

#[tokio::test]
async fn a_link_dropped_before_the_test_leaves_the_server_to_undo() {
    let exec = server("");
    let link = Dropping { inner: exec.clone(), dropped: false.into() };
    let roles = vec!["operator".to_string()];
    let trust = Trust { ca_key: CA, recovery_key: CA, account: "deploy", roles: &roles };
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
    let roles = vec!["operator".to_string()];
    let trust = Trust { ca_key: CA, recovery_key: CA, account: "x\"; reboot", roles: &roles };
    assert!(trust_server(exec.as_ref(), &trust, async { Ok(()) }).await.is_err());
    assert!(exec.calls().is_empty());
}
