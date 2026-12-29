//! [`SshExec`] as the `Exec` that `porthmos-blueprint` was built against.

use async_trait::async_trait;
use blueprint_error::Error;
use blueprint_exec::{Command, CommandOutput, Exec, ExecError, Invocation, Privilege};
use porthmos_exec::{Command as SshCommand, Exec as _, Privilege as SshPrivilege};
use porthmos_ssh::SshExec;

pub struct Remote(pub SshExec);

#[async_trait]
impl Exec for Remote {
    async fn run_with_input(&self, command: &Command, input: &[u8]) -> Result<CommandOutput, ExecError> {
        let converted = match &command.invocation {
            Invocation::Program { program, args } => {
                args.iter().fold(SshCommand::new(program), |command, arg| command.arg(arg))
            }
            Invocation::Shell(line) => SshCommand::shell(line),
        };
        let privilege = match command.privilege {
            Privilege::Normal => SshPrivilege::Normal,
            Privilege::Root => SshPrivilege::Root,
        };
        let output = self
            .0
            .run_with_input(&converted.privilege(privilege), input)
            .await
            .map_err(|error| Error::new("harness.ssh_failed").cause(error.to_string()).affects("container"))?;
        Ok(CommandOutput { stdout: output.stdout, stderr: output.stderr, status: output.status })
    }
}
