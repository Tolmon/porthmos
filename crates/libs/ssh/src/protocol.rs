//! `porthmos-protocol` has its own target and prompt types; this is where they meet SSH's.

use porthmos_protocol::{Answer, OptionField, OptionKind, Prompter, Question, Target};
use porthmos_vfs::{Environment, ProtocolError, ShellInvocation, async_trait};

use crate::{ConnectOptions, Session};

const fn text_field(key: &'static str, label: &'static str) -> OptionField {
    OptionField { key, label, required: false, kind: OptionKind::Text { default: "" } }
}

pub const PROXY_FIELD: OptionField = text_field("proxy", "Proxy");
pub const PROXY_USER_FIELD: OptionField = text_field("proxy_user", "Proxy user");
pub const PROXY_PASSWORD_FIELD: OptionField =
    OptionField { key: "proxy_password", label: "Proxy password", required: false, kind: OptionKind::Secret };
pub const PROXY_COMMAND_FIELD: OptionField = text_field("proxy_command", "Proxy command");
pub const PROXY_JUMP_FIELD: OptionField = text_field("proxy_jump", "Jump host");

fn to_ssh(target: &Target) -> crate::Target {
    let Target { name, host, port, username, password, options } = target.clone();
    crate::Target { name, host, port, username, password, options }
}

pub fn from_ssh(target: crate::Target) -> Target {
    let crate::Target { name, host, port, username, password, options } = target;
    Target { name, host, port, username, password, options }
}

struct Asks<'a>(&'a mut dyn Prompter);

#[async_trait]
impl crate::Prompter for Asks<'_> {
    async fn ask(&mut self, question: crate::Question) -> Option<crate::Answer> {
        let question = match question {
            crate::Question::Password { username, name, secret, retry } => {
                Question::Password { username, name, secret, retry }
            }
            crate::Question::TrustHostKey { name, host, port, key_type, fingerprint } => {
                Question::TrustHostKey { name, host, port, key_type, fingerprint }
            }
        };
        self.0.ask(question).await.map(|answer| match answer {
            Answer::Password(password) => crate::Answer::Password(password),
            Answer::Confirmed => crate::Answer::Confirmed,
        })
    }
}

pub async fn connect(
    target: &Target, prompter: &mut dyn Prompter, options: &ConnectOptions,
) -> Result<Session, ProtocolError> {
    crate::connect(&to_ssh(target), &mut Asks(prompter), options).await
}

pub fn discover(env: &Environment) -> Result<Vec<Target>, ProtocolError> {
    Ok(crate::discover(env)?.into_iter().map(from_ssh).collect())
}

pub fn shell_command(target: &Target, env: &Environment) -> ShellInvocation {
    crate::shell_command(&to_ssh(target), env)
}
