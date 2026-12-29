//! The throwaway machine: a container that is removed when this is dropped.

use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use porthmos_ssh::{Answer, ConnectOptions, Prompter, Question, SshExec, Target, connect};
use tempfile::TempDir;

use crate::remote::Remote;

const IMAGE: &str = "porthmos-harness:debian13";
const USER: &str = "porthmos";

pub struct Machine {
    container: String,
    /// Holds the key pair and known_hosts of this run.
    files: TempDir,
}

impl Machine {
    pub fn start() -> Result<Machine, String> {
        let files = TempDir::new().map_err(|error| error.to_string())?;
        let key = files.path().join("key");
        let mut keygen = Command::new("ssh-keygen");
        output(keygen.args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&key), b"")?;
        let public = std::fs::read(key.with_extension("pub")).map_err(|error| error.to_string())?;

        docker(&["build", "-q", "-t", IMAGE, "-"], include_bytes!("../Dockerfile"))?;
        let container = docker(&["run", "-d", "--rm", "-p", "127.0.0.1::22", IMAGE], b"")?;
        let machine = Machine { container, files };
        let authorize = "install -d -o porthmos -g porthmos -m 700 ~porthmos/.ssh && cat > ~porthmos/.ssh/authorized_keys \
                         && chown porthmos: ~porthmos/.ssh/authorized_keys";
        docker(&["exec", "-i", &machine.container, "sh", "-c", authorize], &public)?;
        Ok(machine)
    }

    pub async fn connect(&self) -> Result<Remote, String> {
        let published = docker(&["port", &self.container, "22/tcp"], b"")?;
        let port = published.rsplit(':').next().and_then(|port| port.parse().ok());
        let key: PathBuf = self.files.path().join("key");
        let target = Target {
            name: "harness".into(),
            host: "127.0.0.1".into(),
            port: port.ok_or_else(|| format!("no published port in {published:?}"))?,
            username: USER.into(),
            password: None,
            options: [("identity_file".into(), key.to_string_lossy().into_owned())].into(),
        };
        let options = ConnectOptions { known_hosts: Some(self.files.path().join("known_hosts")), use_agent: false };
        let mut last = String::new();
        // sshd needs a moment.
        for _ in 0..40 {
            match connect(&target, &mut TrustNewHost, &options).await {
                Ok(session) => return Ok(Remote(SshExec::new(Arc::new(session)))),
                Err(error) => last = error.to_string(),
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(format!("cannot connect to the container: {last}"))
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        if let Err(error) = docker(&["rm", "-f", &self.container], b"") {
            eprintln!("could not remove container {}: {error}", self.container);
        }
    }
}

/// The host key of a container made a moment ago, reached over loopback.
struct TrustNewHost;

#[async_trait]
impl Prompter for TrustNewHost {
    async fn ask(&mut self, question: Question) -> Option<Answer> {
        matches!(question, Question::TrustHostKey { .. }).then_some(Answer::Confirmed)
    }
}

fn docker(args: &[&str], input: &[u8]) -> Result<String, String> {
    output(Command::new("docker").args(args), input)
}

/// Runs a local program and returns its trimmed stdout.
fn output(command: &mut Command, input: &[u8]) -> Result<String, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let failed = |error: std::io::Error| format!("{program}: {error}");
    let mut child =
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(failed)?;
    child.stdin.take().expect("stdin is piped").write_all(input).map_err(failed)?;
    let done = child.wait_with_output().map_err(failed)?;
    if !done.status.success() {
        return Err(format!("{program} failed: {}", String::from_utf8_lossy(&done.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
}
