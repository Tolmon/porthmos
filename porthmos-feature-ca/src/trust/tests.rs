use porthmos_exec::{CommandOutput, FakeExec};

use super::*;

const CA: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB9dG4kjRhQTtWTVzd2t27+t0DEHBPW7iOD23TUiYLio";

fn exit(status: u32, stdout: &str) -> CommandOutput {
    CommandOutput { status: Some(status), stdout: stdout.into(), stderr: Vec::new() }
}

/// A server whose preflight answers `seen`, and whose blueprint check fails until the action has run.
fn server(seen: &'static str) -> std::sync::Arc<FakeExec> {
    let exec = FakeExec::new();
    let applied = std::sync::atomic::AtomicBool::new(false);
    let blueprint = Blueprint::parse(BLUEPRINT).unwrap();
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

fn reversed(line: &str) -> bool {
    line.contains("rm -f \"$f\"")
}

#[tokio::test]
async fn a_tested_login_keeps_the_change_and_drops_the_backup() {
    let exec = server("");
    assert_eq!(run(&exec, Ok(())).await, Ok(()));
    let lines = lines(&exec);
    assert!(lines.iter().any(|line| line.contains("'porthmos-role:operator' > \"$i/principals/deploy\"")));
    assert_eq!(lines.last().unwrap(), &format!("rm -rf {BEFORE}"));
    assert!(!lines.iter().any(|line| reversed(line)));
}

#[tokio::test]
async fn a_failed_login_on_a_new_server_removes_the_trust() {
    let exec = server("");
    assert_eq!(run(&exec, Err("refused".into())).await, Err(TrustError::Undone("refused".into())));
    let lines = lines(&exec);
    assert!(lines.iter().any(|line| line.contains(&format!("mv {BEFORE} {INPUTS}"))));
    assert!(reversed(lines.last().unwrap()));
}

#[tokio::test]
async fn a_failed_login_on_a_trusted_server_applies_the_old_inputs_again() {
    let exec = server("trusted\n");
    assert!(matches!(run(&exec, Err("refused".into())).await, Err(TrustError::Undone(_))));
    let lines = lines(&exec);
    assert!(!lines.iter().any(|line| reversed(line)));
    assert!(lines.iter().any(|line| line.contains(&format!("mv {BEFORE} {INPUTS}"))));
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
