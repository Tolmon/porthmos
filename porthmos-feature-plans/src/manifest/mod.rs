//! The manifest repository: a change made here is one git commit, and the plan is read from a commit's files
//! alone, so a clone of that commit shows the same one. Nothing is pushed.
//!
//! These calls block on the local `git` and the file system.

use std::{
    fs,
    io::{ErrorKind, Write},
    num::NonZeroU16,
    ops::Range,
    path::Path,
    process::{Command, Output, Stdio},
};

pub use porthmos_manifest::{App, Environment, Manifest, Port, Tls};
use porthmos_manifest::{
    MAX_FILE_BYTES, load, save,
    toml_edit::{Array, Document, DocumentMut, Item, Key, Table, Value, value},
};
use tempfile::TempDir;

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
    /// Another commit was made since the change was shown.
    Moved,
    /// Some environment already routes this host.
    RouteExists,
    /// The environment already has an app of this name.
    AppExists,
    /// The app cannot go while these hosts are routed to it.
    HasRoutes(Vec<String>),
    /// The image is already this one.
    Unchanged,
    /// A host port the Node does not give an app: below 1024, or the proxy's 2019.
    ReservedPort(u16),
    /// The file has Windows line endings in git, and writing it would rewrite every line.
    LineEndings,
    /// The entry shares its lines with others, so removing it could take more than it.
    ByHand,
    /// What git or the manifest's validation said.
    Other(String),
}

/// One change to one environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    AddRoute {
        environment: String,
        host: String,
        app: String,
        port: NonZeroU16,
        tls: Tls,
    },
    RemoveRoute {
        environment: String,
        host: String,
    },
    /// Image and ports only: environment values and secret files are written by hand.
    AddApp {
        environment: String,
        app: String,
        image: String,
        hosts: Vec<String>,
        ports: Vec<Port>,
    },
    ChangeImage {
        environment: String,
        app: String,
        image: String,
    },
    RemoveApp {
        environment: String,
        app: String,
    },
}

impl Change {
    pub fn environment(&self) -> &str {
        match self {
            Change::AddRoute { environment, .. }
            | Change::RemoveRoute { environment, .. }
            | Change::AddApp { environment, .. }
            | Change::ChangeImage { environment, .. }
            | Change::RemoveApp { environment, .. } => environment,
        }
    }

    fn message(&self) -> String {
        match self {
            Change::AddRoute { environment, host, .. } => format!("Add route {host} to {environment}"),
            Change::RemoveRoute { environment, host } => format!("Remove route {host} from {environment}"),
            Change::AddApp { environment, app, .. } => format!("Add app {app} to {environment}"),
            Change::ChangeImage { environment, app, image } => {
                format!("Set image of {app} in {environment} to {image}")
            }
            Change::RemoveApp { environment, app } => format!("Remove app {app} from {environment}"),
        }
    }
}

/// The most ports the Node gives one app.
const MAX_PORTS: usize = 16;

/// `8080, 9000:80` as ports; `None` when a part is not one. Nothing is no port.
pub fn ports(text: &str) -> Option<Vec<Port>> {
    let number = |text: &str| text.parse::<NonZeroU16>().ok();
    let parts = text.split(|c: char| c == ',' || c.is_whitespace()).filter(|part| !part.is_empty());
    let ports: Option<Vec<Port>> = parts
        .map(|part| {
            let (host, container) = part.split_once(':').unwrap_or((part, part));
            Some(Port { host: number(host)?, container: number(container)? })
        })
        .collect();
    ports.filter(|ports| ports.len() <= MAX_PORTS)
}

/// A change that was worked out and not yet made: what the person is shown before it is committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub change: Change,
    /// The file it changes, from the top of the repository.
    pub file: String,
    /// The commit message.
    pub message: String,
    /// The servers the app runs on, by the manifest's names; empty for a route.
    pub hosts: Vec<String>,
    /// The changed lines of the file, as `git diff` writes them.
    pub diff: String,
    /// The commit it was worked out from, and the file's new text.
    commit: String,
    after: String,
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
    let (commit, files) = committed(repository, revision)?;
    let manifest = load(files.path()).map_err(invalid)?;
    Ok(Snapshot { commit, manifest })
}

/// The full id of `revision` and a temporary directory with its manifest files.
fn committed(repository: &Path, revision: &str) -> Result<(String, TempDir), Problem> {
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
    Ok((commit, files))
}

/// Works out `change` and checks that the manifest stays valid with it. Nothing in the repository is written.
pub fn prepare(repository: &Path, change: Change) -> Result<Draft, Problem> {
    let (commit, files) = committed(repository, "HEAD")?;
    let before = load(files.path()).map_err(invalid)?;
    let environment = change.environment().to_string();
    let hosts = check(&before, &change)?;
    let file = format!("env/{environment}.toml");
    let original = fs::read_to_string(files.path().join(&file)).ok();
    if original.as_deref().is_some_and(|text| text.contains('\r')) {
        return Err(Problem::LineEndings);
    }
    unchanged(repository, &file, original.as_deref())?;

    let text = original.clone().unwrap_or_default();
    let document = edited(&text, &change)?;
    // An environment has no file while it is empty.
    fs::create_dir_all(files.path().join("env")).map_err(other)?;
    let after = save(files.path(), &file, &document).map_err(invalid)?;
    if let Some(expected) = removed(&before, &change)
        && expected != after
    {
        return Err(Problem::ByHand);
    }
    let after = fs::read_to_string(files.path().join(&file)).map_err(other)?;
    let diff = diff(files.path(), &text, &after)?;
    let message = change.message();
    Ok(Draft { change, file, message, hosts, diff, commit, after })
}

/// Refuses what the manifest alone shows cannot be done, and says which servers an app change reaches.
fn check(manifest: &Manifest, change: &Change) -> Result<Vec<String>, Problem> {
    let environment = manifest.environments.get(change.environment()).ok_or_else(|| refused("no such environment"))?;
    let app = |name: &str| environment.apps.get(name).ok_or_else(|| refused("no such app"));
    match change {
        Change::AddRoute { host, .. } => {
            if manifest.environments.values().any(|environment| environment.routes.contains_key(host)) {
                return Err(Problem::RouteExists);
            }
        }
        Change::RemoveRoute { .. } => {}
        Change::AddApp { app, hosts, ports, .. } => {
            if environment.apps.contains_key(app) {
                return Err(Problem::AppExists);
            }
            if let Some(port) = ports.iter().map(|port| port.host.get()).find(|port| *port < 1024 || *port == 2019) {
                return Err(Problem::ReservedPort(port));
            }
            return Ok(hosts.clone());
        }
        Change::ChangeImage { app: name, image, .. } => {
            let found = app(name)?;
            if found.image == *image {
                return Err(Problem::Unchanged);
            }
            return Ok(found.hosts.clone());
        }
        Change::RemoveApp { app: name, .. } => {
            let routed = environment.routes.iter().filter(|(_, route)| route.app == *name);
            let routed: Vec<String> = routed.map(|(host, _)| host.clone()).collect();
            if !routed.is_empty() {
                return Err(Problem::HasRoutes(routed));
            }
            return Ok(app(name)?.hosts.clone());
        }
    }
    Ok(Vec::new())
}

/// Writes the draft's file and commits that file alone. On an error the repository is as it was.
pub fn commit(repository: &Path, draft: &Draft) -> Result<Snapshot, Problem> {
    let (head, files) = committed(repository, "HEAD")?;
    if head != draft.commit {
        return Err(Problem::Moved);
    }
    let file = draft.file.as_str();
    let committed = fs::read_to_string(files.path().join(file)).ok();
    unchanged(repository, file, committed.as_deref())?;
    let target = repository.join(file);
    let original = fs::read(&target).ok();
    fs::create_dir_all(repository.join("env")).map_err(other)?;
    let document = draft.after.parse::<DocumentMut>().map_err(|_| refused("not valid TOML"))?;
    save(repository, file, &document).map_err(invalid)?;

    let done = git(repository, &["add", "--", file])
        .and_then(|_| git(repository, &["commit", "-q", "-m", &draft.message, "--", file]));
    if let Err(problem) = done {
        // The file had no changes of the person's before this, so putting it back loses nothing.
        match original {
            Some(text) => fs::write(&target, text).map_err(other)?,
            None => fs::remove_file(&target).map_err(other)?,
        }
        git(repository, &["reset", "-q", "--", file])?;
        return Err(problem);
    }
    read(repository)
}

/// Refuses unless a branch is checked out and the manifest files are as committed.
fn unchanged(repository: &Path, file: &str, committed: Option<&str>) -> Result<(), Problem> {
    git(repository, &["symbolic-ref", "-q", "HEAD"]).map_err(|_| Problem::Detached)?;
    let mut status = vec!["status", "--porcelain", "--untracked-files=all", "--"];
    status.extend(PATHS);
    if !git(repository, &status)?.is_empty() {
        return Err(Problem::Uncommitted);
    }
    // `status` says nothing of an ignored file, or of one marked as unchanged; writing would still replace it.
    let present = match fs::read_to_string(repository.join(file)) {
        Ok(text) => Some(text.replace("\r\n", "\n")),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(other(error)),
    };
    if present.as_deref() != committed {
        return Err(Problem::Uncommitted);
    }
    Ok(())
}

/// The file's text with the change.
fn edited(text: &str, change: &Change) -> Result<DocumentMut, Problem> {
    let mut document = text.parse::<DocumentMut>().map_err(|_| refused("not valid TOML"))?;
    match change {
        Change::AddRoute { host, app, port, tls, .. } => {
            let mut route = Table::new();
            route["app"] = value(app.as_str());
            route["port"] = value(i64::from(port.get()));
            route["tls"] = value(match tls {
                Tls::Auto => "auto",
                Tls::Off => "off",
            });
            insert(&mut document, "routes", host, route)?;
        }
        Change::RemoveRoute { host, .. } => {
            let text = without(text, "routes", host)?;
            document = text.parse().map_err(|_| Problem::ByHand)?;
        }
        Change::RemoveApp { app, .. } => {
            let text = without(text, "apps", app)?;
            document = text.parse().map_err(|_| Problem::ByHand)?;
        }
        Change::AddApp { app, image, hosts, ports, .. } => {
            let mut entry = Table::new();
            entry["image"] = value(image.as_str());
            entry["hosts"] = value(hosts.iter().map(String::as_str).collect::<Array>());
            if !ports.is_empty() {
                let written = ports.iter().map(|port| {
                    if port.host == port.container {
                        Value::from(i64::from(port.host.get()))
                    } else {
                        Value::from(format!("{}:{}", port.host, port.container))
                    }
                });
                entry["ports"] = value(written.collect::<Array>());
            }
            insert(&mut document, "apps", app, entry)?;
        }
        Change::ChangeImage { app, image, .. } => {
            let entry = document.get_mut("apps").and_then(|apps| apps.get_mut(app.as_str()));
            let old = entry.and_then(|entry| entry.get_mut("image")).and_then(Item::as_value_mut);
            let old = old.ok_or_else(|| refused("no such app"))?;
            // The spacing and any comment after it are the person's.
            let decor = old.decor().clone();
            *old = Value::from(image.as_str());
            *old.decor_mut() = decor;
        }
    }
    Ok(document)
}

/// What a removal should leave: exactly the manifest without that entry.
fn removed(before: &Manifest, change: &Change) -> Option<Manifest> {
    let mut expected = before.clone();
    let environment = expected.environments.get_mut(change.environment())?;
    match change {
        Change::RemoveRoute { host, .. } => environment.routes.remove(host).map(drop)?,
        Change::RemoveApp { app, .. } => environment.apps.remove(app).map(drop)?,
        Change::AddRoute { .. } | Change::AddApp { .. } | Change::ChangeImage { .. } => return None,
    }
    Some(expected)
}

fn insert(document: &mut DocumentMut, kind: &str, name: &str, entry: Table) -> Result<(), Problem> {
    let entries = document.entry(kind).or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    let entries = entries.as_table_like_mut().ok_or_else(|| refused(&format!("`{kind}` is not a table")))?;
    entries.insert(name, Item::Table(entry));
    Ok(())
}

/// `text` without the lines that write `kind.name`: its headers, keys and values. Lines that are only a comment
/// stay, even inside the block.
fn without(text: &str, kind: &str, name: &str) -> Result<String, Problem> {
    let document = Document::parse(text).map_err(|_| refused("not valid TOML"))?;
    let entries = document.get(kind).and_then(Item::as_table_like).ok_or_else(|| refused("no such entry"))?;
    let (key, item) = entries.get_key_value(name).ok_or_else(|| refused("no such entry"))?;
    let mut spans = Vec::new();
    written(key, item, &mut spans);
    let mut kept = String::new();
    let (mut start, mut cut) = (0, false);
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        if spans.iter().any(|span| span.start < end && span.end > start) {
            cut = true;
        } else {
            let blank = line.trim().is_empty();
            // Of the blank lines around what was taken, one is enough.
            if !(cut && blank && (kept.is_empty() || kept.ends_with("\n\n"))) {
                kept.push_str(line);
                cut &= blank;
            }
        }
        start = end;
    }
    if cut && kept.ends_with("\n\n") {
        kept.pop();
    }
    Ok(kept)
}

/// The byte ranges that write `key` and what it holds.
fn written(key: &Key, item: &Item, spans: &mut Vec<Range<usize>>) {
    spans.extend(key.span());
    if let Some(table) = item.as_table() {
        // A header's line; the body's lines are those of its keys.
        spans.extend(table.span().map(|span| span.start..span.start + 1));
        for (name, item) in table.iter() {
            if let Some((key, _)) = table.get_key_value(name) {
                written(key, item, spans);
            }
        }
    } else {
        spans.extend(item.span());
    }
}

/// The hunks of `git diff` between the two texts, written into `directory` to be compared.
fn diff(directory: &Path, before: &str, after: &str) -> Result<String, Problem> {
    fs::write(directory.join("before"), before).map_err(other)?;
    fs::write(directory.join("after"), after).map_err(other)?;
    let arguments = ["diff", "--no-index", "--no-color", "--no-ext-diff", "--no-textconv", "--", "before", "after"];
    let output = run(directory, &arguments)?;
    // It ends with 1 when the two differ.
    if output.status.code() != Some(1) {
        return Err(refused("there is nothing to change"));
    }
    let said = String::from_utf8_lossy(&output.stdout);
    Ok(said.find("\n@@").map_or(String::new(), |at| said[at + 1..].to_string()))
}

fn git(repository: &Path, arguments: &[&str]) -> Result<Vec<u8>, Problem> {
    let output = run(repository, arguments)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        // A refused commit may explain itself on either stream.
        let said = if output.stderr.is_empty() { output.stdout } else { output.stderr };
        Err(refused(String::from_utf8_lossy(&said).trim()))
    }
}

fn run(repository: &Path, arguments: &[&str]) -> Result<Output, Problem> {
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
    command.output().map_err(|error| refused(&format!("could not run git: {error}")))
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
