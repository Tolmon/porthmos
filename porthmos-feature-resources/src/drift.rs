//! How the containers of one server differ from one environment of a manifest. A report only.

use porthmos_manifest::{Manifest, Owner};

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
}

/// Compares the apps that `environment` puts on the logical `host` with `found`. Containers are matched by the
/// manifest entry Porthmos installed them for, never by name alone. Ports, routes and blueprints are not
/// compared. `None` if the environment is not declared.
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
        for container in installed {
            if container.image != app.image {
                differences.push(Difference::Image {
                    app: name.clone(),
                    container: container.name.clone(),
                    wanted: app.image.clone(),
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

#[cfg(test)]
mod tests;
