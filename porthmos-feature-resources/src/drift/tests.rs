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

#[test]
fn a_built_app_matches_only_the_image_of_its_own_source() {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let root = tempfile::tempdir().unwrap();
    let source = format!("git = \"https://example.com/a.git\"\ncommit = \"{commit}\"\n");
    let env = format!(
        "[apps.api]\nhosts = [\"web1\"]\n[apps.api.build]\n{source}folder = \"api\"\n\
         [apps.web]\nhosts = [\"web1\"]\n[apps.web.build]\n{source}"
    );
    std::fs::write(
        root.path().join("project.toml"),
        "format = 1\nname = \"shop\"\nhosts = [\"web1\"]\n[environments.dev]\n",
    )
    .unwrap();
    std::fs::create_dir(root.path().join("env")).unwrap();
    std::fs::write(root.path().join("env/dev.toml"), env).unwrap();
    let manifest = porthmos_manifest::load(root.path()).unwrap();

    // The hashes are of the JSON the Node hashes, computed apart from this code.
    let image = |app: &str, hash: &str| format!("porthmos.invalid/shop/dev/{app}:{commit}-{hash}");
    let api = container("a", &image("api", "a07dbe7aee3336f0"), "running", Some("api"));
    let web = container("w", &image("web", "444a4b22835021e6"), "running", Some("web"));
    assert_eq!(compare(&manifest, "dev", "web1", &[api.clone(), web]).unwrap(), []);

    // The same commit from another folder is another image.
    let stale = container("w", &image("web", "a07dbe7aee3336f0"), "running", Some("web"));
    assert!(matches!(
        compare(&manifest, "dev", "web1", &[api, stale]).unwrap()[..],
        [Difference::Image { ref app, .. }] if app == "web"
    ));
}

#[test]
fn a_tls_route_is_matched_to_a_certificate_under_its_name() {
    let mut manifest = manifest();
    let routes = &mut manifest.environments.get_mut("dev").unwrap().routes;
    let route = |app: &str, tls| porthmos_manifest::Route { app: app.into(), port: 80.try_into().unwrap(), tls };
    for name in ["bot.example", "caddy.example", "gone.example", "old.example"] {
        routes.insert(name.into(), route("web", Tls::Auto));
    }
    routes.insert("plain.example".into(), route("web", Tls::Off));
    routes.insert("elsewhere.example".into(), route("worker", Tls::Auto));
    let certificate = |path: &str, expiry| Certificate { path: path.into(), expiry };
    let caddy = |name: &str| format!("/var/lib/caddy/.local/share/caddy/certificates/a/{name}/{name}.crt");
    let mut found = Part {
        state: State::Checked,
        items: vec![
            certificate("/etc/letsencrypt/live/bot.example/cert.pem", Expiry::Soon),
            certificate(&caddy("caddy.example"), Expiry::Valid),
            certificate("/etc/letsencrypt/live/caddy.example/cert.pem", Expiry::Expired),
            certificate(&caddy("old.example"), Expiry::Expired),
        ],
    };
    assert_eq!(
        compare_certificates(&manifest, "dev", "web1", &found).unwrap(),
        [
            Difference::CertificateMissing { route: "gone.example".into() },
            Difference::CertificateExpired { route: "old.example".into() },
        ]
    );
    found.state = State::Partial(Reason::CertificatesUnreadable);
    assert_eq!(compare_certificates(&manifest, "dev", "web1", &found), None);
    let none = Part { state: State::Unknown(Reason::NoCertificates), items: Vec::new() };
    assert_eq!(compare_certificates(&manifest, "dev", "web1", &none).unwrap().len(), 4);
}
