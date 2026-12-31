//! The connection model: what a protocol asks the user for, and what connecting gives back.

mod failure;
mod form;
mod prompt;
mod protocol;
#[cfg(feature = "ssh")]
pub mod ssh;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use failure::exec_failure;
pub use form::{Choice, CommonField, ConnectionForm, OptionField, OptionKind, PortField, RESERVED_KEYS};
pub use prompt::{Answer, PASSWORD_LABEL, Prompter, Question};
pub use protocol::{Connected, Protocol, Target};
