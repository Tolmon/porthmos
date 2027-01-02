use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tokio::sync::mpsc;

use crate::{Entry, FileSystem, VfsPath};

/// The default depth limit of a search.
pub const MAX_SEARCH_DEPTH: usize = 16;
/// The default result limit of a search.
pub const MAX_SEARCH_RESULTS: usize = 1000;

/// What to search for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    /// The folder to search under.
    pub root: VfsPath,
    /// A file name pattern with `*` and `?`, ignoring case.
    pub pattern: String,
    /// How many folders deep to go.
    pub max_depth: usize,
    /// Stop after this many matches.
    pub max_results: usize,
}

impl SearchQuery {
    /// A query with the default limits.
    pub fn new(root: VfsPath, pattern: String) -> Self {
        Self { root, pattern, max_depth: MAX_SEARCH_DEPTH, max_results: MAX_SEARCH_RESULTS }
    }
}

/// What a running search reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchEvent {
    /// A match.
    Found(Entry),
    /// The search finished.
    Done {
        /// The result limit was reached, so there may be more.
        truncated: bool,
        /// How many folders could not be read.
        unreadable: usize,
    },
    /// The search could not run.
    Failed(String),
}

/// Where a search sends its events.
pub type SearchSender = mpsc::UnboundedSender<SearchEvent>;

/// A compiled `*` and `?` pattern that ignores case.
pub struct Glob {
    pattern: Vec<char>,
}

impl Glob {
    /// Compiles `pattern`.
    pub fn new(pattern: &str) -> Self {
        Self { pattern: pattern.to_lowercase().chars().collect() }
    }

    /// Whether the whole of `name` matches.
    pub fn matches(&self, name: &str) -> bool {
        if name.is_ascii() {
            let bytes = name.as_bytes();
            match_from(&self.pattern, bytes.len(), |index| char::from(bytes[index].to_ascii_lowercase()))
        } else {
            let lowered: Vec<char> = name.to_lowercase().chars().collect();
            match_from(&self.pattern, lowered.len(), |index| lowered[index])
        }
    }
}

/// Whether `name` matches `pattern`; see [`Glob`].
pub fn glob_match(pattern: &str, name: &str) -> bool {
    Glob::new(pattern).matches(name)
}

fn match_from(pattern: &[char], length: usize, name_at: impl Fn(usize) -> char) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;

    while n < length {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name_at(n)) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, n));
        } else {
            return false;
        }
    }

    while pattern.get(p) == Some(&'*') {
        p += 1;
    }

    p == pattern.len()
}

/// Searches by walking with [`read_dir`](FileSystem::read_dir); the default for [`FileSystem::search`].
pub async fn walk_search<F: FileSystem + ?Sized>(
    fs: &F, query: SearchQuery, tx: SearchSender, cancel: Arc<AtomicBool>,
) {
    let SearchQuery { root, pattern, max_depth, max_results } = query;
    let glob = Glob::new(&pattern);
    let mut found = 0usize;
    let mut truncated = false;
    let mut stack: Vec<(VfsPath, usize)> = vec![(root, 0)];
    let mut is_root = true;
    let mut unreadable = 0usize;

    while let Some((dir, depth)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if depth > max_depth {
            continue;
        }

        let items = match fs.read_dir(&dir).await {
            Ok(items) => items,
            Err(err) => {
                if is_root {
                    let _ = tx.send(SearchEvent::Failed(err.to_string()));
                    return;
                }
                unreadable += 1;
                continue;
            }
        };
        is_root = false;

        for item in items {
            if cancel.load(Ordering::Relaxed) {
                return;
            }

            if found >= max_results {
                truncated = true;
                break;
            }

            if glob.matches(&item.name) {
                let _ = tx.send(SearchEvent::Found(item.clone()));
                found += 1;
            }

            if item.is_dir() {
                stack.push((item.path, depth + 1));
            }
        }

        if found >= max_results {
            truncated = true;
            break;
        }
    }

    let _ = tx.send(SearchEvent::Done { truncated, unreadable });
}

#[cfg(test)]
mod tests;
