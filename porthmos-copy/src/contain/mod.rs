//! Names a server sends are data, never paths. Every remote file system is wrapped in [`contained`], so no listing
//! or search result can carry a name that leads out of the folder it was listed in.

use std::sync::{Arc, atomic::AtomicBool};

use porthmos_vfs::{
    DirItem, Entry, FileSystem, Metadata, NameRules, PortForwarder, ProtocolError, Reader, SearchEvent, SearchQuery,
    SearchSender, ShellSize, ShellStream, VfsPath, Writer, async_trait,
};

/// Whether `name` is exactly one path component. What this computer cannot store (drive letters, reserved device
/// names) is renamed by [`NameRules`] where the file is written.
pub fn is_plain_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0']) && !(cfg!(windows) && name.contains('\\'))
}

/// `fs` with every entry whose name is not [plain](is_plain_name) left out.
pub fn contained(fs: Arc<dyn FileSystem>) -> Arc<dyn FileSystem> {
    Arc::new(Contained(fs))
}

struct Contained(Arc<dyn FileSystem>);

fn keep<T>(items: Vec<T>, name: impl Fn(&T) -> &str) -> Vec<T> {
    let total = items.len();
    let kept: Vec<T> = items.into_iter().filter(|item| is_plain_name(name(item))).collect();
    if kept.len() < total {
        tracing::warn!("left out {} entries whose names are not file names", total - kept.len());
    }
    kept
}

fn found_is_plain(event: &SearchEvent) -> bool {
    match event {
        SearchEvent::Found(entry) => is_plain_name(&entry.name) && entry.path.segments().all(|segment| segment != ".."),
        _ => true,
    }
}

// Every method is forwarded, the defaulted ones too: a default here would hide what the server can do.
#[async_trait]
impl FileSystem for Contained {
    async fn list(&self, dir: &VfsPath) -> Result<Vec<Entry>, ProtocolError> {
        Ok(keep(self.0.list(dir).await?, |entry| &entry.name))
    }

    async fn read_dir(&self, dir: &VfsPath) -> Result<Vec<DirItem>, ProtocolError> {
        Ok(keep(self.0.read_dir(dir).await?, |item| &item.name))
    }

    async fn search(&self, query: SearchQuery, tx: SearchSender, cancel: Arc<AtomicBool>) {
        let (inner, mut results) = tokio::sync::mpsc::unbounded_channel();
        let forward = async {
            while let Some(event) = results.recv().await {
                if found_is_plain(&event) && tx.send(event).is_err() {
                    break;
                }
            }
        };
        tokio::join!(self.0.search(query, inner, cancel), forward);
    }

    async fn stat(&self, path: &VfsPath) -> Result<Metadata, ProtocolError> {
        self.0.stat(path).await
    }

    async fn create_dir(&self, path: &VfsPath) -> Result<(), ProtocolError> {
        self.0.create_dir(path).await
    }

    async fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<(), ProtocolError> {
        self.0.rename(from, to).await
    }

    async fn remove_file(&self, path: &VfsPath) -> Result<(), ProtocolError> {
        self.0.remove_file(path).await
    }

    async fn delete(&self, path: &VfsPath) -> Result<(), ProtocolError> {
        self.0.delete(path).await
    }

    async fn remove_dir(&self, path: &VfsPath) -> Result<(), ProtocolError> {
        self.0.remove_dir(path).await
    }

    async fn home(&self) -> Result<VfsPath, ProtocolError> {
        self.0.home().await
    }

    async fn open_read(&self, path: &VfsPath, offset: u64) -> Result<Reader, ProtocolError> {
        self.0.open_read(path, offset).await
    }

    async fn open_write(&self, path: &VfsPath, offset: u64) -> Result<Writer, ProtocolError> {
        self.0.open_write(path, offset).await
    }

    async fn open_write_sized(&self, path: &VfsPath, offset: u64, size: u64) -> Result<Writer, ProtocolError> {
        self.0.open_write_sized(path, offset, size).await
    }

    async fn connection_alive(&self) -> Option<bool> {
        self.0.connection_alive().await
    }

    fn can_open_shell(&self) -> bool {
        self.0.can_open_shell()
    }

    async fn open_shell(
        &self, term: &str, size: ShellSize, env: &[(&str, &str)],
    ) -> Result<ShellStream, ProtocolError> {
        self.0.open_shell(term, size, env).await
    }

    async fn open_command(&self, command: &str, term: &str, size: ShellSize) -> Result<ShellStream, ProtocolError> {
        self.0.open_command(command, term, size).await
    }

    fn can_forward(&self) -> bool {
        self.0.can_forward()
    }

    fn forwarder(&self) -> Option<Arc<dyn PortForwarder>> {
        self.0.forwarder()
    }

    fn transfer_limit(&self) -> Option<usize> {
        self.0.transfer_limit()
    }

    fn resume_backoff(&self) -> u64 {
        self.0.resume_backoff()
    }

    fn server_info(&self) -> Option<String> {
        self.0.server_info()
    }

    async fn set_modified(&self, path: &VfsPath, seconds: u64) -> Result<(), ProtocolError> {
        self.0.set_modified(path, seconds).await
    }

    fn can_set_modified(&self) -> bool {
        self.0.can_set_modified()
    }

    async fn set_permissions(&self, path: &VfsPath, mode: u32) -> Result<(), ProtocolError> {
        self.0.set_permissions(path, mode).await
    }

    fn can_set_permissions(&self) -> bool {
        self.0.can_set_permissions()
    }

    fn time_resolution(&self) -> u64 {
        self.0.time_resolution()
    }

    fn name_rules(&self) -> NameRules {
        self.0.name_rules()
    }

    async fn free_space(&self, dir: &VfsPath) -> Result<Option<u64>, ProtocolError> {
        self.0.free_space(dir).await
    }
}

#[cfg(test)]
mod tests;
