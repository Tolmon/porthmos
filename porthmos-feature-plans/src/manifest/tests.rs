use std::path::PathBuf;

use tempfile::TempDir;

use super::{commit as commit_draft, *};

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

fn add_route(
    repository: &Path, environment: &str, host: &str, app: &str, port: NonZeroU16, tls: Tls,
) -> Result<Snapshot, Problem> {
    let (environment, host, app) = (environment.into(), host.into(), app.into());
    change(repository, Change::AddRoute { environment, host, app, port, tls })
}

fn change(repository: &Path, change: Change) -> Result<Snapshot, Problem> {
    commit_draft(repository, &prepare(repository, change)?)
}

fn remove_route(host: &str) -> Change {
    Change::RemoveRoute { environment: "dev".into(), host: host.into() }
}

fn dev(repository: &Path) -> String {
    fs::read_to_string(repository.join("env/dev.toml")).unwrap()
}

/// Commits `text` as the dev environment.
fn with_dev(text: &str) -> (TempDir, PathBuf) {
    let (temporary, path) = repository();
    fs::write(path.join("env/dev.toml"), text).unwrap();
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

const ROUTED: &str = r#"# the shop
[apps.web]
image = "shop:1"
hosts = ["web1"]
ports = [8080] # http

# the public site
[routes."a.example.com"]
app = "web"
# the plain port
port = 8080

# the old name, still used
[routes."b.example.com"]
app = "web"
port = 8080
"#;

#[test]
fn removing_a_route_is_one_commit_that_takes_its_lines_and_no_comment() {
    let (temporary, path) = with_dev(ROUTED);
    let draft = prepare(&path, remove_route("a.example.com")).unwrap();
    assert_eq!((dev(&path).as_str(), count(&path).as_str()), (ROUTED, "2"), "preparing writes nothing");
    assert_eq!(draft.message, "Remove route a.example.com from dev");
    assert!(draft.diff.starts_with("@@") && draft.diff.contains("\n-[routes.\"a.example.com\"]"), "{}", draft.diff);

    let snapshot = commit_draft(&path, &draft).unwrap();
    assert_eq!(count(&path), "3");
    let block = "[routes.\"a.example.com\"]\napp = \"web\"\n# the plain port\nport = 8080\n\n";
    assert_eq!(dev(&path), ROUTED.replace(block, "# the plain port\n\n"));
    assert_eq!(snapshot.manifest.environments["dev"].routes.keys().collect::<Vec<_>>(), ["b.example.com"]);
    git(temporary.path(), &["clone", "-q", "manifest", "clone"]).unwrap();
    assert_eq!(at(&temporary.path().join("clone"), &snapshot.commit).unwrap(), snapshot);

    change(&path, remove_route("b.example.com")).unwrap();
    assert!(dev(&path).contains("# the old name, still used"), "{}", dev(&path));
}

#[test]
fn a_route_written_in_another_shape_is_removed_alone_or_not_at_all() {
    let app = "[apps.web]\nimage = \"shop:1\"\nhosts = [\"web1\"]\n";
    let dotted = format!(
        "{app}\n[routes]\n\"a.example.com\".app = \"web\"\n\"a.example.com\".port = 80\n\
         \"b.example.com\" = {{ app = \"web\", port = 80 }}\n"
    );
    let (_temporary, path) = with_dev(&dotted);
    change(&path, remove_route("a.example.com")).unwrap();
    change(&path, remove_route("b.example.com")).unwrap();
    assert_eq!(dev(&path), format!("{app}\n[routes]\n"));

    let inline = format!(
        "routes = {{ \"a.example.com\" = {{ app = \"web\", port = 80 }}, \"b.example.com\" = {{ app = \"web\", \
         port = 80 }} }}\n{app}"
    );
    let (_temporary, path) = with_dev(&inline);
    assert_eq!(prepare(&path, remove_route("a.example.com")), Err(Problem::ByHand));
    assert_eq!(dev(&path), inline);
}

#[test]
fn what_is_not_committed_is_never_written_over() {
    let (_temporary, path) = with_dev(ROUTED);
    let draft = prepare(&path, remove_route("a.example.com")).unwrap();

    let edited = format!("{ROUTED}# not yet committed\n");
    fs::write(path.join("env/dev.toml"), &edited).unwrap();
    assert_eq!(commit_draft(&path, &draft), Err(Problem::Uncommitted));
    assert_eq!(prepare(&path, remove_route("a.example.com")), Err(Problem::Uncommitted));
    assert_eq!(dev(&path), edited);

    // git says nothing of this file, and it is still the person's.
    git(&path, &["update-index", "--assume-unchanged", "env/dev.toml"]).unwrap();
    assert_eq!(commit_draft(&path, &draft), Err(Problem::Uncommitted));
    assert_eq!(dev(&path), edited);
    git(&path, &["update-index", "--no-assume-unchanged", "env/dev.toml"]).unwrap();

    commit(&path);
    assert_eq!(commit_draft(&path, &draft), Err(Problem::Moved));
    assert_eq!((dev(&path), count(&path)), (edited, "3".to_string()));
}

#[test]
fn an_ignored_environment_file_is_not_written_over() {
    let (_temporary, path) = repository();
    fs::write(path.join(".gitignore"), "env/prod.toml\n").unwrap();
    commit(&path);
    fs::write(path.join("env/prod.toml"), DEV).unwrap();
    assert_eq!(add_route(&path, "prod", "a.example.com", "web", port(), Tls::Off), Err(Problem::Uncommitted));
    assert_eq!(fs::read_to_string(path.join("env/prod.toml")).unwrap(), DEV);
}

#[test]
fn an_unknown_key_or_windows_line_endings_stop_every_change() {
    let unknown = format!("{ROUTED}replicas = 2\n");
    let (_temporary, path) = with_dev(&unknown);
    assert!(matches!(prepare(&path, remove_route("a.example.com")), Err(Problem::Other(_))));
    assert_eq!(dev(&path), unknown);

    let windows = ROUTED.replace('\n', "\r\n");
    let (_temporary, path) = with_dev(&windows);
    assert_eq!(prepare(&path, remove_route("a.example.com")), Err(Problem::LineEndings));
    assert_eq!(dev(&path), windows);
}

const APPS: &str = r#"# the shop
[apps.web]
image = "shop:1"   # pinned
hosts = ["web1"]
ports = [8080]

[apps.web.env]
# read at start
LOG_LEVEL = "info"

[apps.web.files]
smtp = "secret://shop/dev/smtp"

# background jobs
[apps.worker]
image = "worker:1"
hosts = ["web1"]
"#;

fn remove_app(app: &str) -> Change {
    Change::RemoveApp { environment: "dev".into(), app: app.into() }
}

fn add_app(app: &str, written: &str) -> Change {
    let (environment, app, image) = ("dev".into(), app.into(), "db:1".into());
    Change::AddApp { environment, app, image, hosts: vec!["web1".into()], ports: ports(written).unwrap() }
}

#[test]
fn a_new_image_changes_that_value_and_nothing_else() {
    let (_temporary, path) = with_dev(APPS);
    let image = |image: &str| Change::ChangeImage { environment: "dev".into(), app: "web".into(), image: image.into() };
    assert_eq!(prepare(&path, image("shop:1")), Err(Problem::Unchanged));
    assert!(matches!(prepare(&path, image("not an image")), Err(Problem::Other(_))));
    let draft = prepare(&path, image("shop:2")).unwrap();
    assert_eq!(draft.hosts, ["web1"]);
    assert_eq!(dev(&path), APPS);
    commit_draft(&path, &draft).unwrap();
    assert_eq!(dev(&path), APPS.replace("\"shop:1\"", "\"shop:2\""));
}

#[test]
fn removing_an_app_takes_its_tables_and_keeps_every_comment_line() {
    let (_temporary, path) = with_dev(APPS);
    let snapshot = change(&path, remove_app("web")).unwrap();
    assert_eq!(snapshot.manifest.environments["dev"].apps.keys().collect::<Vec<_>>(), ["worker"]);
    assert_eq!(
        dev(&path),
        "# the shop\n\n# read at start\n\n# background jobs\n[apps.worker]\nimage = \"worker:1\"\nhosts = [\"web1\"]\n"
    );
}

#[test]
fn an_app_with_routes_stays_and_the_routes_are_named() {
    let (_temporary, path) = with_dev(ROUTED);
    let hosts = vec!["a.example.com".to_string(), "b.example.com".to_string()];
    assert_eq!(prepare(&path, remove_app("web")), Err(Problem::HasRoutes(hosts)));
    assert_eq!(dev(&path), ROUTED);
}

#[test]
fn a_new_app_is_its_image_hosts_and_ports() {
    let (temporary, path) = with_dev(APPS);
    let snapshot = change(&path, add_app("db", "5432, 9000:80")).unwrap();
    assert!(dev(&path).starts_with(APPS), "{}", dev(&path));
    let db = &snapshot.manifest.environments["dev"].apps["db"];
    assert_eq!((db.image.as_str(), db.ports.len(), db.env.len(), db.files.len()), ("db:1", 2, 0, 0));
    assert_eq!(db.ports[1].container.get(), 80);
    git(temporary.path(), &["clone", "-q", "manifest", "clone"]).unwrap();
    assert_eq!(at(&temporary.path().join("clone"), &snapshot.commit).unwrap(), snapshot);
}

#[test]
fn an_app_the_node_would_refuse_is_never_committed() {
    let (_temporary, path) = with_dev(APPS);
    assert_eq!(prepare(&path, add_app("web", "")), Err(Problem::AppExists));
    assert_eq!(prepare(&path, add_app("db", "80")), Err(Problem::ReservedPort(80)));
    assert_eq!(prepare(&path, add_app("db", "1023:80")), Err(Problem::ReservedPort(1023)));
    assert_eq!(prepare(&path, add_app("db", "2019")), Err(Problem::ReservedPort(2019)));
    // A name that is not one, and a port another app holds, are the manifest's own refusals.
    assert!(matches!(prepare(&path, add_app("My DB", "")), Err(Problem::Other(_))));
    assert!(matches!(prepare(&path, add_app("db", "8080")), Err(Problem::Other(_))));
    assert_eq!((dev(&path).as_str(), count(&path).as_str()), (APPS, "2"));
    for bad in ["x", "0", "70000", "1:2:3", "80,:80", &["1024"; 17].join(",")] {
        assert_eq!(ports(bad), None, "{bad}");
    }
}
