//! Against a throwaway Debian 13 or Ubuntu 26.04 machine with systemd, whose user `porthmos` has passwordless
//! sudo and accepts `$PORTHMOS_CA_VM/key`. It changes the machine's sshd and root's `authorized_keys`.
//!
//! ```sh
//! PORTHMOS_CA_VM=<dir with key> PORTHMOS_CA_VM_PORT=<port> cargo test -p porthmos-feature-ca --test vm -- --ignored
//! ```

use std::{
    path::PathBuf,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use porthmos_exec::{Exec, Privilege};
use porthmos_feature_ca::{
    store::Store,
    trust::{Trust, TrustError, key_line, trust_server},
};
use porthmos_ssh::{Answer, ConnectOptions, Prompter, Question, SshExec, Target, connect, test_certificate_login};
use porthmos_vfs::async_trait;

struct TrustNewHost;

#[async_trait]
impl Prompter for TrustNewHost {
    async fn ask(&mut self, question: Question) -> Option<Answer> {
        matches!(question, Question::TrustHostKey { .. }).then_some(Answer::Confirmed)
    }
}

struct Machine {
    dir: PathBuf,
    port: u16,
}

impl Machine {
    fn target(&self, user: &str, key: PathBuf, certificate: Option<PathBuf>) -> Target {
        let mut options = vec![("identity_file".to_string(), key.display().to_string())];
        options.extend(certificate.map(|path| ("certificate_file".to_string(), path.display().to_string())));
        Target {
            name: "vm".into(),
            host: "127.0.0.1".into(),
            port: self.port,
            username: user.into(),
            password: None,
            options: options.into_iter().collect(),
        }
    }

    fn options(&self) -> ConnectOptions {
        ConnectOptions { known_hosts: Some(self.dir.join("known_hosts")), use_agent: false }
    }

    /// The system `ssh`, with nothing of this computer's own configuration or keys.
    fn ssh(&self, user: &str, key: &std::path::Path, certificate: Option<&std::path::Path>) -> bool {
        let mut ssh = Command::new("ssh");
        ssh.args(["-F", "/dev/null", "-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none"])
            .arg("-o")
            .arg(format!("UserKnownHostsFile={}", self.dir.join("known_hosts").display()))
            .arg("-i")
            .arg(key)
            .args(["-p", &self.port.to_string()]);
        if let Some(certificate) = certificate {
            ssh.arg("-o").arg(format!("CertificateFile={}", certificate.display()));
        }
        ssh.arg(format!("{user}@127.0.0.1")).arg("true").status().unwrap().success()
    }
}

/// A connection that can be cut.
struct Dropping {
    inner: SshExec,
    dropped: AtomicBool,
}

#[async_trait]
impl Exec for Dropping {
    async fn run_with_input(
        &self, command: &porthmos_exec::Command, input: &[u8],
    ) -> Result<porthmos_exec::CommandOutput, porthmos_exec::ExecError> {
        if self.dropped.load(Ordering::SeqCst) {
            return Ok(porthmos_exec::CommandOutput { status: Some(255), stdout: Vec::new(), stderr: Vec::new() });
        }
        self.inner.run_with_input(command, input).await
    }
}

async fn trusted(exec: &dyn Exec) -> bool {
    let command =
        porthmos_exec::Command::shell("/usr/sbin/sshd -T | grep -qx 'trustedusercakeys /etc/ssh/porthmos/ca.pub'")
            .privilege(Privilege::Root);
    exec.run(&command).await.unwrap().status == Some(0)
}

#[tokio::test]
#[ignore = "needs a throwaway virtual machine"]
async fn a_certificate_is_accepted_until_it_expires_and_a_failed_test_changes_nothing() {
    let dir = PathBuf::from(std::env::var("PORTHMOS_CA_VM").unwrap());
    let machine = Machine { port: std::env::var("PORTHMOS_CA_VM_PORT").unwrap().parse().unwrap(), dir: dir.clone() };
    let admin = machine.target("porthmos", dir.join("key"), None);
    let session = connect(&admin, &mut TrustNewHost, &machine.options()).await.unwrap();
    let exec = SshExec::new(Arc::new(session));

    let files = tempfile::tempdir().unwrap();
    let recovery = files.path().join("recovery");
    let keygen = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&recovery).status();
    assert!(keygen.unwrap().success());
    let recovery_line = key_line(&std::fs::read_to_string(recovery.with_extension("pub")).unwrap()).unwrap();
    let authorize = porthmos_exec::Command::shell(format!(
        "install -d -m 700 /root/.ssh && echo '{recovery_line}' > /root/.ssh/authorized_keys && \
         chmod 600 /root/.ssh/authorized_keys"
    ))
    .privilege(Privilege::Root);
    assert_eq!(exec.run(&authorize).await.unwrap().status, Some(0));

    let store = Store::new(&files.path().join("config"), &files.path().join("state"));
    store.create("correct horse battery").unwrap();
    let ca = store.unlock("correct horse battery").unwrap();
    let ca_line = key_line(&ca.public_key().unwrap()).unwrap();
    let roles = vec!["operator".to_string()];
    let trust = Trust { ca_key: &ca_line, recovery_key: &recovery_line, account: "porthmos", roles: &roles };
    let test_login = |certificate: PathBuf| {
        let target = machine.target("porthmos", store.device_key(), Some(certificate));
        let options = machine.options();
        async move { test_certificate_login(&target, &mut TrustNewHost, &options).await.map_err(|error| error.to_string()) }
    };
    let failing = async { Err("test refused".to_string()) };

    // A failed test on a server that never trusted the authority leaves no trace of it.
    store.issue(&ca, &roles, Duration::from_secs(300), &store.test_certificate()).unwrap();
    let outcome = trust_server(&exec, &trust, failing).await;
    assert_eq!(outcome, Err(TrustError::Undone("test refused".into())));
    assert!(!trusted(&exec).await);

    let outcome = trust_server(&exec, &trust, test_login(store.test_certificate())).await;
    assert_eq!(outcome, Ok(()));
    assert!(trusted(&exec).await);

    // A failed test of a change keeps the trust, with the roles from before.
    let other = vec!["other".to_string()];
    let change = Trust { roles: &other, ..trust };
    let outcome = trust_server(&exec, &change, async { Err("test refused".to_string()) }).await;
    assert!(matches!(outcome, Err(TrustError::Undone(_))), "{outcome:?}");
    assert!(trusted(&exec).await);

    // A link lost before the test: nothing more reaches the server, which undoes the change by itself.
    let lost = connect(&admin, &mut TrustNewHost, &machine.options()).await.unwrap();
    let lost = Dropping { inner: SshExec::new(Arc::new(lost)), dropped: AtomicBool::new(false) };
    let change = Trust { roles: &other, ..trust };
    let outcome = trust_server(&lost, &change, async {
        lost.dropped.store(true, Ordering::SeqCst);
        Err("connection lost".to_string())
    })
    .await;
    assert!(matches!(outcome, Err(TrustError::NotUndone(_))), "{outcome:?}");
    assert_eq!(trust_server(&exec, &trust, async { Ok(()) }).await, Err(TrustError::Pending));
    // What the timer does after five minutes, without the wait.
    let fire = porthmos_exec::Command::shell(
        "systemctl is-active -q porthmos-ssh-ca-undo.timer && systemctl start porthmos-ssh-ca-undo.service && \
         sleep 20 && grep -qx porthmos-role:operator /etc/ssh/porthmos/principals/porthmos && \
         [ ! -e /etc/porthmos/ssh-ca.undo ] && systemctl stop porthmos-ssh-ca-undo.timer",
    )
    .privilege(Privilege::Root);
    assert_eq!(exec.run(&fire).await.unwrap().status, Some(0));
    assert!(trusted(&exec).await);

    store.issue(&ca, &roles, Duration::from_secs(20), &store.certificate()).unwrap();
    assert!(machine.ssh("porthmos", &store.device_key(), Some(&store.certificate())));
    let target = machine.target("porthmos", store.device_key(), Some(store.certificate()));
    connect(&target, &mut TrustNewHost, &machine.options()).await.unwrap();

    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(!machine.ssh("porthmos", &store.device_key(), Some(&store.certificate())), "expired");
    let refused = connect(&target, &mut TrustNewHost, &machine.options()).await;
    assert!(refused.err().unwrap().to_string().contains("expired"));
    assert!(machine.ssh("root", &recovery, None), "the recovery key still works");
}
