use porthmos_manifest::ManifestId;

use super::*;

fn manifest() -> Manifest {
    let root = tempfile::tempdir().unwrap();
    let project = "format = 1\nname = \"shop\"\nhosts = [\"web1\", \"web2\"]\n[environments.dev]\n";
    let apps = ["api", "db", "web", "worker"].map(|name| {
        let host = if name == "worker" { "web2" } else { "web1" };
        format!("[apps.{name}]\nimage = \"{name}:2\"\nhosts = [\"{host}\"]\n")
    });
    std::fs::write(root.path().join("project.toml"), project).unwrap();
    std::fs::create_dir(root.path().join("env")).unwrap();
    std::fs::write(root.path().join("env/dev.toml"), apps.concat()).unwrap();
    porthmos_manifest::load(root.path()).unwrap()
}

fn container(name: &str, image: &str, state: &str, owned: Option<&str>) -> Container {
    let owner = owned.map_or(Owner::Discovered, |app| {
        Owner::Porthmos(ManifestId { project: "shop".into(), environment: "dev".into(), name: app.into() })
    });
    Container { name: name.into(), image: image.into(), state: state.into(), owner }
}

#[test]
fn differences_are_reported_for_the_chosen_server_only() {
    let found = [
        container("shop-web-1", "web:1", "exited", Some("web")),
        // The right name, but Porthmos did not install it.
        container("db", "db:2", "running", None),
        container("old", "old:1", "running", Some("old")),
        container("unrelated", "x", "running", None),
    ];
    let text = |s: &str| s.to_string();
    assert_eq!(
        compare(&manifest(), "dev", "web1", &found).unwrap(),
        [
            Difference::Missing { app: text("api") },
            Difference::NameTaken { app: text("db") },
            Difference::Image {
                app: text("web"),
                container: text("shop-web-1"),
                wanted: text("web:2"),
                found: text("web:1")
            },
            Difference::NotRunning { app: text("web"), container: text("shop-web-1"), state: text("exited") },
            Difference::Extra { app: text("old"), container: text("old") },
        ]
    );
    assert_eq!(compare(&manifest(), "prod", "web1", &found), None);
}
