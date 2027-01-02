use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use ssh_key::PrivateKey;
use zeroize::Zeroizing;

use crate::{GeneratedKey, NameProblem, PublicInfo, describe, name_problem, parse_public};

const MAX_KEY_FILE_BYTES: u64 = 64 * 1024;
const MAX_LISTED: usize = 200;
const PUBLIC_EXTENSION: &str = "pub";

/// What is known about the private half of a key on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateState {
    /// There is no private key file next to the public one.
    Missing,
    /// The private key has no passphrase.
    Plain,
    /// The private key is protected by a passphrase.
    Encrypted,
    /// The file is there but is not a readable OpenSSH private key.
    OtherFormat,
}

/// A key pair found by [`scan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalKey {
    /// The file name without `.pub`.
    pub name: String,
    /// Where the private key is, or would be.
    pub private_path: PathBuf,
    /// The public key as one line.
    pub public_line: String,
    /// Type, fingerprint and comment of the public key.
    pub info: PublicInfo,
    /// The state of the private key file.
    pub private: PrivateState,
}

/// Why a key pair was not saved.
#[derive(Debug)]
#[non_exhaustive]
pub enum SaveError {
    /// The file name is not allowed.
    Name(NameProblem),
    /// A file of that name is already there; nothing is overwritten.
    Exists(PathBuf),
    /// Creating or writing a file failed.
    Io(io::Error),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Name(problem) => write!(formatter, "invalid key file name: {problem:?}"),
            SaveError::Exists(path) => write!(formatter, "{} already exists", path.display()),
            SaveError::Io(err) => write!(formatter, "{err}"),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SaveError::Io(err) => Some(err),
            SaveError::Name(_) | SaveError::Exists(_) => None,
        }
    }
}

impl From<io::Error> for SaveError {
    fn from(err: io::Error) -> Self {
        SaveError::Io(err)
    }
}

fn read_capped(path: &Path) -> Option<Zeroizing<Vec<u8>>> {
    let file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(MAX_KEY_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_KEY_FILE_BYTES).then_some(bytes)
}

fn private_state(path: &Path) -> PrivateState {
    if !path.exists() {
        return PrivateState::Missing;
    }
    let Some(bytes) = read_capped(path) else {
        return PrivateState::OtherFormat;
    };
    match PrivateKey::from_openssh(&bytes[..]) {
        Ok(key) if key.is_encrypted() => PrivateState::Encrypted,
        Ok(_) => PrivateState::Plain,
        Err(_) => PrivateState::OtherFormat,
    }
}

/// The key pairs in a folder, one for each `.pub` file with a readable key, sorted by name.
///
/// At most 200 are returned. A folder or file that cannot be read is left out without an error.
pub fn scan(directory: &Path) -> Vec<LocalKey> {
    let Ok(read) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut found: Vec<LocalKey> = read
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == PUBLIC_EXTENSION))
        .filter_map(|public_path| {
            let name = public_path.file_stem()?.to_str()?.to_string();
            let text = String::from_utf8(read_capped(&public_path)?.to_vec()).ok()?;
            let line = text.lines().next()?.trim().to_string();
            let key = parse_public(&line).ok()?;
            let private_path = public_path.with_extension("");
            Some(LocalKey {
                name,
                private: private_state(&private_path),
                private_path,
                public_line: key.to_openssh().ok()?,
                info: describe(&key),
            })
        })
        .collect();
    found.sort_by(|left, right| left.name.cmp(&right.name));
    found.truncate(MAX_LISTED);
    found
}

fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn create_public(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
    options.open(path)
}

fn make_directory(directory: &Path) -> io::Result<()> {
    if directory.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)
}

/// Saves a generated key pair as `name` and `name.pub`. See [`save_pair`] for file modes and errors.
pub fn save(directory: &Path, name: &str, key: &GeneratedKey) -> Result<PathBuf, SaveError> {
    save_pair(directory, name, &key.private_openssh, &key.public_line)
}

/// Writes a private key to `directory/name` and its public line to `directory/name.pub`, and returns the private key's path.
///
/// Existing files are never overwritten. On Unix the private key is created with mode `0600` and the public key with `0644`, and a missing `directory` is created with `0700` (the umask can only tighten these). The mode of a folder that already exists is left alone. On Windows the files inherit the folder's permissions.
///
/// # Errors
///
/// [`SaveError::Name`] for a name [`name_problem`] rejects, [`SaveError::Exists`] when either file is there, [`SaveError::Io`] when writing fails, in which case the files are removed again.
pub fn save_pair(directory: &Path, name: &str, private_text: &str, public_line: &str) -> Result<PathBuf, SaveError> {
    if let Some(problem) = name_problem(name) {
        return Err(SaveError::Name(problem));
    }
    make_directory(directory)?;
    let private_path = directory.join(name);
    let public_path = directory.join(format!("{name}.{PUBLIC_EXTENSION}"));
    for path in [&private_path, &public_path] {
        if path.symlink_metadata().is_ok() {
            return Err(SaveError::Exists(path.clone()));
        }
    }
    write_new_pair(&private_path, &public_path, private_text, public_line)?;
    Ok(private_path)
}

/// Creates both files. On failure it removes only the ones it created, never one that was already there.
fn write_new_pair(
    private_path: &Path, public_path: &Path, private_text: &str, public_line: &str,
) -> Result<(), SaveError> {
    let mut private = create_private(private_path).map_err(|err| exists_or(err, private_path))?;
    let written =
        private.write_all(private_text.as_bytes()).and_then(|()| private.sync_all()).map_err(SaveError::Io).and_then(
            |()| {
                let mut public = create_public(public_path).map_err(|err| exists_or(err, public_path))?;
                let line = public.write_all(public_line.as_bytes()).and_then(|()| public.write_all(b"\n"));
                line.map_err(|err| {
                    let _ = fs::remove_file(public_path);
                    SaveError::Io(err)
                })
            },
        );
    if written.is_err() {
        let _ = fs::remove_file(private_path);
    }
    written
}

fn exists_or(err: io::Error, path: &Path) -> SaveError {
    if err.kind() == io::ErrorKind::AlreadyExists { SaveError::Exists(path.to_path_buf()) } else { SaveError::Io(err) }
}

#[cfg(test)]
mod tests;
