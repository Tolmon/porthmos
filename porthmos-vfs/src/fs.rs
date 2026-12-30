use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, SystemTime},
};

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::{
    Entry, ErrorKind, Metadata, NameRules, PortForwarder, ProtocolError, SearchQuery, SearchSender, Shell, VfsPath,
    search::walk_search,
};

/// The content of an open file.
pub type Reader = Box<dyn AsyncRead + Send + Unpin>;

/// A file open for writing. Shut the stream down to finish the file.
pub struct Writer {
    /// Where to write.
    pub stream: Box<dyn AsyncWrite + Send + Unpin>,
    /// The position writing starts at, which may be less than was asked for.
    pub offset: u64,
}

/// A local or remote file system.
#[async_trait]
pub trait FileSystem: Send + Sync {
    /// The folder as a user should see it. Whether a link's metadata is its own or its target's is up
    /// to the backend; `link_target` is set either way.
    async fn list(&self, dir: &VfsPath) -> Result<Vec<Entry>, ProtocolError>;
    /// The folder as it is, for walking it: links are never followed, so their kind is
    /// [`FileKind::Symlink`](crate::FileKind::Symlink).
    async fn read_dir(&self, dir: &VfsPath) -> Result<Vec<Entry>, ProtocolError>;
    /// What is at `path`, following symbolic links.
    async fn stat(&self, path: &VfsPath) -> Result<Metadata, ProtocolError>;
    /// Creates one folder. The parent must exist.
    async fn create_dir(&self, path: &VfsPath) -> Result<(), ProtocolError>;
    /// Renames or moves `from` to `to`.
    async fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<(), ProtocolError>;
    /// Removes one file or link.
    async fn remove_file(&self, path: &VfsPath) -> Result<(), ProtocolError>;
    /// Removes what is at `path`, including everything inside a folder.
    async fn delete(&self, path: &VfsPath) -> Result<(), ProtocolError>;
    /// Removes a folder only if it is empty. The default says it is unsupported.
    async fn remove_dir(&self, _path: &VfsPath) -> Result<(), ProtocolError> {
        Err(ProtocolError::new(
            ErrorKind::Unsupported,
            "this connection can't remove a folder without deleting what is inside it",
        ))
    }
    /// The folder browsing starts in.
    async fn home(&self) -> Result<VfsPath, ProtocolError>;
    /// Reads a file from byte `offset`.
    async fn open_read(&self, path: &VfsPath, offset: u64) -> Result<Reader, ProtocolError>;
    /// Writes a file from byte `offset`; 0 replaces it. See [`Writer::offset`].
    async fn open_write(&self, path: &VfsPath, offset: u64) -> Result<Writer, ProtocolError>;
    /// Like [`open_write`](Self::open_write), for backends that need the final size up front.
    async fn open_write_sized(&self, path: &VfsPath, offset: u64, _size: u64) -> Result<Writer, ProtocolError> {
        self.open_write(path, offset).await
    }
    /// Whether the connection is still up; `None` if there is no connection to lose.
    async fn connection_alive(&self) -> Option<bool> {
        None
    }
    /// The terminals of this backend, if it can open any.
    fn shell(&self) -> Option<&dyn Shell> {
        None
    }
    /// Port forwarding over this connection, if it can do it.
    fn forwarder(&self) -> Option<Arc<dyn PortForwarder>> {
        None
    }
    /// The most transfers to run at once, if the backend has a limit.
    fn transfer_limit(&self) -> Option<usize> {
        None
    }
    /// How many bytes before the end of a partial file a resumed transfer should start again.
    fn resume_backoff(&self) -> u64 {
        0
    }
    /// What the server says it is, cleaned for display.
    fn server_info(&self) -> Option<String> {
        None
    }
    /// Sets the modification time. The default says it is unsupported.
    async fn set_modified(&self, _path: &VfsPath, _modified: SystemTime) -> Result<(), ProtocolError> {
        Err(ProtocolError::new(ErrorKind::Unsupported, "this connection can't set modification times"))
    }

    /// Whether [`set_modified`](Self::set_modified) works.
    fn can_set_modified(&self) -> bool {
        false
    }

    /// Sets Unix permission bits. The default says it is unsupported.
    async fn set_permissions(&self, _path: &VfsPath, _mode: u32) -> Result<(), ProtocolError> {
        Err(ProtocolError::new(ErrorKind::Unsupported, "this connection can't set permissions"))
    }

    /// Whether [`set_permissions`](Self::set_permissions) works.
    fn can_set_permissions(&self) -> bool {
        false
    }

    /// How far apart two modification times must be to count as different.
    fn time_resolution(&self) -> Duration {
        Duration::from_secs(2)
    }
    /// Which file names the backend accepts.
    fn name_rules(&self) -> NameRules {
        NameRules::Permissive
    }
    /// The bytes available in `dir`, or `None` if the backend cannot tell.
    async fn free_space(&self, _dir: &VfsPath) -> Result<Option<u64>, ProtocolError> {
        Ok(None)
    }
    /// Searches under `query.root`, sending results to `tx` until done or `cancel` is set.
    async fn search(&self, query: SearchQuery, tx: SearchSender, cancel: Arc<AtomicBool>) {
        walk_search(self, query, tx, cancel).await
    }
}
