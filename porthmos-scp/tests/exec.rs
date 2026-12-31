#![cfg(unix)]

use porthmos_exec::Command;
use porthmos_protocol::testing::answers;
use porthmos_protocol::{Answer, Protocol};
use porthmos_scp::Scp;
use porthmos_ssh::protocol::from_ssh;
use porthmos_ssh::testing::SshServer;

#[tokio::test]
async fn an_scp_connection_offers_an_exec_that_runs_commands() {
    let server = SshServer::start(Default::default()).await;
    let connected = Scp::default()
        .with_connect_options(server.connect_options())
        .connect(&from_ssh(server.target()), &mut answers(vec![Some(Answer::Confirmed)]))
        .await
        .unwrap();

    let exec = connected.exec.expect("scp runs commands");
    let output = exec.run(&Command::shell("echo hi")).await.unwrap();

    assert_eq!(output.stdout, b"hi\n");
}
