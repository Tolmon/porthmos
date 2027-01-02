use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

use crate::{
    Entry, ErrorKind, FileKind, FileSystem, Metadata, NameRules, PortForwarder, ProtocolError, Reader, Shell,
    ShellSize, ShellStream, VfsPath, Writer,
};

#[derive(Debug, Clone)]
enum Node {
    File { data: Vec<u8>, modified: Option<u64>, mode: Option<u32> },
    Dir,
    Symlink(VfsPath),
}

#[derive(Default)]
struct Tree {
    nodes: BTreeMap<VfsPath, Node>,
    folder_modes: BTreeMap<VfsPath, u32>,
    failing_read_dirs: BTreeMap<VfsPath, ErrorKind>,
    failing_reads: BTreeSet<VfsPath>,
    unopenable: BTreeSet<VfsPath>,
    hanging_reads: BTreeMap<VfsPath, usize>,
    failing_home: bool,
    free_space: Option<u64>,
    failing_free_space: bool,
    hanging_free_space: bool,
    connection_lost: bool,
    owners: BTreeMap<VfsPath, (String, String)>,
    denied_stats: BTreeSet<VfsPath>,
    hanging_stats: BTreeSet<VfsPath>,
    server_info: Option<String>,
    failing_shutdowns: BTreeSet<VfsPath>,
    refused_permissions: BTreeSet<VfsPath>,
    refused_deletes: BTreeSet<VfsPath>,
    written_sizes: Vec<(VfsPath, u64)>,
}

const MAX_SYMLINK_HOPS: usize = 8;

impl Tree {
    fn insert_ancestors(&mut self, path: &VfsPath) {
        for ancestor in path.ancestors().skip(1) {
            self.nodes.entry(ancestor.clone()).or_insert(Node::Dir);
        }
    }

    fn resolve(&self, path: &VfsPath) -> Option<&Node> {
        let mut current = path.clone();
        for _ in 0..MAX_SYMLINK_HOPS {
            match self.nodes.get(&current)? {
                Node::Symlink(target) => current = target.clone(),
                node => return Some(node),
            }
        }
        None
    }

    fn children(&self, dir: &VfsPath) -> Vec<(VfsPath, &Node)> {
        self.nodes
            .iter()
            .filter(|(path, _)| path.parent().as_ref() == Some(dir))
            .map(|(path, node)| (path.clone(), node))
            .collect()
    }

    fn is_dir(&self, path: &VfsPath) -> bool {
        matches!(self.nodes.get(path), Some(Node::Dir))
    }
}

fn metadata_of(node: &Node) -> Metadata {
    match node {
        Node::File { data, modified, mode } => {
            Metadata { size: data.len() as u64, modified: modified.map(at), kind: FileKind::File, permissions: *mode }
        }
        Node::Dir => Metadata::new(FileKind::Dir, 0),
        Node::Symlink(_) => Metadata::new(FileKind::Symlink, 0),
    }
}

// The fake's own builders and accessors count in seconds since 1970, which keeps tests short.
fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn not_found(path: &VfsPath) -> ProtocolError {
    ProtocolError::new(ErrorKind::NotFound, format!("No such file: {}", path))
}

/// An in-memory [`FileSystem`] with switches for failures. Times are in seconds since 1970.
#[derive(Clone)]
pub struct FakeFs {
    tree: Arc<Mutex<Tree>>,
    resume_backoff: u64,
    home: VfsPath,
    time_support: bool,
    permission_support: bool,
    time_resolution: u64,
    holds_connection: bool,
    name_rules: NameRules,
    remove_dir_support: bool,
    shell_sizes: Option<Arc<Mutex<Vec<ShellSize>>>>,
    shell_commands: Arc<Mutex<Vec<String>>>,
    forwarder: Option<Arc<dyn PortForwarder>>,
}

impl Default for FakeFs {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeFs {
    /// A file system with an empty `/home/user`.
    pub fn new() -> Self {
        let fs = Self {
            tree: Arc::default(),
            resume_backoff: 0,
            home: VfsPath::new("/home/user"),
            time_support: true,
            permission_support: true,
            time_resolution: 2,
            holds_connection: false,
            name_rules: NameRules::Permissive,
            remove_dir_support: true,
            shell_sizes: None,
            shell_commands: Arc::default(),
            forwarder: None,
        };
        fs.dir("/home/user");
        fs
    }

    /// Adds terminals that echo what is written.
    pub fn with_shell(mut self) -> Self {
        self.shell_sizes = Some(Arc::default());
        self
    }

    /// Adds port forwarding.
    pub fn with_forwarder(mut self, forwarder: Arc<dyn PortForwarder>) -> Self {
        self.forwarder = Some(forwarder);
        self
    }

    /// The sizes shells were resized to.
    pub fn shell_sizes(&self) -> Vec<ShellSize> {
        self.shell_sizes.as_ref().map(|sizes| sizes.lock().unwrap().clone()).unwrap_or_default()
    }

    /// The commands opened in terminals.
    pub fn shell_commands(&self) -> Vec<String> {
        self.shell_commands.lock().unwrap().clone()
    }

    /// Makes `stat` of `path` fail with permission denied.
    pub fn denying_stat(&self, path: impl Into<VfsPath>) -> &Self {
        self.tree.lock().unwrap().denied_stats.insert(path.into());
        self
    }

    /// Makes `stat` of `path` never return.
    pub fn hanging_stat(&self, path: impl Into<VfsPath>) -> &Self {
        self.tree.lock().unwrap().hanging_stats.insert(path.into());
        self
    }

    /// How many clones of this file system are alive.
    pub fn handles(&self) -> usize {
        Arc::strong_count(&self.tree)
    }

    /// Sets the server description.
    pub fn with_server_info(&self, text: &str) -> &Self {
        self.tree.lock().unwrap().server_info = Some(text.to_string());
        self
    }

    /// Sets the reported free space.
    pub fn with_free_space(&self, bytes: u64) -> &Self {
        self.tree.lock().unwrap().free_space = Some(bytes);
        self
    }

    /// Makes `free_space` fail.
    pub fn fail_free_space(&self) -> &Self {
        self.tree.lock().unwrap().failing_free_space = true;
        self
    }

    /// Makes it report a connection state.
    pub fn holding_connection(mut self) -> Self {
        self.holds_connection = true;
        self
    }

    /// Reports the connection as lost.
    pub fn lose_connection(&self) -> &Self {
        self.tree.lock().unwrap().connection_lost = true;
        self
    }

    /// Reports the connection as alive again.
    pub fn restore_connection(&self) -> &Self {
        self.tree.lock().unwrap().connection_lost = false;
        self
    }

    /// Makes `free_space` never return.
    pub fn hanging_free_space(&self) -> &Self {
        self.tree.lock().unwrap().hanging_free_space = true;
        self
    }

    /// Sets the owner and group of `path`.
    pub fn with_owner(&self, path: impl Into<VfsPath>, owner: &str, group: &str) -> &Self {
        self.tree.lock().unwrap().owners.insert(path.into(), (owner.to_string(), group.to_string()));
        self
    }

    /// Adds a folder and its parents.
    pub fn dir(&self, path: impl Into<VfsPath>) -> &Self {
        let path = path.into();
        let mut tree = self.tree.lock().unwrap();
        tree.insert_ancestors(&path);
        tree.nodes.insert(path, Node::Dir);
        self
    }

    /// Adds a file and its parent folders.
    pub fn file(&self, path: impl Into<VfsPath>, data: &[u8], modified: Option<u64>) -> &Self {
        let path = path.into();
        let mut tree = self.tree.lock().unwrap();
        tree.insert_ancestors(&path);
        tree.nodes.insert(path, Node::File { data: data.to_vec(), modified, mode: None });
        self
    }

    /// Adds a file with permission bits.
    pub fn file_with_mode(&self, path: impl Into<VfsPath>, data: &[u8], modified: Option<u64>, mode: u32) -> &Self {
        let path = path.into();
        let mut tree = self.tree.lock().unwrap();
        tree.insert_ancestors(&path);
        tree.nodes.insert(path, Node::File { data: data.to_vec(), modified, mode: Some(mode) });
        self
    }

    /// The permission bits of `path`.
    pub fn mode_of(&self, path: impl Into<VfsPath>) -> Option<u32> {
        let path = path.into();
        let tree = self.tree.lock().unwrap();
        match tree.nodes.get(&path) {
            Some(Node::File { mode, .. }) => *mode,
            Some(Node::Dir) => tree.folder_modes.get(&path).copied(),
            _ => None,
        }
    }

    /// Makes changing the permissions of `path` fail.
    pub fn refuse_permissions(&self, path: impl Into<VfsPath>) -> &Self {
        self.tree.lock().unwrap().refused_permissions.insert(path.into());
        self
    }

    /// Makes deleting `path` fail.
    pub fn refusing_delete(&self, path: impl Into<VfsPath>) -> &Self {
        self.tree.lock().unwrap().refused_deletes.insert(path.into());
        self
    }

    /// Makes `remove_dir` unsupported.
    pub fn without_remove_dir(mut self) -> Self {
        self.remove_dir_support = false;
        self
    }

    /// Sets whether permissions can be changed.
    pub fn with_permission_support(mut self, supported: bool) -> Self {
        self.permission_support = supported;
        self
    }

    /// Adds a symbolic link.
    pub fn symlink(&self, path: impl Into<VfsPath>, target: impl Into<VfsPath>) -> &Self {
        let path = path.into();
        let mut tree = self.tree.lock().unwrap();
        tree.insert_ancestors(&path);
        tree.nodes.insert(path, Node::Symlink(target.into()));
        self
    }

    /// Makes reading the folder fail with permission denied.
    pub fn fail_read_dir(&self, path: impl Into<VfsPath>) -> &Self {
        self.fail_read_dir_with(path, ErrorKind::PermissionDenied)
    }

    /// Makes reading the folder fail with `kind`.
    pub fn fail_read_dir_with(&self, path: impl Into<VfsPath>, kind: ErrorKind) -> &Self {
        self.tree.lock().unwrap().failing_read_dirs.insert(path.into(), kind);
        self
    }

    /// Makes reading `path` stall after `after` bytes.
    pub fn hanging_reads(&self, path: impl Into<VfsPath>, after: usize) -> &Self {
        self.tree.lock().unwrap().hanging_reads.insert(path.into(), after);
        self
    }

    /// Makes opening `path` for reading fail.
    pub fn deny_open(&self, path: impl Into<VfsPath>) -> &Self {
        self.tree.lock().unwrap().unopenable.insert(path.into());
        self
    }

    /// Makes reads of `path` fail after it opens.
    pub fn fail_reads(&self, path: impl Into<VfsPath>) -> &Self {
        self.tree.lock().unwrap().failing_reads.insert(path.into());
        self
    }

    /// The sizes announced to `open_write_sized`.
    pub fn written_sizes(&self) -> Vec<(VfsPath, u64)> {
        self.tree.lock().unwrap().written_sizes.clone()
    }

    /// Makes finishing a write to `path` fail.
    pub fn fail_shutdown(&self, path: impl Into<VfsPath>) -> &Self {
        self.tree.lock().unwrap().failing_shutdowns.insert(path.into());
        self
    }

    /// Makes `home` fail.
    pub fn fail_home(&self) -> &Self {
        self.tree.lock().unwrap().failing_home = true;
        self
    }

    /// Sets the resume backoff.
    pub fn with_resume_backoff(mut self, bytes: u64) -> Self {
        self.resume_backoff = bytes;
        self
    }

    /// Sets the name rules.
    pub fn with_name_rules(mut self, rules: NameRules) -> Self {
        self.name_rules = rules;
        self
    }

    /// Sets whether modification times can be set.
    pub fn with_time_support(mut self, supported: bool) -> Self {
        self.time_support = supported;
        self
    }

    /// Sets the time resolution.
    pub fn with_time_resolution(mut self, seconds: u64) -> Self {
        self.time_resolution = seconds;
        self
    }

    /// The modification time of the file at `path`.
    pub fn modified_of(&self, path: impl Into<VfsPath>) -> Option<u64> {
        match self.tree.lock().unwrap().nodes.get(&path.into() as &VfsPath) {
            Some(Node::File { modified, .. }) => *modified,
            _ => None,
        }
    }

    /// Sets the home folder, creating it.
    pub fn with_home(mut self, home: impl Into<VfsPath>) -> Self {
        let home = home.into();
        self.dir(&home);
        self.home = home;
        self
    }

    /// The content of the file at `path`.
    pub fn contents(&self, path: impl Into<VfsPath>) -> Option<Vec<u8>> {
        match self.tree.lock().unwrap().nodes.get(&path.into() as &VfsPath) {
            Some(Node::File { data, .. }) => Some(data.clone()),
            _ => None,
        }
    }

    /// Whether anything is at `path`.
    pub fn exists(&self, path: impl Into<VfsPath>) -> bool {
        self.tree.lock().unwrap().nodes.contains_key(&path.into() as &VfsPath)
    }
}

struct HangingReader {
    data: std::io::Cursor<Vec<u8>>,
}

impl AsyncRead for HangingReader {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if self.data.position() < self.data.get_ref().len() as u64 {
            return Pin::new(&mut self.data).poll_read(cx, buf);
        }
        Poll::Pending
    }
}

struct FailingReader;

impl AsyncRead for FailingReader {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Err(io::Error::other("injected read failure")))
    }
}

struct FakeWriter {
    tree: Arc<Mutex<Tree>>,
    path: VfsPath,
}

impl AsyncWrite for FakeWriter {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let mut tree = self.tree.lock().unwrap();
        match tree.nodes.get_mut(&self.path) {
            Some(Node::File { data, .. }) => {
                data.extend_from_slice(buf);
                Poll::Ready(Ok(buf.len()))
            }
            _ => Poll::Ready(Err(io::Error::from(io::ErrorKind::NotFound))),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.tree.lock().unwrap().failing_shutdowns.contains(&self.path) {
            return Poll::Ready(Err(io::Error::other("shutdown refused")));
        }
        Poll::Ready(Ok(()))
    }
}

#[async_trait]
impl Shell for FakeFs {
    async fn open_shell(
        &self, _term: &str, _size: ShellSize, _env: &[(&str, &str)],
    ) -> Result<ShellStream, ProtocolError> {
        let Some(sizes) = self.shell_sizes.clone() else {
            return Err(ProtocolError::new(ErrorKind::Unsupported, "this connection can't open a terminal"));
        };
        let (written, mut incoming) = tokio::io::duplex(64 * 1024);
        let (mut outgoing, output) = tokio::io::duplex(64 * 1024);
        let (exit_sender, exit) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut buffer = [0u8; 4096];
            while let Ok(count) = incoming.read(&mut buffer).await {
                if count == 0 || outgoing.write_all(&buffer[..count]).await.is_err() {
                    break;
                }
            }
            let _ = outgoing.shutdown().await;
            let _ = exit_sender.send(Some(0));
        });
        Ok(ShellStream {
            reader: Box::new(output),
            writer: Box::new(written),
            resize: Box::new(move |size| sizes.lock().unwrap().push(size)),
            exit,
        })
    }

    async fn open_command(&self, command: &str, term: &str, size: ShellSize) -> Result<ShellStream, ProtocolError> {
        let stream = self.open_shell(term, size, &[]).await?;
        self.shell_commands.lock().unwrap().push(command.to_string());
        Ok(stream)
    }
}

#[async_trait]
impl FileSystem for FakeFs {
    fn shell(&self) -> Option<&dyn Shell> {
        self.shell_sizes.is_some().then_some(self as &dyn Shell)
    }

    fn forwarder(&self) -> Option<Arc<dyn PortForwarder>> {
        self.forwarder.clone()
    }

    async fn set_modified(&self, path: &VfsPath, time: SystemTime) -> Result<(), ProtocolError> {
        if !self.time_support {
            return Err(ProtocolError::new(ErrorKind::Unsupported, "this connection can't set modification times"));
        }
        let seconds = time.duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or_default();
        let mut tree = self.tree.lock().unwrap();
        match tree.nodes.get_mut(path) {
            Some(Node::File { modified, .. }) => {
                *modified = Some(seconds);
                Ok(())
            }
            _ => Err(not_found(path)),
        }
    }

    fn can_set_modified(&self) -> bool {
        self.time_support
    }

    async fn set_permissions(&self, path: &VfsPath, mode: u32) -> Result<(), ProtocolError> {
        if !self.permission_support {
            return Err(ProtocolError::new(ErrorKind::Unsupported, "this connection can't set permissions"));
        }
        let mut tree = self.tree.lock().unwrap();
        if tree.refused_permissions.contains(path) {
            return Err(ProtocolError::new(ErrorKind::PermissionDenied, "permission change refused"));
        }
        match tree.nodes.get_mut(path) {
            Some(Node::File { mode: stored, .. }) => {
                *stored = Some(mode);
                Ok(())
            }
            Some(Node::Dir) => {
                tree.folder_modes.insert(path.clone(), mode);
                Ok(())
            }
            _ => Err(not_found(path)),
        }
    }

    fn can_set_permissions(&self) -> bool {
        self.permission_support
    }

    fn name_rules(&self) -> NameRules {
        self.name_rules
    }

    fn server_info(&self) -> Option<String> {
        self.tree.lock().unwrap().server_info.clone()
    }

    fn time_resolution(&self) -> Duration {
        Duration::from_secs(self.time_resolution)
    }

    async fn list(&self, dir: &VfsPath) -> Result<Vec<Entry>, ProtocolError> {
        let tree = self.tree.lock().unwrap();
        if !matches!(tree.resolve(dir), Some(Node::Dir)) {
            return Err(not_found(dir));
        }
        Ok(tree
            .children(dir)
            .into_iter()
            .map(|(path, node)| {
                let resolved = tree.resolve(&path).map(metadata_of).unwrap_or_else(|| metadata_of(node));
                let (owner, group) = match tree.owners.get(&path) {
                    Some((owner, group)) => (Some(owner.clone()), Some(group.clone())),
                    None => (None, None),
                };
                let link_target = match node {
                    Node::Symlink(target) => Some(target.to_string_lossy().into_owned()),
                    _ => None,
                };
                let mut entry = Entry::new(path, resolved);
                entry.owner = owner;
                entry.group = group;
                entry.link_target = link_target;
                entry
            })
            .collect())
    }

    async fn read_dir(&self, dir: &VfsPath) -> Result<Vec<Entry>, ProtocolError> {
        let tree = self.tree.lock().unwrap();
        if let Some(kind) = tree.failing_read_dirs.get(dir) {
            return Err(ProtocolError::new(*kind, "Directory listing failed"));
        }
        if !tree.is_dir(dir) {
            return Err(not_found(dir));
        }
        Ok(tree.children(dir).into_iter().map(|(path, node)| Entry::new(path, metadata_of(node))).collect())
    }

    async fn stat(&self, path: &VfsPath) -> Result<Metadata, ProtocolError> {
        let hangs = self.tree.lock().unwrap().hanging_stats.contains(path);
        if hangs {
            std::future::pending::<()>().await;
        }
        let tree = self.tree.lock().unwrap();
        if tree.denied_stats.contains(path) {
            return Err(ProtocolError::new(ErrorKind::PermissionDenied, "permission denied"));
        }
        tree.resolve(path).map(metadata_of).ok_or_else(|| not_found(path))
    }

    async fn create_dir(&self, path: &VfsPath) -> Result<(), ProtocolError> {
        let mut tree = self.tree.lock().unwrap();
        if !path.parent().is_some_and(|parent| tree.is_dir(&parent)) {
            return Err(not_found(path));
        }
        if tree.nodes.contains_key(path) {
            return Err(ProtocolError::new(ErrorKind::Other, "File exists"));
        }
        tree.nodes.insert(path.clone(), Node::Dir);
        Ok(())
    }

    async fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<(), ProtocolError> {
        let mut tree = self.tree.lock().unwrap();
        if !tree.nodes.contains_key(from) {
            return Err(not_found(from));
        }
        let moved: Vec<(VfsPath, Node)> = tree
            .nodes
            .iter()
            .filter(|(path, _)| path.starts_with(from))
            .map(|(path, node)| (to.join(path.strip_prefix(from).unwrap_or_else(|| path.clone())), node.clone()))
            .collect();
        tree.nodes.retain(|path, _| !path.starts_with(from) && !path.starts_with(to));
        tree.nodes.extend(moved);
        Ok(())
    }

    async fn remove_file(&self, path: &VfsPath) -> Result<(), ProtocolError> {
        let mut tree = self.tree.lock().unwrap();
        match tree.nodes.get(path) {
            Some(Node::File { .. } | Node::Symlink(_)) => {
                tree.nodes.remove(path);
                Ok(())
            }
            Some(Node::Dir) => Err(ProtocolError::new(ErrorKind::IsADirectory, "Is a directory")),
            None => Err(not_found(path)),
        }
    }

    async fn remove_dir(&self, path: &VfsPath) -> Result<(), ProtocolError> {
        if !self.remove_dir_support {
            return Err(ProtocolError::new(ErrorKind::Unsupported, "remove_dir is not supported"));
        }
        let mut tree = self.tree.lock().unwrap();
        match tree.nodes.get(path) {
            None => Err(not_found(path)),
            Some(Node::Dir) if !tree.children(path).is_empty() => {
                Err(ProtocolError::new(ErrorKind::NotEmpty, format!("{} is not empty", path)))
            }
            Some(Node::Dir) => {
                tree.nodes.remove(path);
                Ok(())
            }
            Some(_) => Err(ProtocolError::new(ErrorKind::Other, format!("{} is not a folder", path))),
        }
    }

    async fn delete(&self, path: &VfsPath) -> Result<(), ProtocolError> {
        let mut tree = self.tree.lock().unwrap();
        if !tree.nodes.contains_key(path) {
            return Err(not_found(path));
        }
        if tree.refused_deletes.contains(path) {
            return Err(ProtocolError::new(ErrorKind::PermissionDenied, format!("{} can't be deleted", path)));
        }
        tree.nodes.retain(|candidate, _| !candidate.starts_with(path));
        Ok(())
    }

    async fn connection_alive(&self) -> Option<bool> {
        self.holds_connection.then(|| !self.tree.lock().unwrap().connection_lost)
    }

    async fn free_space(&self, _dir: &VfsPath) -> Result<Option<u64>, ProtocolError> {
        let hangs = self.tree.lock().unwrap().hanging_free_space;
        if hangs {
            std::future::pending::<()>().await;
        }
        let tree = self.tree.lock().unwrap();
        if tree.failing_free_space {
            return Err(ProtocolError::new(ErrorKind::Other, "free space unavailable"));
        }
        Ok(tree.free_space)
    }

    async fn home(&self) -> Result<VfsPath, ProtocolError> {
        if self.tree.lock().unwrap().failing_home {
            return Err(ProtocolError::new(ErrorKind::PermissionDenied, "Permission denied"));
        }
        Ok(self.home.clone())
    }

    async fn open_read(&self, path: &VfsPath, offset: u64) -> Result<Reader, ProtocolError> {
        let tree = self.tree.lock().unwrap();
        if tree.unopenable.contains(path) {
            return Err(ProtocolError::new(ErrorKind::PermissionDenied, "Permission denied"));
        }
        if tree.failing_reads.contains(path) {
            return Ok(Box::new(FailingReader));
        }
        match tree.resolve(path) {
            Some(Node::File { data, .. }) => {
                let start = (offset as usize).min(data.len());
                if let Some(after) = tree.hanging_reads.get(path) {
                    let end = (start + after).min(data.len());
                    return Ok(Box::new(HangingReader { data: std::io::Cursor::new(data[start..end].to_vec()) }));
                }
                Ok(Box::new(std::io::Cursor::new(data[start..].to_vec())))
            }
            _ => Err(not_found(path)),
        }
    }

    async fn open_write_sized(&self, path: &VfsPath, offset: u64, size: u64) -> Result<Writer, ProtocolError> {
        self.tree.lock().unwrap().written_sizes.push((path.clone(), size));
        self.open_write(path, offset).await
    }

    async fn open_write(&self, path: &VfsPath, offset: u64) -> Result<Writer, ProtocolError> {
        let mut tree = self.tree.lock().unwrap();
        if !path.parent().is_some_and(|parent| tree.is_dir(&parent)) {
            return Err(not_found(path));
        }
        let start = match tree.nodes.get_mut(path) {
            Some(Node::File { data, .. }) if offset > 0 => {
                data.resize(offset as usize, 0);
                offset
            }
            _ => {
                tree.nodes.insert(path.clone(), Node::File { data: Vec::new(), modified: None, mode: None });
                0
            }
        };
        Ok(Writer { stream: Box::new(FakeWriter { tree: self.tree.clone(), path: path.clone() }), offset: start })
    }

    fn resume_backoff(&self) -> u64 {
        self.resume_backoff
    }
}
