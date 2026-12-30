//! The audit log keeps time, actor, action and outcome readable and seals each payload, so the hash chain is
//! checked without the key.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use porthmos_audit::{Actor, AuditLog, Entry, MAX_TEXT_CHARS, Record, Verdict, record_hash, seal, verify};
use porthmos_broker::{AuditSink, SinkError};
use porthmos_storage::{
    persist::{private_file_options, write_durable},
    seal::with_suffix,
};
use serde_json::{Value, json};

use super::{DataKey, LocalData, Protection};

const CONTEXT: &str = "audit";
const SEALED: &str = "sealed";
const NEW: &str = ".new";
const COMMIT: &str = ".migrating";
const DAMAGED_LINE: &str = "(a damaged line; kept encrypted beside this log)";

fn sealed_payload(key: &DataKey, payload: &Value) -> Result<Value> {
    let text = STANDARD.encode(key.seal(CONTEXT, &serde_json::to_vec(payload)?)?);
    let pieces: Vec<&str> =
        text.as_bytes().chunks(MAX_TEXT_CHARS).map(std::str::from_utf8).collect::<Result<_, _>>()?;
    Ok(json!({ SEALED: pieces }))
}

fn pieces(payload: &Value) -> Option<String> {
    payload.get(SEALED)?.as_array()?.iter().map(Value::as_str).collect()
}

fn open_payload(key: &DataKey, payload: &Value) -> Option<Value> {
    let bytes = STANDARD.decode(pieces(payload)?).ok()?;
    serde_json::from_slice(&key.open(CONTEXT, &bytes).ok()?).ok()
}

/// The one way Porthmos writes to the audit log.
#[derive(Clone)]
pub(crate) struct SealedAudit {
    log: AuditLog,
    data: LocalData,
}

impl SealedAudit {
    pub(crate) fn new(log: AuditLog, data: LocalData) -> Self {
        Self { log, data }
    }

    pub(crate) fn path(&self) -> &Path {
        self.log.path()
    }

    pub(crate) fn append(&self, mut entry: Entry) -> Result<(), SinkError> {
        if let Protection::Sealed(key) = self.data.get()
            && !entry.payload.is_null()
        {
            entry.payload = sealed_payload(&key, &entry.payload).map_err(|_| SinkError)?;
        }
        AuditSink::append(&self.log, entry)
    }
}

impl AuditSink for SealedAudit {
    fn append(&self, entry: Entry) -> Result<(), SinkError> {
        SealedAudit::append(self, entry)
    }
}

/// Opens what can be opened; the rest says that it is sealed.
pub(crate) fn unseal_records(records: &mut [Record], protection: &Protection) {
    for record in records {
        if pieces(&record.payload).is_none() {
            continue;
        }
        let opened = match protection {
            Protection::Sealed(key) => open_payload(key, &record.payload),
            Protection::Plain | Protection::Locked => None,
        };
        record.payload = opened.unwrap_or_else(|| json!({ "summary": crate::i18n::text("local_data.sealed_entry") }));
    }
}

/// The log and its rotated files, oldest first.
fn files(path: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> =
        (1..100).map(|number| with_suffix(path, &format!(".{number}"))).take_while(|file| file.exists()).collect();
    found.reverse();
    if path.exists() {
        found.push(path.to_path_buf());
    }
    found
}

pub(super) fn sealed(path: &Path) -> bool {
    const MARK: &[u8] = br#""payload":{"sealed":["#;
    files(path).iter().any(|file| fs::read(file).is_ok_and(|bytes| bytes.windows(MARK.len()).any(|at| at == MARK)))
}

fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.strip_suffix(b"\n").unwrap_or(bytes).split(|byte| *byte == b'\n').filter(|_| !bytes.is_empty())
}

fn record(line: &[u8]) -> Option<Record> {
    let text = std::str::from_utf8(line).ok()?;
    let record: Record = serde_json::from_str(text).ok()?;
    (record.to_line() == text && record_hash(&record) == record.hash).then_some(record)
}

fn holds_plain_text(record: &Record) -> bool {
    let marker = record.actor == Actor::System && ["rotate", "chain_break"].contains(&record.action.as_str());
    !marker && !record.payload.is_null() && pieces(&record.payload).is_none()
}

/// The new contents of one file. `hashes` maps the old hash of a rebuilt record to its new one, so a link
/// that held still holds and one that was broken stays broken.
fn rebuilt(key: &DataKey, bytes: &[u8], hashes: &mut HashMap<String, String>) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for line in lines(bytes) {
        let Some(old) = record(line) else {
            out.extend_from_slice(DAMAGED_LINE.as_bytes());
            out.push(b'\n');
            continue;
        };
        let prev = hashes.get(&old.prev).unwrap_or(&old.prev);
        if !holds_plain_text(&old) && *prev == old.prev {
            out.extend_from_slice(line);
        } else {
            let payload = if holds_plain_text(&old) {
                let sealed = sealed_payload(key, &old.payload)?;
                ensure!(open_payload(key, &sealed).as_ref() == Some(&old.payload), "a sealed entry did not open");
                sealed
            } else {
                old.payload.clone()
            };
            let entry = Entry::new(old.actor.clone(), old.action.clone(), old.outcome).with_payload(payload);
            let new = seal(entry, old.seq, old.time, prev)?;
            out.extend_from_slice(new.to_line().as_bytes());
            hashes.insert(old.hash, new.hash);
        }
        out.push(b'\n');
    }
    Ok(out)
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The same lock the log takes for an append.
fn lock(path: &Path) -> Result<fs::File> {
    let lock = with_suffix(path, ".lock");
    let held = private_file_options(0o600).truncate(false).open(&lock)?;
    held.lock().with_context(|| format!("couldn't lock {}", lock.display()))?;
    Ok(held)
}

// Past the commit marker every new file is complete, so the renames are finished; before it, none is used.
fn finish(path: &Path) -> Result<()> {
    let commit = with_suffix(path, COMMIT);
    let committed = commit.exists();
    for number in 0..100 {
        let file = match number {
            0 => path.to_path_buf(),
            _ => with_suffix(path, &format!(".{number}")),
        };
        let new = with_suffix(&file, NEW);
        if !committed {
            remove_if_there(&new)?;
        } else if new.exists() {
            fs::rename(&new, &file)?;
        }
    }
    remove_if_there(&commit)?;
    Ok(())
}

/// Finishes or drops a rewrite that was cut short. Needs no key.
pub(crate) fn recover(path: &Path) -> Result<()> {
    if !path.parent().is_some_and(Path::is_dir) {
        return Ok(());
    }
    let _held = lock(path)?;
    finish(path)
}

/// Seals the payloads an earlier version, or a time without the key, left plain. The plain files are replaced
/// only when every new one is on disk and reads back.
pub(crate) fn encrypt(path: &Path, key: &DataKey) -> Result<()> {
    if files(path).is_empty() {
        return Ok(());
    }
    let _held = lock(path)?;
    finish(path)?;
    let mut hashes = HashMap::new();
    let mut changed = Vec::new();
    for file in files(path) {
        let bytes = fs::read(&file).with_context(|| format!("couldn't read {}", file.display()))?;
        let new = rebuilt(key, &bytes, &mut hashes)?;
        if new != bytes && new.strip_suffix(b"\n") != Some(&bytes[..]) {
            changed.push((file, new));
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    for (file, new) in &changed {
        // a damaged file is also kept whole
        if matches!(verify(file)?, Verdict::Broken { .. }) || lines(&fs::read(file)?).any(|line| record(line).is_none())
        {
            let copy = with_suffix(file, ".damaged");
            fs::copy(file, &copy)?;
            key.encrypt_copy(&copy)?;
        }
        let temporary = with_suffix(file, NEW);
        write_durable(&temporary, new, 0o600)?;
        ensure!(fs::read(&temporary)? == *new, "{} did not read back", temporary.display());
    }
    write_durable(&with_suffix(path, COMMIT), b"", 0o600)?;
    finish(path)
}

#[cfg(test)]
mod tests;
