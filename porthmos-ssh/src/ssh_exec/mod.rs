use std::sync::Arc;

use porthmos_error::Error;
use porthmos_exec::{
    Command, CommandOutput, CommandStream, Exec, ExecError, ExecErrorCode, Invocation, Privilege, StreamEnd,
};
use porthmos_vfs::{async_trait, shell_quote};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

use crate::{
    ExecChannel, Session,
    channel_io::{start_sink, start_stream},
    open_exec,
};

const MAX_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;

/// Runs commands on the other end of an SSH connection, one exec channel per command.
/// [`Privilege::Root`] runs through `sudo -n` unless the login is root already; sudo never asks for a password.
pub struct SshExec {
    session: Arc<Session>,
}

impl SshExec {
    pub fn new(session: Arc<Session>) -> Self {
        Self { session }
    }

    async fn open(&self, command: &Command) -> Result<ExecChannel, ExecError> {
        open_exec(&self.session, &command_line(command)).await.map_err(|error| {
            Error::new(ExecErrorCode::SshChannelFailed.as_str())
                .cause(error)
                .affects(describe(command))
                .fix("exec.check_connection")
        })
    }

    /// Sends `input` and closes the command's stdin.
    async fn feed(channel: &ExecChannel, command: &Command, input: &[u8]) -> Result<(), ExecError> {
        if !input.is_empty() {
            channel.input.send(input).await.map_err(|error| io_error(command, error))?;
        }
        channel.input.close().await.map_err(|error| io_error(command, error))
    }
}

/// Runs `$1` as root. A script of its own, because the server's login shell may not be `sh`.
const AS_ROOT: &str = r#"if [ "$(id -u)" -eq 0 ]; then exec sh -c "$1"; else exec sudo -n -- sh -c "$1"; fi"#;

/// The single line the server's shell runs: a program and its arguments are quoted one by one.
fn command_line(command: &Command) -> String {
    let line = match &command.invocation {
        Invocation::Program { program, args } => {
            std::iter::once(program).chain(args).map(|word| shell_quote(word)).collect::<Vec<_>>().join(" ")
        }
        Invocation::Shell(line) => line.clone(),
    };
    match command.privilege {
        Privilege::Normal => line,
        Privilege::Root => format!("sh -c {} sh {}", shell_quote(AS_ROOT), shell_quote(&line)),
    }
}

/// Names the command in `affects`: the program, never its arguments (they may hold secrets).
fn describe(command: &Command) -> String {
    match &command.invocation {
        Invocation::Program { program, .. } => program.clone(),
        Invocation::Shell(_) => "shell line".to_string(),
    }
}

fn io_error(command: &Command, error: std::io::Error) -> ExecError {
    Error::new(ExecErrorCode::IoFailed.as_str()).cause(error).affects(describe(command))
}

fn not_run(command: &Command) -> ExecError {
    Error::new(ExecErrorCode::NotRun.as_str()).affects(describe(command)).fix("exec.check_connection")
}

#[async_trait]
impl Exec for SshExec {
    async fn run_with_input(&self, command: &Command, input: &[u8]) -> Result<CommandOutput, ExecError> {
        let mut channel = self.open(command).await?;
        Self::feed(&channel, command, input).await?;
        let mut stdout = Vec::new();
        (&mut channel.output)
            .take(MAX_OUTPUT_BYTES + 1)
            .read_to_end(&mut stdout)
            .await
            .map_err(|error| io_error(command, error))?;
        if stdout.len() as u64 > MAX_OUTPUT_BYTES {
            return Err(Error::new(ExecErrorCode::OutputTooLarge.as_str())
                .affects(describe(command))
                .fix("exec.print_less"));
        }
        let finished = channel.finish().await;
        let Some(status) = finished.status else { return Err(not_run(command)) };
        Ok(CommandOutput { stdout, stderr: finished.stderr, status: Some(status) })
    }

    async fn open_stream(&self, command: &Command, input: &[u8]) -> Result<CommandStream, ExecError> {
        let channel = self.open(command).await?;
        Self::feed(&channel, command, input).await?;
        let (output, ended) = start_stream(channel, |status, stderr| StreamEnd { status, stderr });
        Ok(CommandStream { output: Box::new(output) as Box<dyn AsyncRead + Send + Unpin>, ended })
    }

    async fn open_sink(&self, command: &Command) -> Result<Box<dyn AsyncWrite + Send + Unpin>, ExecError> {
        Ok(Box::new(start_sink(self.open(command).await?)))
    }
}

#[cfg(test)]
mod tests;
