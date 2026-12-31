use std::sync::{Arc, Mutex};

use porthmos_exec::{CommandOutput, Exec};
use porthmos_vfs::async_trait;

use super::{Approved, Password, SudoRunner, with_password};
use crate::Passphrase;

#[derive(Default)]
struct Recorder {
    seen: Mutex<Vec<String>>,
    reply: &'static str,
}

#[async_trait]
impl Exec for Recorder {
    async fn run_with_input(
        &self, _command: &porthmos_exec::Command, input: &[u8],
    ) -> Result<CommandOutput, porthmos_exec::ExecError> {
        self.seen.lock().unwrap().push(String::from_utf8_lossy(input).into_owned());
        Ok(CommandOutput { stdout: self.reply.as_bytes().to_vec(), stderr: Vec::new(), status: Some(0) })
    }
}

fn password(command: &str, text: &str) -> Password {
    let approved = Approved { command: command.to_string(), password: Passphrase::new(text.to_string()) };
    Arc::new(Mutex::new(Some(approved)))
}

#[tokio::test]
async fn the_password_is_used_once_for_the_approved_command_and_is_taken_out_of_the_output() {
    let inner = Arc::new(Recorder { reply: "ok hunter2 ok", ..Recorder::default() });
    let runner = SudoRunner::new(inner.clone(), password("sudo id", "hunter2"));
    let line = porthmos_exec::Command::shell("sudo id");

    let first = runner.run_with_input(&line, b"").await.unwrap();
    runner.run_with_input(&line, b"").await.unwrap();

    assert_eq!(String::from_utf8(first.stdout).unwrap(), "ok [REDACTED] ok");
    let seen = inner.seen.lock().unwrap();
    assert!(seen[0].contains("hunter2") && !seen[1].contains("hunter2"), "{seen:?}");
}

#[tokio::test]
async fn another_script_that_mentions_sudo_never_gets_the_password() {
    let inner = Arc::new(Recorder::default());
    let held = password("sudo id", "hunter2");
    let runner = SudoRunner::new(inner.clone(), held.clone());

    let shell = porthmos_exec::Command::shell("sh -s");
    runner.run_with_input(&shell, b"cat /etc/sudoers").await.unwrap();

    assert!(held.lock().unwrap().is_some());
    assert_eq!(inner.seen.lock().unwrap()[0], "cat /etc/sudoers");
}

#[test]
fn the_password_is_quoted_and_reaches_only_the_validating_sudo() {
    let script = String::from_utf8(with_password("sudo -n id", "it's a pw")).unwrap();

    assert_eq!(script, "printf '%s\\n' 'it'\\''s a pw' | sudo -S -p '' -v || exit 1\nsudo -n id\n");
}

/// Runs scripts in a real shell where `sudo` is a stand-in that reads its password as sudo does.
#[cfg(unix)]
struct FakeSudoShell {
    folder: std::path::PathBuf,
}

#[cfg(unix)]
const FAKE_SUDO: &str = r#"#!/bin/sh
here=$(dirname "$0")
while :; do
  case "$1" in -S) asks=1 ;; -n) ;; -v) validate=1 ;; -p) shift ;; *) break ;; esac
  shift
done
if [ ! -e "$here/nopasswd" ] && [ -n "$asks" ]; then
  read -r given
  [ "$given" = hunter2 ] || exit 1
  : > "$here/stamp"
fi
[ -n "$validate" ] && exit 0
[ -e "$here/nopasswd" ] || [ -e "$here/stamp" ] || exit 1
exec "$@"
"#;

#[cfg(unix)]
#[async_trait]
impl Exec for FakeSudoShell {
    async fn run_with_input(
        &self, _command: &porthmos_exec::Command, input: &[u8],
    ) -> Result<CommandOutput, porthmos_exec::ExecError> {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let path = format!("{}:{}", self.folder.display(), std::env::var("PATH").unwrap());
        let mut child = Command::new("sh")
            .arg("-s")
            .env("PATH", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        Ok(CommandOutput {
            stdout: output.stdout,
            stderr: output.stderr,
            status: output.status.code().map(|code| code as u32),
        })
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_written_with_sudo_holds_its_content_and_never_the_password() {
    use std::os::unix::fs::PermissionsExt;

    for nopasswd in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let sudo = folder.path().join("sudo");
        std::fs::write(&sudo, FAKE_SUDO).unwrap();
        std::fs::set_permissions(&sudo, std::fs::Permissions::from_mode(0o700)).unwrap();
        if nopasswd {
            std::fs::write(folder.path().join("nopasswd"), "").unwrap();
        }
        let file = folder.path().join("conf");
        let write = format!("sudo -n tee -- '{}' >/dev/null <<'END'\nnew content\nEND", file.display());
        let shell = Arc::new(FakeSudoShell { folder: folder.path().to_path_buf() });
        let runner = SudoRunner::new(shell, password(&write, "hunter2"));

        let output = runner.run_with_input(&porthmos_exec::Command::shell("sh -s"), write.as_bytes()).await.unwrap();

        assert_eq!(output.status, Some(0), "nopasswd: {nopasswd}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new content\n", "nopasswd: {nopasswd}");
    }
}
