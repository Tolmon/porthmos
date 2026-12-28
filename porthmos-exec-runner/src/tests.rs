use porthmos_error::Error;
use porthmos_exec::{Command, CommandOutput, FakeExec, StreamEnd};
use porthmos_vfs::{CommandRunner, ErrorKind};
use tokio::io::AsyncReadExt;

use crate::ExecRunner;

#[tokio::test]
async fn a_line_runs_as_an_unprivileged_shell_command_with_its_input() {
    let fake = FakeExec::new();
    fake.push(Ok(CommandOutput { stdout: b"out".to_vec(), stderr: b"err".to_vec(), status: Some(3) }));
    let output = ExecRunner::new(fake.clone()).run_with_input("sudo -n ls | wc", b"in").await.unwrap();
    assert_eq!((output.stdout, output.stderr, output.status), (b"out".to_vec(), b"err".to_vec(), Some(3)));
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].command, Command::shell("sudo -n ls | wc"));
    assert_eq!(calls[0].input, b"in");
}

#[tokio::test]
async fn a_followed_command_yields_its_output_and_end() {
    let fake = FakeExec::new();
    fake.push_stream(b"abc".to_vec(), StreamEnd { status: Some(1), stderr: b"e".to_vec() });
    let mut stream = ExecRunner::new(fake).open_stream("tail -f log", &[]).await.unwrap();
    let mut bytes = Vec::new();
    stream.output.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"abc");
    let end = stream.ended.await.unwrap();
    assert_eq!((end.status, end.stderr), (Some(1), b"e".to_vec()));
}

#[tokio::test]
async fn a_sink_is_opened_for_the_line() {
    let fake = FakeExec::new();
    ExecRunner::new(fake.clone()).open_sink("cat > file").await.unwrap();
    assert_eq!(fake.calls()[0].command, Command::shell("cat > file"));
}

#[tokio::test]
async fn errors_keep_the_text_and_kind_the_ssh_runner_gave() {
    let cases = [
        (Error::new("exec.not_run"), ErrorKind::Other, "the server did not run the command"),
        (Error::new("exec.output_too_large"), ErrorKind::Other, "the command printed too much output"),
        (Error::new("exec.ssh_channel_failed").cause("channel refused"), ErrorKind::Other, "channel refused"),
        (Error::new("exec.io_failed").cause("broken pipe"), ErrorKind::Other, "broken pipe"),
        (Error::new("exec.stream_unsupported"), ErrorKind::Unsupported, "this connection can't follow a command"),
        (Error::new("exec.sink_unsupported"), ErrorKind::Unsupported, "this connection can't send data to a command"),
        (Error::new("exec.root_unsupported"), ErrorKind::Unsupported, "exec.root_unsupported"),
        (Error::new("exec.new_code").affects("ls"), ErrorKind::Other, "exec.new_code (ls)"),
    ];
    for (error, kind, text) in cases {
        let fake = FakeExec::new();
        fake.push(Err(error));
        let failed = ExecRunner::new(fake).run("ls").await.unwrap_err();
        assert_eq!(failed.kind(), kind, "{text}");
        assert!(failed.to_string().contains(text), "{failed} should contain {text}");
    }
}
