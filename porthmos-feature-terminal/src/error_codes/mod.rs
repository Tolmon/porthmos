use porthmos_error::Error;

use crate::launch::TerminalError;

impl From<TerminalError> for Error {
    fn from(error: TerminalError) -> Self {
        match error {
            TerminalError::NoneFound => Error::new("terminal.none_found"),
            TerminalError::Io(message) => Error::new("terminal.prepare_failed").cause(message),
        }
    }
}

#[cfg(test)]
mod tests;
