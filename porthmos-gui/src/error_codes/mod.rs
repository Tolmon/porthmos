use porthmos_error::Error;

use crate::native::NativeError;
use crate::shortcuts::AssignError;

impl From<NativeError> for Error {
    fn from(error: NativeError) -> Self {
        Error::new("drag.failed").cause(error)
    }
}

impl From<AssignError> for Error {
    fn from(error: AssignError) -> Self {
        match error {
            AssignError::Reserved => Error::new("shortcut.reserved"),
            AssignError::UsedBy(owner) => Error::new("shortcut.used").affects(format!("shortcut {}", owner.name())),
        }
    }
}

#[cfg(test)]
mod tests;
