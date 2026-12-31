use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use anyhow::Result;
use chrono::{DateTime, Utc};
use porthmos_agent::ReleasedText;
use porthmos_monitor::hides_or_reorders_text;
use porthmos_provider::{Block, Message, Role};
use porthmos_storage::seal::{DataKey, Protection, with_suffix};
use serde::{Deserialize, Serialize};

use crate::persist::write_atomic;

pub const MAX_PER_CONNECTION: usize = 50;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TITLE_CHARS: usize = 80;
const VERSION: u32 = 1;
const EXTENSION: &str = "json";
const SEALED_EXTENSION: &str = "enc";
// The engine writes while the files of an earlier version are being sealed.
static CHANGES: Mutex<()> = Mutex::new(());

fn changes() -> MutexGuard<'static, ()> {
    CHANGES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The conversations folder and how its files are protected.
pub struct Store<'a> {
    dir: &'a Path,
    protection: Protection,
}

impl<'a> Store<'a> {
    pub fn new(dir: &'a Path, protection: Protection) -> Self {
        Self { dir, protection }
    }
}

impl<'a, P: AsRef<Path> + ?Sized> From<&'a P> for Store<'a> {
    fn from(dir: &'a P) -> Self {
        Self::new(dir.as_ref(), Protection::Plain)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Destination {
    pub provider: String,
    pub address: Option<String>,
    pub local: bool,
    pub remote_model: bool,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Saved {
    version: u32,
    pub connection: String,
    pub updated: DateTime<Utc>,
    pub destination: Destination,
    pub messages: Vec<Message>,
    // A name the owner gave; otherwise the title comes from the first message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remembered: Vec<String>,
}

impl Saved {
    pub fn new(connection: &str, updated: DateTime<Utc>, destination: Destination, messages: Vec<Message>) -> Self {
        Self {
            version: VERSION,
            connection: connection.to_string(),
            updated,
            destination,
            messages,
            title: None,
            remembered: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationInfo {
    pub id: String,
    pub title: String,
    pub updated: DateTime<Utc>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum SavedStep {
    User(String),
    Answer(String),
    Tool { id: String, name: String, arguments: serde_json::Value, output: Option<ReleasedText>, failed: bool },
}

impl std::fmt::Debug for SavedStep {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::User(_) => formatter.write_str("User(..)"),
            Self::Answer(_) => formatter.write_str("Answer(..)"),
            Self::Tool { id, name, failed, .. } => formatter
                .debug_struct("Tool")
                .field("id", id)
                .field("name", name)
                .field("failed", failed)
                .finish_non_exhaustive(),
        }
    }
}

pub fn steps(messages: &[Message]) -> Vec<SavedStep> {
    let mut steps: Vec<SavedStep> = Vec::new();
    for message in messages {
        for block in &message.content {
            match block {
                Block::Text(text) if message.role == Role::User => steps.push(SavedStep::User(text.clone())),
                Block::Text(text) => steps.push(SavedStep::Answer(text.clone())),
                Block::ToolUse { id, name, arguments } => steps.push(SavedStep::Tool {
                    id: id.clone(),
                    name: name.clone(),
                    arguments: arguments.clone(),
                    output: None,
                    failed: false,
                }),
                Block::ToolResult { id, text, is_error } => {
                    let wanted = steps.iter_mut().rev().find_map(|step| match step {
                        SavedStep::Tool { id: known, output, failed, .. } if known == id => Some((output, failed)),
                        _ => None,
                    });
                    if let Some((output, failed)) = wanted {
                        *output = Some(ReleasedText::new(text));
                        *failed = *is_error;
                    }
                }
                Block::Opaque { .. } => {}
            }
        }
    }
    steps
}

fn title(messages: &[Message]) -> String {
    let first = steps(messages).into_iter().find_map(|step| match step {
        SavedStep::User(text) => Some(text),
        _ => None,
    });
    let line = first.unwrap_or_default();
    let line = line.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim();
    line.chars()
        .filter(|character| !character.is_control() && !hides_or_reorders_text(*character))
        .take(MAX_TITLE_CHARS)
        .collect()
}

fn file(dir: &Path, id: &str) -> Option<PathBuf> {
    let safe = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit() || byte == b'-');
    safe.then(|| dir.join(id).with_extension(EXTENSION))
}

fn sealed_file(plain: &Path) -> PathBuf {
    plain.with_extension(SEALED_EXTENSION)
}

fn context(plain: &Path) -> String {
    format!("conversation:{}", plain.file_stem().unwrap_or_default().to_string_lossy())
}

fn small_file(path: &Path) -> Option<Vec<u8>> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    fs::read(path).ok()
}

fn parse(bytes: &[u8]) -> Option<Saved> {
    let saved: Saved = serde_json::from_slice(bytes).ok()?;
    (saved.version == VERSION).then_some(saved)
}

fn read_sealed(key: &DataKey, plain: &Path) -> Option<Saved> {
    parse(&key.open(&context(plain), &small_file(&sealed_file(plain))?).ok()?)
}

/// The newer of the plain and the sealed file, when there are both.
fn read(store: &Store, path: &Path) -> Option<Saved> {
    let plain = small_file(path).and_then(|bytes| parse(&bytes));
    let sealed = match &store.protection {
        Protection::Sealed(key) => read_sealed(key, path),
        Protection::Plain | Protection::Locked => None,
    };
    match (plain, sealed) {
        (Some(plain), Some(sealed)) => Some(if plain.updated > sealed.updated { plain } else { sealed }),
        (plain, sealed) => plain.or(sealed),
    }
}

fn ids(dir: &Path) -> BTreeSet<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return BTreeSet::new();
    };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let id = path.file_stem()?.to_str()?.to_string();
            let plain = file(dir, &id)?;
            (path == plain || path == sealed_file(&plain)).then_some(id)
        })
        .collect()
}

fn all(store: &Store) -> Vec<(String, Saved)> {
    ids(store.dir).into_iter().filter_map(|id| Some((id.clone(), read(store, &file(store.dir, &id)?)?))).collect()
}

pub fn list<'a>(store: impl Into<Store<'a>>, connection: &str) -> Vec<ConversationInfo> {
    listed(&store.into(), connection)
}

fn listed(store: &Store, connection: &str) -> Vec<ConversationInfo> {
    let mut found: Vec<ConversationInfo> = all(store)
        .into_iter()
        .filter(|(_, saved)| saved.connection == connection)
        .map(|(id, saved)| ConversationInfo {
            id,
            title: saved.title.clone().unwrap_or_else(|| title(&saved.messages)),
            updated: saved.updated,
        })
        .collect();
    found.sort_by(|left, right| (right.updated, &right.id).cmp(&(left.updated, &left.id)));
    found
}

pub fn load<'a>(store: impl Into<Store<'a>>, connection: &str, id: &str) -> Option<Saved> {
    loaded(&store.into(), connection, id)
}

fn loaded(store: &Store, connection: &str, id: &str) -> Option<Saved> {
    read(store, &file(store.dir, id)?).filter(|saved| saved.connection == connection)
}

fn write(store: &Store, path: &Path, saved: &Saved) -> Result<()> {
    let bytes = serde_json::to_vec(saved)?;
    match &store.protection {
        Protection::Sealed(key) => {
            key.write(&sealed_file(path), &context(path), &bytes)?;
            remove_if_there(path)
        }
        Protection::Plain => write_atomic(path, &bytes, 0o600),
        // only a file that is plain already is changed; anything new stays in memory
        Protection::Locked if path.exists() => write_atomic(path, &bytes, 0o600),
        Protection::Locked => Ok(()),
    }
}

fn remove_if_there(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

pub fn save<'a>(store: impl Into<Store<'a>>, id: &str, saved: &Saved) -> Result<()> {
    let store = store.into();
    let _changes = changes();
    let path = file(store.dir, id).ok_or_else(|| anyhow::anyhow!("not a conversation id"))?;
    // Carrying a chat on must not lose the name it was given.
    let kept = saved.title.is_none().then(|| read(&store, &path).and_then(|old| old.title)).flatten();
    match kept {
        Some(title) => write(&store, &path, &Saved { title: Some(title), ..saved.clone() })?,
        None => write(&store, &path, saved)?,
    }
    for old in listed(&store, &saved.connection).into_iter().skip(MAX_PER_CONNECTION) {
        remove(&store, &saved.connection, &old.id)?;
    }
    Ok(())
}

fn remove(store: &Store, connection: &str, id: &str) -> Result<()> {
    if loaded(store, connection, id).is_some()
        && let Some(path) = file(store.dir, id)
    {
        remove_if_there(&path)?;
        // a sealed file this key cannot open is not this conversation to remove
        if let Protection::Sealed(key) = &store.protection
            && read_sealed(key, &path).is_some()
        {
            remove_if_there(&sealed_file(&path))?;
        }
    }
    Ok(())
}

pub fn delete<'a>(store: impl Into<Store<'a>>, connection: &str, id: &str) -> Result<()> {
    let _changes = changes();
    remove(&store.into(), connection, id)
}

pub fn rename<'a>(store: impl Into<Store<'a>>, old: &str, new: &str) -> Result<()> {
    let store = store.into();
    let _changes = changes();
    for (id, mut saved) in all(&store).into_iter().filter(|(_, saved)| saved.connection == old) {
        saved.connection = new.to_string();
        if let Some(path) = file(store.dir, &id) {
            write(&store, &path, &saved)?;
        }
    }
    Ok(())
}

pub fn set_title<'a>(store: impl Into<Store<'a>>, connection: &str, id: &str, name: &str) -> Result<()> {
    let store = store.into();
    let _changes = changes();
    let name: String = name
        .chars()
        .filter(|character| !character.is_control() && !hides_or_reorders_text(*character))
        .take(MAX_TITLE_CHARS)
        .collect();
    let name = name.trim();
    if let (Some(mut saved), Some(path)) = (loaded(&store, connection, id), file(store.dir, id)) {
        saved.title = (!name.is_empty()).then(|| name.to_string());
        write(&store, &path, &saved)?;
    }
    Ok(())
}

pub fn forget<'a>(store: impl Into<Store<'a>>, connection: &str) -> Result<()> {
    let store = store.into();
    let _changes = changes();
    for info in listed(&store, connection) {
        remove(&store, connection, &info.id)?;
    }
    Ok(())
}

fn encrypt_one(key: &DataKey, path: &Path) -> Result<()> {
    let _changes = changes();
    key.encrypt_copy(&with_suffix(path, ".tmp"))?;
    let Some(bytes) = small_file(path) else {
        anyhow::ensure!(!path.exists(), "{} is too large or unreadable", path.display());
        return Ok(());
    };
    let Some(plain) = parse(&bytes) else {
        return key.encrypt_copy(path);
    };
    let sealed = sealed_file(path);
    let newer = match key.read(&sealed, &context(path))? {
        Some(found) => parse(&found).is_none_or(|found| plain.updated > found.updated),
        None => true,
    };
    if newer {
        // the bytes as they are, so nothing this version does not know is lost
        key.write(&sealed, &context(path), &bytes)?;
    }
    remove_if_there(path)
}

/// Seals every plain file of the folder. Returns what could not be, which is left as it was.
pub(crate) fn encrypt_all(dir: &Path, key: &DataKey) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let plain: BTreeSet<PathBuf> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            let name = name.strip_suffix(".tmp").unwrap_or(name);
            let id = name.strip_suffix(".json")?;
            file(dir, id)
        })
        .collect();
    plain.iter().filter_map(|path| encrypt_one(key, path).err()).map(|error| format!("{error:#}")).collect()
}

/// Sets aside the sealed files this key cannot open, under a name nothing reads or replaces.
pub(crate) fn set_unreadable_aside(dir: &Path, key: &DataKey) -> Result<()> {
    let _changes = changes();
    for id in ids(dir) {
        if let Some(path) = file(dir, &id)
            && sealed_file(&path).exists()
            && read_sealed(key, &path).is_none()
        {
            crate::local_data::set_aside(&sealed_file(&path))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
