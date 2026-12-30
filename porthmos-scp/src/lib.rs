mod commands;
mod fs;
mod streams;
mod wire;

use std::{sync::Arc, time::Duration};

use porthmos_protocol::{Connected, ConnectionForm, OptionField, OptionKind, Prompter, Protocol, Target};
use porthmos_ssh::{ConnectOptions, DEFAULT_PORT, SshExec, exec};
use porthmos_vfs::{Environment, ErrorKind, ProtocolError, ShellInvocation, VfsPath, async_trait};

use crate::fs::ScpFs;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Scp {
    connect: ConnectOptions,
    timeout: Duration,
}

impl Default for Scp {
    fn default() -> Self {
        Self { connect: ConnectOptions::default(), timeout: DEFAULT_TIMEOUT }
    }
}

impl Scp {
    pub fn with_connect_options(mut self, options: ConnectOptions) -> Self {
        self.connect = options;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

fn no_shell() -> ProtocolError {
    ProtocolError::new(ErrorKind::SessionStart, "the server does not allow running commands (SCP needs a shell)")
}

#[async_trait]
impl Protocol for Scp {
    fn id(&self) -> &'static str {
        "scp"
    }

    fn display_name(&self) -> &'static str {
        "SCP"
    }

    fn description(&self) -> &'static str {
        "when sftp is disabled"
    }

    fn default_port(&self) -> u16 {
        DEFAULT_PORT
    }

    fn connection_form(&self) -> ConnectionForm {
        let mut form = ConnectionForm::standard(DEFAULT_PORT);
        form.options.push(OptionField {
            key: "identity_file",
            label: "Identity file",
            required: false,
            kind: OptionKind::Text { default: "" },
        });
        form.options.push(OptionField {
            key: "certificate_file",
            label: "Certificate file",
            required: false,
            kind: OptionKind::Text { default: "" },
        });
        form.options.push(porthmos_protocol::ssh::PROXY_JUMP_FIELD);
        form.options.push(porthmos_protocol::ssh::PROXY_FIELD);
        form.options.push(porthmos_protocol::ssh::PROXY_USER_FIELD);
        form.options.push(porthmos_protocol::ssh::PROXY_PASSWORD_FIELD);
        form.options.push(porthmos_protocol::ssh::PROXY_COMMAND_FIELD);
        form
    }

    fn discover(&self, _env: &Environment) -> Result<Vec<Target>, ProtocolError> {
        Ok(Vec::new())
    }

    async fn connect(&self, target: &Target, prompter: &mut dyn Prompter) -> Result<Connected, ProtocolError> {
        let session = porthmos_protocol::ssh::connect(target, prompter, &self.connect).await?;
        let probe = tokio::time::timeout(self.timeout, exec(&session, commands::PROBE))
            .await
            .map_err(|_| no_shell())?
            .map_err(|_| no_shell())?;
        let stdout = String::from_utf8_lossy(&probe.stdout).into_owned();
        let mut lines = stdout.lines();
        if probe.status != Some(0) || lines.next() != Some(commands::PROBE_MARKER) {
            return Err(no_shell());
        }
        let home = lines.next().map(str::trim).filter(|home| home.starts_with('/')).unwrap_or("/");
        let scp = lines.any(|line| line.trim() == "scp");
        let session = Arc::new(session);
        let exec = Arc::new(SshExec::new(session.clone()));
        Ok(Connected { fs: Arc::new(ScpFs::new(session, VfsPath::new(home), scp, self.timeout)), exec: Some(exec) })
    }

    fn shell_command(&self, target: &Target, env: &Environment) -> Option<ShellInvocation> {
        Some(porthmos_protocol::ssh::shell_command(target, env))
    }
}

#[cfg(test)]
mod tests;
