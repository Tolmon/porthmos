mod fs;
mod identities;
mod search;
mod subsystem;

use std::sync::Arc;

use porthmos_protocol::{Connected, ConnectionForm, OptionField, OptionKind, Prompter, Protocol, Target};
use porthmos_ssh::{ConnectOptions, DEFAULT_PORT, Session, SshExec};
use porthmos_vfs::{Environment, ErrorKind, ProtocolError, ShellInvocation, async_trait};

use crate::fs::SftpFs;

pub struct Sftp;

async fn start_sftp(session: Session) -> Result<Connected, ProtocolError> {
    let sftp = subsystem::open_sftp(&session).await.map_err(|err| {
        // A plain `.into()` hides the root error from `downcast_ref` on the `source()` chain.
        ProtocolError::new(ErrorKind::SessionStart, err.reallocate_into_boxed_dyn_error_without_backtrace())
    })?;
    let session = Arc::new(session);
    let exec = Arc::new(SshExec::new(session.clone()));
    Ok(Connected { fs: Arc::new(SftpFs::new(session, Arc::new(sftp))), exec: Some(exec) })
}

#[async_trait]
impl Protocol for Sftp {
    fn id(&self) -> &'static str {
        "sftp"
    }

    fn display_name(&self) -> &'static str {
        "SFTP"
    }

    fn description(&self) -> &'static str {
        "ssh file transfer"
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
        form.options.push(porthmos_ssh::protocol::PROXY_JUMP_FIELD);
        form.options.push(porthmos_ssh::protocol::PROXY_FIELD);
        form.options.push(porthmos_ssh::protocol::PROXY_USER_FIELD);
        form.options.push(porthmos_ssh::protocol::PROXY_PASSWORD_FIELD);
        form.options.push(porthmos_ssh::protocol::PROXY_COMMAND_FIELD);
        form
    }

    fn discover(&self, env: &Environment) -> Result<Vec<Target>, ProtocolError> {
        porthmos_ssh::protocol::discover(env)
    }

    async fn connect(&self, target: &Target, prompter: &mut dyn Prompter) -> Result<Connected, ProtocolError> {
        let session = porthmos_ssh::protocol::connect(target, prompter, &ConnectOptions::default()).await?;
        start_sftp(session).await
    }

    fn shell_command(&self, target: &Target, env: &Environment) -> Option<ShellInvocation> {
        Some(porthmos_ssh::protocol::shell_command(target, env))
    }
}

#[cfg(test)]
mod tests;
