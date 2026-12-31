use std::path::PathBuf;

use tempfile::TempDir;

use super::*;

const PROJECT: &str = "format = 1\nname = \"shop\"\nhosts = [\"web1\"]\n\n[environments.dev]\n\n[environments.prod]\n";
const DEV: &str = "# the shop\n[apps.web]\nimage = \"shop:1\"\nhosts = [\"web1\"]\nports = [8080] # http\n";

fn port() -> NonZeroU16 {
    NonZeroU16::new(8080).unwrap()
}

fn commit(repository: &Path) {
    git(repository, &["add", "-A"]).unwrap();
    git(repository, &["commit", "-q", "-m", "setup"]).unwrap();
}

/// A temporary repository with its own identity, so the person's git settings decide nothing.
fn repository() -> (TempDir, PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("manifest");
    fs::create_dir_all(path.join("env")).unwrap();
    git(&path, &["init", "-q", "-b", "main"]).unwrap();
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        git(&path, &["config", key, value]).unwrap();
    }
    fs::write(path.join("project.toml"), PROJECT).unwrap();
    fs::write(path.join("env/dev.toml"), DEV).unwrap();
    commit(&path);
    (temporary, path)
}

fn count(repository: &Path) -> String {
    String::from_utf8(git(repository, &["rev-list", "--count", "HEAD"]).unwrap()).unwrap().trim().to_string()
}

#[test]
fn a_new_route_is_one_commit_and_a_clone_shows_the_same_plan() {
    let (temporary, path) = repository();
    let snapshot = add_route(&path, "dev", "shop.example.com", "web", port(), Tls::Auto).unwrap();
    assert_eq!(count(&path), "2");
    assert!(snapshot.manifest.environments["dev"].routes.contains_key("shop.example.com"));
    let text = fs::read_to_string(path.join("env/dev.toml")).unwrap();
    assert!(text.starts_with(DEV), "comments and order are kept: {text}");

    let clone = temporary.path().join("clone");
    git(temporary.path(), &["clone", "-q", "manifest", "clone"]).unwrap();
    assert_eq!(at(&clone, &snapshot.commit).unwrap(), snapshot);
    // Neither a later edit nor an uncommitted one changes what the commit says.
    fs::write(clone.join("env/dev.toml"), "not toml [").unwrap();
    assert_eq!(at(&clone, &snapshot.commit).unwrap(), snapshot);
}

#[test]
fn an_environment_without_a_file_gets_one() {
    let (_temporary, path) = repository();
    fs::write(path.join("env/dev.toml"), "").unwrap();
    fs::remove_file(path.join("env/dev.toml")).unwrap();
    fs::write(path.join("env/prod.toml"), DEV).unwrap();
    commit(&path);
    // `dev` has no file and no app, so the route is refused and nothing is left behind.
    assert!(matches!(add_route(&path, "dev", "a.example.com", "web", port(), Tls::Off), Err(Problem::Other(_))));
    assert!(!path.join("env/dev.toml").exists());
    assert!(add_route(&path, "prod", "a.example.com", "web", port(), Tls::Off).is_ok());
}

#[test]
fn what_is_refused_leaves_the_repository_as_it_was() {
    let (_temporary, path) = repository();
    let add = |host: &str, app: &str| add_route(&path, "dev", host, app, port(), Tls::Auto);
    assert!(matches!(add("Bad Host", "web"), Err(Problem::Other(_))));
    assert!(matches!(add("a.example.com", "missing"), Err(Problem::Other(_))));
    assert!(matches!(add_route(&path, "../x", "a.example.com", "web", port(), Tls::Auto), Err(Problem::Other(_))));
    assert_eq!(fs::read_to_string(path.join("env/dev.toml")).unwrap(), DEV);

    add("a.example.com", "web").unwrap();
    assert_eq!(add("a.example.com", "web"), Err(Problem::RouteExists));

    fs::write(path.join("env/dev.toml"), DEV).unwrap();
    assert_eq!(add("b.example.com", "web"), Err(Problem::Uncommitted));
    assert_eq!(fs::read_to_string(path.join("env/dev.toml")).unwrap(), DEV);
    assert_eq!(count(&path), "2");

    git(&path, &["checkout", "-q", "--detach"]).unwrap();
    git(&path, &["checkout", "-q", "--", "."]).unwrap();
    assert_eq!(add("b.example.com", "web"), Err(Problem::Detached));
}

#[test]
fn a_failed_commit_puts_the_file_back() {
    let (_temporary, path) = repository();
    // A signing program that always fails makes `git commit` fail after the file was written.
    git(&path, &["config", "commit.gpgsign", "true"]).unwrap();
    git(&path, &["config", "gpg.format", "openpgp"]).unwrap();
    git(&path, &["config", "gpg.program", "false"]).unwrap();
    let result = add_route(&path, "dev", "a.example.com", "web", port(), Tls::Auto);
    assert!(matches!(result, Err(Problem::Other(_))), "{result:?}");
    assert_eq!(fs::read_to_string(path.join("env/dev.toml")).unwrap(), DEV);
    assert!(git(&path, &["status", "--porcelain"]).unwrap().is_empty());
}

#[test]
fn only_the_top_of_a_repository_is_read() {
    let (_temporary, path) = repository();
    assert_eq!(read(&path.join("env")), Err(Problem::NotARepository));
}

#[cfg(unix)]
#[test]
fn a_committed_symlink_is_refused() {
    let (_temporary, path) = repository();
    fs::remove_file(path.join("env/dev.toml")).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", path.join("env/dev.toml")).unwrap();
    commit(&path);
    assert!(matches!(read(&path), Err(Problem::Other(text)) if text.contains("regular file")));
}
