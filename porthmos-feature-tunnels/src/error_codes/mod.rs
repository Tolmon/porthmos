use porthmos_error::Error;

use crate::TunnelsError;

impl From<TunnelsError> for Error {
    fn from(error: TunnelsError) -> Self {
        match error {
            TunnelsError::Invalid(problem) => Error::new("tunnels.invalid").cause(format!("{problem:?}")),
            TunnelsError::Duplicate => Error::new("tunnels.duplicate"),
            TunnelsError::Protected => Error::new("tunnels.protected"),
        }
    }
}

#[cfg(test)]
mod tests;
