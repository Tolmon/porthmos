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

fn routed() -> Manifest {
    let root = tempfile::tempdir().unwrap();
    let project = "format = 1\nname = \"shop\"\nhosts = [\"web1\", \"web2\"]\n[environments.dev]\n";
    let env = "[apps.web]\nimage = \"web:2\"\nhosts = [\"web1\"]\nports = [8080, 8081]\n\
               [apps.worker]\nimage = \"w:1\"\nhosts = [\"web2\"]\nports = [9000]\n\
               [routes.\"a.example.com\"]\napp = \"web\"\nport = 8080\n\
               [routes.\"b.example.com\"]\napp = \"web\"\nport = 8081\n\
               [routes.\"w.example.com\"]\napp = \"worker\"\nport = 9000\n";
    std::fs::write(root.path().join("project.toml"), project).unwrap();
    std::fs::create_dir(root.path().join("env")).unwrap();
    std::fs::write(root.path().join("env/dev.toml"), env).unwrap();
    porthmos_manifest::load(root.path()).unwrap()
}

#[test]
fn a_port_is_reported_only_when_every_socket_was_read() {
    let socket = Listener { udp: false, address: "127.0.0.1".into(), port: 8080, program: None };
    let mut listening = Part { items: vec![socket], state: State::Checked };
    assert_eq!(
        compare_ports(&routed(), "dev", "web1", &listening).unwrap(),
        [Difference::NotListening { app: "web".into(), port: 8081 }]
    );
    listening.state = State::Unknown(porthmos_feature_score::Reason::Unreadable);
    assert_eq!(compare_ports(&routed(), "dev", "web1", &listening), None);
}

#[test]
fn routes_are_compared_with_those_the_node_holds_for_the_environment() {
    let held = |item: &str, host: &str, app: &str, port| porthmos_feature_node::HeldRoute {
        item: item.into(),
        host: host.into(),
        app: app.into(),
        port,
    };
    let mut routes = Routes {
        routes: vec![
            held("shop/dev", "A.example.com.", "web", 8080),
            held("shop/dev", "w.example.com", "worker", 9000),
            held("blog/dev", "c.example.com", "web", 80),
        ],
        complete: true,
    };
    let found = compare_routes(&routed(), "dev", "web1", &routes).unwrap();
    assert_eq!(
        found,
        [
            Difference::RouteMissing { route: "b.example.com".into() },
            Difference::RouteExtra { route: "w.example.com".into() },
        ]
    );
    routes.routes[0].port = 1;
    let found = compare_routes(&routed(), "dev", "web1", &routes).unwrap();
    assert!(matches!(&found[0], Difference::RouteDiffers { found, .. } if found == "web:1"));
    routes.complete = false;
    assert_eq!(compare_routes(&routed(), "dev", "web1", &routes), None);
}
