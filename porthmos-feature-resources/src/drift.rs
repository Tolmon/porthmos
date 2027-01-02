//! How the containers, ports, routes and certificates of one server differ from one environment of a manifest. A report only.

use porthmos_feature_node::Routes;
use porthmos_feature_score::{Certificate, Expiry, Listener, Part, Reason, State};
use porthmos_manifest::{Build, Manifest, Owner, Tls};
use sha2::{Digest, Sha256};

use crate::Container;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Difference {
    /// The manifest has the app; no container is there for it.
    Missing {
        app: String,
    },
    /// No container is there for the app, and its name is taken by one Porthmos did not install for it.
    NameTaken {
        app: String,
    },
    Image {
        app: String,
        container: String,
        wanted: String,
        found: String,
    },
    NotRunning {
        app: String,
        container: String,
        state: String,
    },
    /// Porthmos installed it for this environment; the manifest no longer puts it on this server.
    Extra {
        app: String,
        container: String,
    },
    /// The manifest gives the app a host port nothing listens on.
    NotListening {
        app: String,
        port: u16,
    },
    /// The manifest has the route; the Node does not hold it.
    RouteMissing {
        route: String,
    },
    /// The Node sends the route elsewhere; both as `app:port`.
    RouteDiffers {
        route: String,
        wanted: String,
        found: String,
    },
    /// The Node holds it for this environment; the manifest no longer puts it on this server.
    RouteExtra {
        route: String,
    },
    /// The route asks for TLS; neither certbot's nor Caddy's store has a certificate under its name.
    CertificateMissing {
        route: String,
    },
    /// Every certificate stored under the route's name has expired.
    CertificateExpired {
        route: String,
    },
}

/// The name a server's Node gives the image it built for `app` (`<project>/<environment>/<app>`); it has to be the
/// same as the Node's, which hashes the source as JSON in this order.
fn built_image(app: &str, source: &Build) -> String {
    let text = |value: &str| serde_json::Value::from(value).to_string();
    let folder = source.folder.as_deref().map(|folder| format!(",\"folder\":{}", text(folder))).unwrap_or_default();
    let json = format!("{{\"git\":{},\"commit\":{}{folder}}}", text(&source.git), text(&source.commit));
    let short: String = Sha256::digest(json).iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    format!("porthmos.invalid/{app}:{}-{short}", source.commit)
}

/// Compares the apps that `environment` puts on the logical `host` with `found`. Containers are matched by the
/// manifest entry Porthmos installed them for, never by name alone. `None` if the environment is not declared.
pub fn compare(manifest: &Manifest, environment: &str, host: &str, found: &[Container]) -> Option<Vec<Difference>> {
    let apps = &manifest.environments.get(environment)?.apps;
    let wanted = |name: &str| apps.get(name).filter(|app| app.hosts.iter().any(|on| on == host));
    let ours = |container: &Container| match &container.owner {
        Owner::Porthmos(id) if id.project == manifest.name && id.environment == environment => Some(id.name.clone()),
        _ => None,
    };
    let mut differences = Vec::new();
    for (name, app) in apps.iter().filter(|(name, _)| wanted(name).is_some()) {
        let mut installed = found.iter().filter(|container| ours(container).as_ref() == Some(name)).peekable();
        if installed.peek().is_none() {
            let app = name.clone();
            let taken = found.iter().any(|container| container.name == app);
            differences.push(if taken { Difference::NameTaken { app } } else { Difference::Missing { app } });
        }
        let image = app.build.as_ref().map_or_else(
            || app.image.clone(),
            |source| built_image(&format!("{}/{environment}/{name}", manifest.name), source),
        );
        for container in installed {
            if container.image != image {
                differences.push(Difference::Image {
                    app: name.clone(),
                    container: container.name.clone(),
                    wanted: image.clone(),
                    found: container.image.clone(),
                });
            }
            if container.state != "running" {
                differences.push(Difference::NotRunning {
                    app: name.clone(),
                    container: container.name.clone(),
                    state: container.state.clone(),
                });
            }
        }
    }
    for container in found {
        if let Some(app) = ours(container)
            && wanted(&app).is_none()
        {
            differences.push(Difference::Extra { app, container: container.name.clone() });
        }
    }
    Some(differences)
}

/// The host ports of those apps that no socket listens on. `None` unless every socket was read, since one that is
/// missing from part of a list says nothing.
pub fn compare_ports(
    manifest: &Manifest, environment: &str, host: &str, listening: &Part<Listener>,
) -> Option<Vec<Difference>> {
    let apps = &manifest.environments.get(environment)?.apps;
    if listening.state != State::Checked {
        return None;
    }
    let mut differences = Vec::new();
    for (name, app) in apps.iter().filter(|(_, app)| app.hosts.iter().any(|on| on == host)) {
        for port in app.ports.iter().map(|port| port.host.get()) {
            if !listening.items.iter().any(|one| one.port == port) {
                differences.push(Difference::NotListening { app: name.clone(), port });
            }
        }
    }
    Some(differences)
}

/// The routes to apps on `host` against those the server's Node holds for this project and environment. Public
/// host names ignore case and a trailing dot. `None` if the list held is not whole.
pub fn compare_routes(manifest: &Manifest, environment: &str, host: &str, held: &Routes) -> Option<Vec<Difference>> {
    let declared = manifest.environments.get(environment)?;
    if !held.complete {
        return None;
    }
    let key = |name: &str| name.trim_end_matches('.').to_ascii_lowercase();
    let on_host = |app: &str| declared.apps.get(app).is_some_and(|app| app.hosts.iter().any(|on| on == host));
    let item = format!("{}/{environment}", manifest.name);
    let held: Vec<_> = held.routes.iter().filter(|route| route.item == item).collect();
    let mut differences = Vec::new();
    for (name, route) in declared.routes.iter().filter(|(_, route)| on_host(&route.app)) {
        match held.iter().find(|one| key(&one.host) == key(name)) {
            None => differences.push(Difference::RouteMissing { route: name.clone() }),
            Some(one) if one.app != route.app || one.port != route.port.get() => {
                differences.push(Difference::RouteDiffers {
                    route: name.clone(),
                    wanted: format!("{}:{}", route.app, route.port),
                    found: format!("{}:{}", one.app, one.port),
                });
            }
            Some(_) => {}
        }
    }
    for one in held {
        let wanted = declared.routes.iter().any(|(name, route)| key(name) == key(&one.host) && on_host(&route.app));
        if !wanted {
            differences.push(Difference::RouteExtra { route: one.host.clone() });
        }
    }
    Some(differences)
}

/// The TLS routes to apps on `host` against the certificates stored under their names. A certificate a web server
/// keeps elsewhere has no name to match by. `None` unless every store was read.
pub fn compare_certificates(
    manifest: &Manifest, environment: &str, host: &str, found: &Part<Certificate>,
) -> Option<Vec<Difference>> {
    let declared = manifest.environments.get(environment)?;
    // `NoCertificates` is a whole read that found none.
    if !matches!(found.state, State::Checked | State::Unknown(Reason::NoCertificates)) {
        return None;
    }
    let mut differences = Vec::new();
    for (name, route) in &declared.routes {
        let here = declared.apps.get(&route.app).is_some_and(|app| app.hosts.iter().any(|on| on == host));
        if !here || route.tls != Tls::Auto {
            continue;
        }
        let certbot = format!("/etc/letsencrypt/live/{name}/cert.pem");
        let caddy = format!("/{name}/{name}.crt");
        let mut stored = found.items.iter().filter(|one| one.path == certbot || one.path.ends_with(&caddy)).peekable();
        if stored.peek().is_none() {
            differences.push(Difference::CertificateMissing { route: name.clone() });
        } else if stored.all(|one| one.expiry == Expiry::Expired) {
            differences.push(Difference::CertificateExpired { route: name.clone() });
        }
    }
    Some(differences)
}

#[cfg(test)]
mod tests;
