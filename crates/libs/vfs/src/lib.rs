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
//!     Ok(fs.list(dir).await?.iter().map(|entry| entry.metadata.size).sum())
//! }
//! ```

#![warn(missing_docs)]

mod entry;
mod environment;
mod error;
mod forward;
mod fs;
mod names;
mod path;
/// Shell commands and listing parsers for backends that reach files through a POSIX shell.
pub mod posix;
mod quote;
/// Searching a tree by file name.
pub mod search;
mod server_text;
mod shell;

/// The traits here are `async`; use this attribute to implement them, so that your version of
/// `async-trait` cannot drift from the one the traits were declared with.
pub use async_trait::async_trait;
pub use entry::{Entry, FileKind, Metadata, PART_SUFFIX};
pub use environment::{Environment, ShellInvocation};
pub use error::{ErrorKind, ProtocolError};
pub use forward::{AsyncDuplex, ForwardStream, IncomingConnection, ListenerCloser, PortForwarder, RemoteListener};
pub use fs::{FileSystem, Reader, Writer};
pub use names::{NameProblem, NameRules};
pub use path::VfsPath;
pub use quote::shell_quote;
pub use search::{
    Glob, MAX_SEARCH_DEPTH, MAX_SEARCH_RESULTS, SearchEvent, SearchQuery, SearchSender, glob_match, walk_search,
};
pub use server_text::{SERVER_INFO_CELLS, clean_server_text};
pub use shell::{Shell, ShellSize, ShellStream};
/// Fake backends for tests.
#[cfg(feature = "testing")]
pub mod testing;
