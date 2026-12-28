#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

/// Reading and editing the text of `authorized_keys` files.
pub mod authorized;
mod error;
mod generate;
/// Converting private keys, PuTTY `.ppk` included, to OpenSSH format.
pub mod import;
/// Listing and saving key files on disk.
pub mod local;
mod name;

pub use error::KeyError;
pub use generate::{GeneratedKey, KeyKind, PublicInfo, describe, generate, parse_public};
pub use name::{NameProblem, name_problem};
