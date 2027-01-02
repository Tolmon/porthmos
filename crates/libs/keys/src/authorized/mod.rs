use ssh_key::PublicKey;

use crate::{KeyError, describe, parse_public};

/// One key line of an `authorized_keys` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The options in front of the key, as written; empty when there are none.
    pub options: String,
    /// The key type, such as `ssh-ed25519`.
    pub algorithm: String,
    /// The SHA-256 fingerprint, as `SHA256:...`.
    pub fingerprint: String,
    /// The comment after the key; may be empty.
    pub comment: String,
}

fn tokens(line: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let (mut start, mut quoted, mut escaped) = (None, false, false);
    for (index, character) in line.char_indices() {
        if character.is_whitespace() && !quoted {
            if let Some(from) = start.take() {
                found.push(&line[from..index]);
            }
            continue;
        }
        start.get_or_insert(index);
        match character {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            _ => {}
        }
    }
    if let Some(from) = start {
        found.push(&line[from..]);
    }
    found
}

fn read_line(line: &str) -> Option<(String, PublicKey)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let words = tokens(line);
    (0..words.len().min(MAX_OPTION_WORDS)).find_map(|index| {
        let key = parse_public(&words[index..].join(" ")).ok()?;
        Some((words[..index].join(" "), key))
    })
}

const MAX_OPTION_WORDS: usize = 16;

/// The keys in the text of an `authorized_keys` file. Comments, blank lines and lines without a readable key are skipped.
pub fn entries(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(read_line)
        .map(|(options, key)| {
            let info = describe(&key);
            Entry { options, algorithm: info.algorithm, fingerprint: info.fingerprint, comment: info.comment }
        })
        .collect()
}

/// Appends a public key to the text of an `authorized_keys` file, keeping what is there.
///
/// Returns `None` when the key is already listed, whatever its options or comment.
///
/// # Errors
///
/// Fails when `public_line` is not a single OpenSSH public key line.
pub fn add(text: &str, public_line: &str) -> Result<Option<String>, KeyError> {
    let key = parse_public(public_line)?;
    if text.lines().filter_map(read_line).any(|(_, existing)| existing.key_data() == key.key_data()) {
        return Ok(None);
    }
    let mut next = text.to_string();
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    next.push_str(&key.to_openssh()?);
    next.push('\n');
    Ok(Some(next))
}

/// Drops every line holding the key with this SHA-256 fingerprint. Returns the new text and how many lines went; all other lines are kept byte for byte.
pub fn remove(text: &str, fingerprint: &str) -> (String, usize) {
    let mut kept = String::new();
    let mut removed = 0;
    for line in text.split_inclusive('\n') {
        let matches = read_line(line).is_some_and(|(_, key)| describe(&key).fingerprint == fingerprint);
        if matches {
            removed += 1;
        } else {
            kept.push_str(line);
        }
    }
    (kept, removed)
}

#[cfg(test)]
mod tests;
