use std::{path::Path, process::Command};

use porthmos_vfs::ErrorKind;
use tokio::net::TcpListener;

use crate::{
    Answer, Target, connect,
    testing::{Options, SshServer, answers},
};

fn keygen(args: &[&str], dir: &Path) {
    assert!(Command::new("ssh-keygen").arg("-q").args(args).current_dir(dir).status().unwrap().success());
}

/// `target` with a new key and a certificate for it, valid over `validity` (`ssh-keygen -V`).
fn certified(mut target: Target, dir: &Path, validity: &str) -> Target {
    keygen(&["-t", "ed25519", "-N", "", "-f", "ca"], dir);
    keygen(&["-t", "ed25519", "-N", "", "-f", "id"], dir);
    keygen(&["-s", "ca", "-I", "test", "-n", "role", "-V", validity, "id.pub"], dir);
    target.options.insert("identity_file".to_string(), dir.join("id").display().to_string());
    target.options.insert("certificate_file".to_string(), dir.join("id-cert.pub").display().to_string());
    target
}

#[tokio::test]
async fn an_unusable_certificate_fails_before_anything_is_contacted() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let target = Target {
        name: "web".to_string(),
        host: "127.0.0.1".to_string(),
        port,
        username: "u".to_string(),
        password: None,
        options: Default::default(),
    };

    for (validity, reason) in [("-2h:-1h", "expired"), ("+1h:+2h", "not valid yet")] {
        let dir = tempfile::tempdir().unwrap();
        let target = certified(target.clone(), dir.path(), validity);

        let error = connect(&target, &mut answers(Vec::new()), &Default::default()).await.err().unwrap();

        assert_eq!(error.kind(), ErrorKind::Auth);
        assert!(error.to_string().contains(reason), "{error}");
    }

    // The same through a jump host: the jump host is not contacted either.
    let dir = tempfile::tempdir().unwrap();
    let mut jumped = certified(target, dir.path(), "-2h:-1h");
    jumped.options.insert("proxy_jump".to_string(), format!("u@127.0.0.1:{port}"));
    assert!(connect(&jumped, &mut answers(Vec::new()), &Default::default()).await.is_err());

    let accepted = tokio::time::timeout(std::time::Duration::from_millis(100), listener.accept()).await;
    assert!(accepted.is_err(), "a connection was made");
}

#[tokio::test]
async fn a_refused_certificate_is_not_offered_again_and_no_password_is_asked() {
    // The test server takes passwords and no certificates.
    let server = SshServer::start(Options::default()).await;
    let dir = tempfile::tempdir().unwrap();
    let target = certified(server.target(), dir.path(), "-5m:+1h");
    let mut prompter = answers(vec![Some(Answer::Confirmed)]);

    let first = connect(&target, &mut prompter, &server.connect_options()).await.err().unwrap();
    let second = connect(&target, &mut answers(Vec::new()), &server.connect_options()).await.err().unwrap();

    assert!(first.to_string().contains("refused the certificate"), "{first}");
    assert!(second.to_string().contains("already refused"), "{second}");
    assert_eq!(prompter.asked.len(), 1, "only the host key");
}
