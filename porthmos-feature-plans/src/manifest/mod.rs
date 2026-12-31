//! The manifest repository: a change made here is one git commit, and the plan is read from a commit's files
//! alone, so a clone of that commit shows the same one. Nothing is pushed.
//!
//! These calls block on the local `git` and the file system.

use std::{
    fs,
    io::Write,
    num::NonZeroU16,
    path::Path,
    process::{Command, Stdio},
};

pub use porthmos_manifest::{App, Environment, Manifest, Tls};
use porthmos_manifest::{
    MAX_FILE_BYTES, load, open, save,
    toml_edit::{DocumentMut, Item, Table, value},
};

/// What one commit says should exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The full commit id.
    pub commit: String,
    pub manifest: Manifest,
}

/// Why it could not be done, for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The folder is not the top of a git repository.
    NotARepository,
    /// No branch is checked out, so a commit would be easy to lose.
    Detached,
    /// Manifest files have changes that are not committed; they are the person's to commit.
    Uncommitted,
    /// Some environment already routes this host.
    RouteExists,
    /// What git or the manifest's validation said.
    Other(String),
}

/// The most manifest files read from a commit; each directory is further bounded by [`load`].
const MAX_FILES: usize = 600;
const PATHS: [&str; 3] = ["project.toml", "env", "blueprints"];

/// The plan of the last commit.
pub fn read(repository: &Path) -> Result<Snapshot, Problem> {
    at(repository, "HEAD")
}

/// The plan of `revision`, from its committed files only: the checkout is not looked at.
pub fn at(repository: &Path, revision: &str) -> Result<Snapshot, Problem> {
    // git would otherwise answer for a repository further up.
    if !repository.join(".git").exists() {
        return Err(Problem::NotARepository);
    }
    let commit = git(repository, &["rev-parse", "--verify", "--end-of-options", &format!("{revision}^{{commit}}")])?;
    let commit = String::from_utf8_lossy(&commit).trim().to_string();
    let mut list = vec!["ls-tree", "-r", "-l", "-z", "--full-tree", &commit, "--"];
    list.extend(PATHS);
    let tree = git(repository, &list)?;
    let files = tempfile::tempdir().map_err(other)?;
    let entries = tree.split(|byte| *byte == 0).filter(|entry| !entry.is_empty());
    for (count, entry) in entries.enumerate() {
        let entry = std::str::from_utf8(entry).map_err(|_| refused("a file name is not UTF-8"))?;
        let (about, path) = entry.split_once('\t').ok_or_else(|| refused("unreadable git listing"))?;
        let parts: Vec<&str> = about.split_whitespace().collect();
        let [mode, _, object, size] = parts[..] else { return Err(refused("unreadable git listing")) };
        let name = match path.split_once('/') {
            None if path == "project.toml" => path,
            None => return Err(refused(&format!("{path} is not a directory"))),
            Some((_, name)) if name.contains('/') || !name.ends_with(".toml") => continue,
            Some((_, name)) => name,
        };
        // The name becomes part of a path here, and `\` or `:` would leave the directory on Windows.
        if !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)) {
            return Err(refused("a file has a name that is not allowed"));
        }
        if !matches!(mode, "100644" | "100755") {
            return Err(refused(&format!("{path} is not a regular file")));
        }
        if count >= MAX_FILES || size.parse::<usize>().map_or(true, |size| size > MAX_FILE_BYTES) {
            return Err(refused("the manifest is too large"));
        }
        let target = files.path().join(path);
        fs::create_dir_all(target.parent().unwrap_or(files.path())).map_err(other)?;
        let mut file = fs::File::create(target).map_err(other)?;
        file.write_all(&git(repository, &["cat-file", "blob", object])?).map_err(other)?;
    }
    let manifest = load(files.path()).map_err(invalid)?;
    Ok(Snapshot { commit, manifest })
}

/// Adds a route to `env/<environment>.toml` and commits that file alone. On an error the repository is as it was.
pub fn add_route(
    repository: &Path, environment: &str, host: &str, app: &str, port: NonZeroU16, tls: Tls,
) -> Result<Snapshot, Problem> {
    let before = read(repository)?;
    git(repository, &["symbolic-ref", "-q", "HEAD"]).map_err(|_| Problem::Detached)?;
    let mut status = vec!["status", "--porcelain", "--untracked-files=all", "--"];
    status.extend(PATHS);
    if !git(repository, &status)?.is_empty() {
        return Err(Problem::Uncommitted);
    }
    if before.manifest.environments.values().any(|environment| environment.routes.contains_key(host)) {
        return Err(Problem::RouteExists);
    }
    if !before.manifest.environments.contains_key(environment) {
        return Err(refused("no such environment"));
    }

    let file = format!("env/{environment}.toml");
    let target = repository.join(&file);
    let original = fs::read(&target).ok();
    // An environment has no file while it is empty.
    let mut document = if original.is_some() {
        open(repository, &file).map_err(invalid)?
    } else {
        fs::create_dir_all(repository.join("env")).map_err(other)?;
        DocumentMut::new()
    };
    let routes = document.entry("routes").or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    let mut route = Table::new();
    route["app"] = value(app);
    route["port"] = value(i64::from(port.get()));
    route["tls"] = value(match tls {
        Tls::Auto => "auto",
        Tls::Off => "off",
    });
    routes.as_table_like_mut().ok_or_else(|| refused("`routes` is not a table"))?.insert(host, Item::Table(route));
    save(repository, &file, &document).map_err(invalid)?;

    let message = format!("Add route {host} to {environment}");
    let committed = git(repository, &["add", "--", &file])
        .and_then(|_| git(repository, &["commit", "-q", "-m", &message, "--", &file]));
    if let Err(problem) = committed {
        // The file had no changes of the person's before this, so putting it back loses nothing.
        match original {
            Some(text) => fs::write(&target, text).map_err(other)?,
            None => fs::remove_file(&target).map_err(other)?,
        }
        git(repository, &["reset", "-q", "--", &file])?;
        return Err(problem);
    }
    read(repository)
}

fn git(repository: &Path, arguments: &[&str]) -> Result<Vec<u8>, Problem> {
    let mut command = Command::new("git");
    command
        .current_dir(repository)
        // Hooks and the file system monitor are programs a copied folder could bring with it; replaced objects
        // would make one commit read differently in two clones.
        .args(["--no-replace-objects", "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"])
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    // Set, these would point git at another repository than the folder chosen.
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        command.env_remove(name);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().map_err(|error| refused(&format!("could not run git: {error}")))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        // A refused commit may explain itself on either stream.
        let said = if output.stderr.is_empty() { output.stdout } else { output.stderr };
        Err(refused(String::from_utf8_lossy(&said).trim()))
    }
}

fn refused(text: &str) -> Problem {
    Problem::Other(text.to_string())
}

fn other(error: std::io::Error) -> Problem {
    Problem::Other(error.to_string())
}

fn invalid(errors: Vec<porthmos_error::Error>) -> Problem {
    Problem::Other(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests;
