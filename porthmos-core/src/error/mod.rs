use crate::i18n;
use std::fmt::Display;

use porthmos_error::Error;
use porthmos_vfs::{ErrorKind, ProtocolError};

use crate::{Message, config::snippets::SnippetsError, import::ImportError, secrets::SecretError};

pub fn user_message(context: impl AsRef<str>, err: &dyn Display) -> String {
    Message::with_cause(context.as_ref(), err).to_string()
}

pub fn failure_report(context: impl AsRef<str>, err: &dyn Display) -> Message {
    Message::with_cause(context.as_ref(), err)
}

pub fn connection_cancelled() -> String {
    i18n::text("connection.cancelled")
}

pub fn search_incomplete_note(unreadable: usize) -> String {
    i18n::plural("search.incomplete", unreadable)
}

pub fn connect_failure_message(error: &ProtocolError, name: &str, protocol_display: &str) -> Message {
    match error.kind() {
        ErrorKind::Auth => failure_report(i18n::text_with("connection.auth_error", &[("name", name)]), error),
        ErrorKind::AuthRejected => Message::new(i18n::text_with("connection.auth_failed", &[("name", name)])),
        ErrorKind::SessionStart => failure_report(
            i18n::text_with("connection.session_start", &[("name", name), ("protocol", protocol_display)]),
            error,
        ),
        ErrorKind::Cancelled => Message::new(connection_cancelled()),
        _ => {
            let unable = i18n::text_with("connection.unable", &[("name", name)]);
            match network_failure(error) {
                Some(key) => failure_report(unable, &i18n::text(key)),
                None => failure_report(unable, error),
            }
        }
    }
}

pub fn protocol_error(error: &ProtocolError) -> Error {
    let code = match error.kind() {
        ErrorKind::AuthRejected => return Error::new("connection.auth_failed"),
        ErrorKind::Connect => network_failure(error).unwrap_or("connection.unable"),
        ErrorKind::Auth => "connection.auth_error",
        ErrorKind::SessionStart => "connection.session_start",
        ErrorKind::Cancelled => "connection.cancelled",
        ErrorKind::NotFound => "file.not_found",
        ErrorKind::PermissionDenied => "file.permission_denied",
        ErrorKind::Unsupported => "operation.unsupported",
        // Other, and the kinds that have no code of their own.
        _ => network_failure(error).unwrap_or("operation.failed"),
    };
    Error::new(code).cause(error)
}

impl From<SecretError> for Error {
    fn from(error: SecretError) -> Self {
        match error {
            SecretError::TimedOut => Error::new("secrets.timed_out"),
            SecretError::Backend(message) => Error::new("secrets.backend").cause(message),
        }
    }
}

impl From<SnippetsError> for Error {
    fn from(error: SnippetsError) -> Self {
        match error {
            SnippetsError::Invalid(problem) => Error::new("snippets.invalid").cause(format!("{problem:?}")),
            SnippetsError::Duplicate => Error::new("snippets.duplicate"),
            SnippetsError::Full => Error::new("snippets.full"),
            SnippetsError::Protected => Error::new("snippets.protected"),
        }
    }
}

impl From<ImportError> for Error {
    fn from(error: ImportError) -> Self {
        match error {
            ImportError::TooLarge => Error::new("import.too_large"),
            ImportError::Unreadable(cause) => Error::new("import.unreadable").cause(cause),
            ImportError::WrongFormat(key) => Error::new("import.wrong_format").cause(key),
        }
    }
}

fn network_failure(error: &ProtocolError) -> Option<&'static str> {
    let first: &(dyn std::error::Error + 'static) = error;
    std::iter::successors(Some(first), |cause| cause.source()).find_map(|cause| {
        let direct = cause.downcast_ref::<std::io::Error>().and_then(|io| network_key(io.kind()));
        direct.or_else(|| network_key_in(&cause.to_string()))
    })
}

fn network_key(kind: std::io::ErrorKind) -> Option<&'static str> {
    use std::io::ErrorKind as Io;
    match kind {
        Io::ConnectionRefused => Some("connection.refused"),
        Io::TimedOut => Some("connection.timed_out"),
        Io::HostUnreachable | Io::NetworkUnreachable => Some("connection.unreachable"),
        _ => None,
    }
}

fn network_key_in(text: &str) -> Option<&'static str> {
    const WINDOWS_HOST_NOT_FOUND: i32 = 11001;
    if text.contains("failed to lookup address information") {
        return Some("connection.unknown_host");
    }
    let (_, rest) = text.split_once("(os error ")?;
    let code: i32 = rest.split_once(')')?.0.parse().ok()?;
    if cfg!(windows) && code == WINDOWS_HOST_NOT_FOUND {
        return Some("connection.unknown_host");
    }
    network_key(std::io::Error::from_raw_os_error(code).kind())
}

#[cfg(test)]
mod tests;
