use std::fmt;

use porthmos_vfs::async_trait;

/// The name of the login password, as `Question::Password::secret`.
pub const PASSWORD_LABEL: &str = "Password";

/// What a connection has to ask before it can go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    Password { username: String, name: String, secret: &'static str, retry: bool },
    TrustHostKey { name: String, host: String, port: u16, key_type: String, fingerprint: String },
}

#[derive(Clone, PartialEq, Eq)]
pub enum Answer {
    Password(String),
    Confirmed,
}

impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Answer::Password(_) => f.write_str("Password(<redacted>)"),
            Answer::Confirmed => f.write_str("Confirmed"),
        }
    }
}

/// Puts a question to whoever is connecting; `None` cancels.
#[async_trait]
pub trait Prompter: Send {
    async fn ask(&mut self, question: Question) -> Option<Answer>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_the_password() {
        assert!(!format!("{:?}", Answer::Password("hunter2".into())).contains("hunter2"));
    }
}
