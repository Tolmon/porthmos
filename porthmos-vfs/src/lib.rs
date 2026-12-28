//! An async file system contract for local and remote backends.
//!
//! A backend implements [`FileSystem`]; paths are [`VfsPath`]s and failures are [`ProtocolError`]s.
//! The `testing` feature adds fake backends. The local disk backend is the `porthmos-lfs` crate.
//!
//! ```
//! use porthmos_vfs::{FileSystem, ProtocolError, VfsPath};
//!
//! // Works with any backend.
//! async fn total_size(fs: &dyn FileSystem, dir: &VfsPath) -> Result<u64, ProtocolError> {
//!     Ok(fs.list(dir).await?.iter().map(|entry| entry.size).sum())
//! }
//! ```

mod command;
mod entry;
mod error;
mod form;
mod forward;
mod fs;
mod names;
mod path;
pub mod posix;
mod prompt;
mod protocol;
mod quote;
pub mod search;
mod server_text;
mod shell;

pub use async_trait::async_trait;
pub use command::{CommandOutput, CommandRunner, CommandStream, StreamEnd};
pub use entry::{DirItem, Entry, FileKind, Metadata, PART_SUFFIX, join_remote};
pub use error::{ErrorKind, ProtocolError};
pub use form::{Choice, CommonField, ConnectionForm, OptionField, OptionKind, PortField, RESERVED_KEYS};
pub use forward::{AsyncDuplex, ForwardStream, IncomingConnection, ListenerCloser, PortForwarder, RemoteListener};
pub use fs::{FileSystem, Reader, Writer};
pub use names::{NameProblem, NameRules};
pub use path::VfsPath;
pub use prompt::{Answer, PASSWORD_LABEL, Prompter, Question};
pub use protocol::{Environment, Protocol, ShellInvocation, Target};
pub use quote::shell_quote;
pub use search::{
    Glob, MAX_SEARCH_DEPTH, MAX_SEARCH_RESULTS, SearchEvent, SearchQuery, SearchSender, glob_match, walk_search,
};
pub use server_text::{SERVER_INFO_CELLS, clean_server_text};
pub use shell::{ShellSize, ShellStream};
#[cfg(feature = "testing")]
pub mod testing;
