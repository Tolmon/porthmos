use std::{collections::BTreeMap, fmt, sync::Arc};

use porthmos_exec::Exec;
use porthmos_vfs::{Environment, FileSystem, ProtocolError, ShellInvocation, async_trait};

use crate::{ConnectionForm, Prompter};

/// What a connection gives: its files and, where the server takes commands, a way to run them.
pub struct Connected {
    pub fs: Arc<dyn FileSystem>,
    pub exec: Option<Arc<dyn Exec>>,
}

impl From<Arc<dyn FileSystem>> for Connected {
    fn from(fs: Arc<dyn FileSystem>) -> Self {
        Self { fs, exec: None }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub options: BTreeMap<String, String>,
}

impl Target {
    pub fn option(&self, key: &str) -> Option<&str> {
        self.options.get(key).map(String::as_str)
    }
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Target")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("options", &self.options.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[async_trait]
pub trait Protocol: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn description(&self) -> &'static str {
        ""
    }
    fn limits_note(&self) -> Option<&'static str> {
        None
    }
    fn default_port(&self) -> u16;
    fn connection_form(&self) -> ConnectionForm {
        ConnectionForm::standard(self.default_port())
    }
    fn discover(&self, _env: &Environment) -> Result<Vec<Target>, ProtocolError> {
        Ok(Vec::new())
    }
    async fn connect(&self, target: &Target, prompter: &mut dyn Prompter) -> Result<Connected, ProtocolError>;
    fn shell_command(&self, _target: &Target, _env: &Environment) -> Option<ShellInvocation> {
        None
    }
}

#[cfg(test)]
mod tests;
