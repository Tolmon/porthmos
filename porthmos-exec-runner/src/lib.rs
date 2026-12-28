use std::sync::Arc;

use anyhow::anyhow;
use porthmos_exec::{Command, Exec, ExecError};
use porthmos_vfs::{CommandOutput, CommandRunner, CommandStream, ErrorKind, ProtocolError, StreamEnd, async_trait};
use tokio::{io::AsyncWrite, sync::oneshot};

pub struct ExecRunner {
    exec: Arc<dyn Exec>,
}

impl ExecRunner {
    pub fn new(exec: Arc<dyn Exec>) -> Self {
        Self { exec }
    }
}

fn protocol_error(error: ExecError) -> ProtocolError {
    let (kind, text) = match &*error.code {
        "exec.not_run" => (ErrorKind::Other, "the server did not run the command".to_string()),
        "exec.output_too_large" => (ErrorKind::Other, "the command printed too much output".to_string()),
        "exec.ssh_channel_failed" | "exec.io_failed" => {
            (ErrorKind::Other, error.cause.clone().unwrap_or_else(|| error.to_string()))
        }
        "exec.stream_unsupported" => (ErrorKind::Unsupported, "this connection can't follow a command".to_string()),
        "exec.sink_unsupported" => (ErrorKind::Unsupported, "this connection can't send data to a command".to_string()),
        "exec.root_unsupported" => (ErrorKind::Unsupported, error.to_string()),
        _ => (ErrorKind::Other, error.to_string()),
    };
    ProtocolError::new(kind, anyhow!(text))
}

#[async_trait]
impl CommandRunner for ExecRunner {
    async fn run_with_input(&self, command: &str, input: &[u8]) -> Result<CommandOutput, ProtocolError> {
        let output = self.exec.run_with_input(&Command::shell(command), input).await.map_err(protocol_error)?;
        Ok(CommandOutput { stdout: output.stdout, stderr: output.stderr, status: output.status })
    }

    async fn open_stream(&self, command: &str, input: &[u8]) -> Result<CommandStream, ProtocolError> {
        let stream = self.exec.open_stream(&Command::shell(command), input).await.map_err(protocol_error)?;
        let (mut ended_tx, ended) = oneshot::channel();
        tokio::spawn(async move {
            tokio::select! {
                () = ended_tx.closed() => {}
                end = stream.ended => {
                    if let Ok(end) = end {
                        let _ = ended_tx.send(StreamEnd { status: end.status, stderr: end.stderr });
                    }
                }
            }
        });
        Ok(CommandStream { output: stream.output, ended })
    }

    async fn open_sink(&self, command: &str) -> Result<Box<dyn AsyncWrite + Send + Unpin>, ProtocolError> {
        self.exec.open_sink(&Command::shell(command)).await.map_err(protocol_error)
    }
}

#[cfg(test)]
mod tests;
