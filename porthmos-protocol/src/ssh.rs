//! porthmos-ssh has its own target and prompt types; this is where the desktop's meet them.

use porthmos_ssh::{ConnectOptions, Session};
use porthmos_vfs::{Environment, ProtocolError, ShellInvocation, async_trait};

use crate::{Answer, OptionField, OptionKind, Prompter, Question, Target};

const fn text_field(key: &'static str, label: &'static str) -> OptionField {
    OptionField { key, label, required: false, kind: OptionKind::Text { default: "" } }
}

pub const PROXY_FIELD: OptionField = text_field("proxy", "Proxy");
pub const PROXY_USER_FIELD: OptionField = text_field("proxy_user", "Proxy user");
pub const PROXY_PASSWORD_FIELD: OptionField =
    OptionField { key: "proxy_password", label: "Proxy password", required: false, kind: OptionKind::Secret };
pub const PROXY_COMMAND_FIELD: OptionField = text_field("proxy_command", "Proxy command");
pub const PROXY_JUMP_FIELD: OptionField = text_field("proxy_jump", "Jump host");

fn to_ssh(target: &Target) -> porthmos_ssh::Target {
    let Target { name, host, port, username, password, options } = target.clone();
    porthmos_ssh::Target { name, host, port, username, password, options }
}

pub fn from_ssh(target: porthmos_ssh::Target) -> Target {
    let porthmos_ssh::Target { name, host, port, username, password, options } = target;
    Target { name, host, port, username, password, options }
}

struct Asks<'a>(&'a mut dyn Prompter);

#[async_trait]
impl porthmos_ssh::Prompter for Asks<'_> {
    async fn ask(&mut self, question: porthmos_ssh::Question) -> Option<porthmos_ssh::Answer> {
        let question = match question {
            porthmos_ssh::Question::Password { username, name, secret, retry } => {
                Question::Password { username, name, secret, retry }
            }
            porthmos_ssh::Question::TrustHostKey { name, host, port, key_type, fingerprint } => {
                Question::TrustHostKey { name, host, port, key_type, fingerprint }
            }
        };
        self.0.ask(question).await.map(|answer| match answer {
            Answer::Password(password) => porthmos_ssh::Answer::Password(password),
            Answer::Confirmed => porthmos_ssh::Answer::Confirmed,
        })
    }
}

pub async fn connect(
    target: &Target, prompter: &mut dyn Prompter, options: &ConnectOptions,
) -> Result<Session, ProtocolError> {
    porthmos_ssh::connect(&to_ssh(target), &mut Asks(prompter), options).await
}

pub fn discover(env: &Environment) -> Result<Vec<Target>, ProtocolError> {
    Ok(porthmos_ssh::discover(env)?.into_iter().map(from_ssh).collect())
}

pub fn shell_command(target: &Target, env: &Environment) -> ShellInvocation {
    porthmos_ssh::shell_command(&to_ssh(target), env)
}
