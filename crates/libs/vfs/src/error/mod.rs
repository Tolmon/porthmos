use std::fmt;

/// Why an operation failed, for a program to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The server could not be reached, or the connection broke.
    Connect,
    /// Signing in could not be carried out.
    Auth,
    /// The server refused the credentials.
    AuthRejected,
    /// Signed in, but the session could not be started.
    SessionStart,
    /// The user or the caller stopped it.
    Cancelled,
    /// The path does not exist.
    NotFound,
    /// The account may not do this.
    PermissionDenied,
    /// The backend cannot do this at all.
    Unsupported,
    /// Something is already at the path.
    AlreadyExists,
    /// The folder still has something in it.
    NotEmpty,
    /// A file was expected and a folder was found.
    IsADirectory,
    /// Anything else; the message says what.
    Other,
}

/// A failure from a backend: an [`ErrorKind`] and the underlying error, whose message it shows.
#[derive(Debug)]
pub struct ProtocolError {
    kind: ErrorKind,
    source: Box<dyn std::error::Error + Send + Sync>,
}

impl ProtocolError {
    /// An error of `kind` with `source` (an error or a message).
    pub fn new(kind: ErrorKind, source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self { kind, source: source.into() }
    }

    /// The kind of failure.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.source)
    }
}

impl std::error::Error for ProtocolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.source.as_ref())
    }
}

impl From<std::io::Error> for ProtocolError {
    fn from(error: std::io::Error) -> Self {
        let kind = match error.kind() {
            std::io::ErrorKind::NotFound => ErrorKind::NotFound,
            std::io::ErrorKind::PermissionDenied => ErrorKind::PermissionDenied,
            std::io::ErrorKind::AlreadyExists => ErrorKind::AlreadyExists,
            std::io::ErrorKind::DirectoryNotEmpty => ErrorKind::NotEmpty,
            std::io::ErrorKind::IsADirectory => ErrorKind::IsADirectory,
            _ => ErrorKind::Other,
        };
        Self::new(kind, error)
    }
}

#[cfg(test)]
mod tests;
