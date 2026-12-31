//! Lets the owner give a sudo password for one approved command, without the agent ever seeing it.
//!
//! The password stays in this process and in the script sent to the server's shell. The script's first line hands
//! it to `sudo -v` and to nothing else, so the approved command's own input is left alone and the password is in no
//! argument list. It is used once, for that command only, and is taken out of anything the command prints.

use porthmos_exec::{Command, ExecError};
use std::sync::{Arc, Mutex, PoisonError};

use porthmos_exec::{CommandOutput, Exec};
use porthmos_vfs::async_trait;

use crate::Passphrase;

const SHELL: &str = "sh -s";
const HIDDEN: &str = "[REDACTED]";

/// A password and the command text the owner approved when giving it.
pub(crate) struct Approved {
    pub(crate) command: String,
    pub(crate) password: Passphrase,
}

pub(crate) type Password = Arc<Mutex<Option<Approved>>>;

pub(crate) struct SudoRunner {
    inner: Arc<dyn Exec>,
    password: Password,
}

impl SudoRunner {
    pub(crate) fn new(inner: Arc<dyn Exec>, password: Password) -> Self {
        Self { inner, password }
    }

    /// The password, if this run is the approved command, given as a command line or as a script for the shell.
    fn take_for(&self, command: &Command, input: &[u8]) -> Option<Approved> {
        let mut held = self.password.lock().unwrap_or_else(PoisonError::into_inner);
        let approved = held.as_ref()?;
        let line = input.is_empty() && *command == Command::shell(approved.command.as_str());
        let script = *command == Command::shell(SHELL) && input == approved.command.as_bytes();
        if line || script { held.take() } else { None }
    }
}

/// The script, after sudo has been told the password; `sudo -n` in it then needs none.
fn with_password(script: &str, password: &str) -> Vec<u8> {
    let quoted = porthmos_broker::shell_quote(password);
    format!("printf '%s\\n' {quoted} | sudo -S -p '' -v || exit 1\n{script}\n").into_bytes()
}

fn hide(bytes: Vec<u8>, password: &str) -> Vec<u8> {
    match String::from_utf8(bytes) {
        Ok(text) => text.replace(password, HIDDEN).into_bytes(),
        Err(error) => error.into_bytes(),
    }
}

#[async_trait]
impl Exec for SudoRunner {
    async fn run_with_input(&self, command: &Command, input: &[u8]) -> Result<CommandOutput, ExecError> {
        let Some(approved) = self.take_for(command, input) else {
            return self.inner.run_with_input(command, input).await;
        };
        let password = approved.password.as_str();
        let script = with_password(&approved.command, password);
        let mut output = self.inner.run_with_input(&Command::shell(SHELL), &script).await?;
        output.stdout = hide(output.stdout, password);
        output.stderr = hide(output.stderr, password);
        Ok(output)
    }
}

#[cfg(test)]
mod tests;
