//! The throwaway machine: a container, or a virtual machine booted from a cloud image; removed on drop.

use std::{
    io::Write,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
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
    host: Host,
    /// Holds the key pair and known_hosts of this run, and the disks of a virtual machine.
    files: TempDir,
}

enum Host {
    Container(String),
    Vm { qemu: Child, port: u16 },
}

impl Machine {
    pub fn container() -> Result<Machine, String> {
        let (files, public) = key_pair()?;
        docker(&["build", "-q", "-t", IMAGE, "-"], include_bytes!("../Dockerfile"))?;
        let container = docker(&["run", "-d", "--rm", "-p", "127.0.0.1::22", IMAGE], b"")?;
        let machine = Machine { host: Host::Container(container.clone()), files };
        let authorize = "install -d -o porthmos -g porthmos -m 700 ~porthmos/.ssh && cat > ~porthmos/.ssh/authorized_keys \
                         && chown porthmos: ~porthmos/.ssh/authorized_keys";
        docker(&["exec", "-i", &container, "sh", "-c", authorize], public.as_bytes())?;
        Ok(machine)
    }

    /// Boots a copy of a cloud image with KVM. The image itself is not written to.
    pub fn vm(image: &Path) -> Result<Machine, String> {
        let (files, public) = key_pair()?;
        let path = |name: &str| files.path().join(name);
        let image = image.canonicalize().map_err(|error| format!("{image:?}: {error}"))?;
        let disk = path("disk.qcow2");
        let mut create = Command::new("qemu-img");
        create.args(["create", "-q", "-f", "qcow2", "-F", "qcow2", "-b"]).arg(image).arg(&disk).arg("12G");
        output(&mut create, b"")?;
        // Password login is on, as on many new servers, so that hardening has something to turn off.
        let user_data = format!(
            "#cloud-config\nssh_pwauth: true\nusers:\n  - name: {USER}\n    shell: /bin/sh\n    \
             sudo: 'ALL=(ALL) NOPASSWD: ALL'\n    ssh_authorized_keys:\n      - {}\n",
            public.trim()
        );
        std::fs::write(path("user-data"), user_data).map_err(|error| error.to_string())?;
        std::fs::write(path("meta-data"), "instance-id: porthmos-harness\n").map_err(|error| error.to_string())?;
        let mut iso = Command::new("genisoimage");
        iso.args(["-quiet", "-volid", "cidata", "-joliet", "-rock", "-output"]).arg(path("seed.iso"));
        output(iso.arg(path("user-data")).arg(path("meta-data")), b"")?;

        // Free when asked; qemu fails to start if something takes it in between.
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map_err(|error| error.to_string())?
            .port();
        let drive = |file: PathBuf, format: &str| format!("file={},if=virtio,format={format}", file.display());
        // `timeout` so that an interrupted run leaves nothing behind for long.
        let qemu = Command::new("timeout")
            .args(["1800", "qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-m", "2048", "-smp", "2"])
            .args(["-display", "none", "-drive", &drive(disk, "qcow2")])
            .args(["-drive", &drive(path("seed.iso"), "raw")])
            .args(["-nic", &format!("user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:{port}-:22")])
            .stdin(Stdio::null())
            .spawn()
            .map_err(|error| format!("qemu: {error}"))?;
        Ok(Machine { host: Host::Vm { qemu, port }, files })
    }

    pub async fn connect(&self) -> Result<Remote, String> {
        let (port, attempts) = match &self.host {
            Host::Container(container) => {
                let published = docker(&["port", container, "22/tcp"], b"")?;
                let port = published.rsplit(':').next().and_then(|port| port.parse().ok());
                (port.ok_or_else(|| format!("no published port in {published:?}"))?, 40)
            }
            // A first boot takes a while.
            Host::Vm { port, .. } => (*port, 1200),
        };
        let key: PathBuf = self.files.path().join("key");
        let target = Target {
            name: "harness".into(),
            host: "127.0.0.1".into(),
            port,
            username: USER.into(),
            password: None,
            options: [("identity_file".into(), key.to_string_lossy().into_owned())].into(),
        };
        let options = ConnectOptions { known_hosts: Some(self.files.path().join("known_hosts")), use_agent: false };
        let mut last = String::new();
        // sshd needs a moment.
        for _ in 0..attempts {
            match connect(&target, &mut TrustNewHost, &options).await {
                Ok(session) => return Ok(Remote(SshExec::new(Arc::new(session)))),
                Err(error) => last = error.to_string(),
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(format!("cannot connect to the machine: {last}"))
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        match &mut self.host {
            Host::Container(container) => {
                if let Err(error) = docker(&["rm", "-f", container], b"") {
                    eprintln!("could not remove container {container}: {error}");
                }
            }
            // SIGTERM, which `timeout` passes on to qemu; SIGKILL would leave qemu running.
            Host::Vm { qemu, .. } => {
                let stopped = output(Command::new("kill").arg(qemu.id().to_string()), b"");
                if let Err(error) = stopped.and_then(|_| qemu.wait().map_err(|error| error.to_string())) {
                    eprintln!("could not stop qemu (process {}): {error}", qemu.id());
                }
            }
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

/// A temporary directory with a new key pair, and the public key.
fn key_pair() -> Result<(TempDir, String), String> {
    let files = TempDir::new().map_err(|error| error.to_string())?;
    let key = files.path().join("key");
    output(Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&key), b"")?;
    let public = std::fs::read_to_string(key.with_extension("pub")).map_err(|error| error.to_string())?;
    Ok((files, public))
}
