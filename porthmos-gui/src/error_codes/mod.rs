use porthmos_core::Error;

use crate::native::NativeError;

impl From<NativeError> for Error {
    fn from(error: NativeError) -> Self {
        Error::new("drag.failed").cause(error)
    }
}

#[cfg(test)]
mod tests;
