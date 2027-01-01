//! Who manages what has no labels: only what its place or its reporter proves.

use porthmos_manifest::{ManifestId, Owner};

/// A part of a manifest id, as Porthmos writes them.
pub(crate) fn valid_id(text: &str) -> bool {
    (1..=63).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// An app the server's Porthmos Node says it deploys. Without the whole of its id it stays unknown.
pub fn app_owner(project: &str, environment: Option<&str>, name: &str) -> Owner {
    match environment {
        Some(environment) if [project, environment, name].into_iter().all(valid_id) => Owner::Porthmos(ManifestId {
            project: project.to_string(),
            environment: environment.to_string(),
            name: name.to_string(),
        }),
        _ => Owner::Unknown,
    }
}

/// Certbot keeps these, and nothing in Porthmos installs or runs certbot. Every other place stays unknown:
/// Porthmos itself installs Caddy, so a certificate in Caddy's store does not say who is behind it.
pub fn certificate_owner(path: &str) -> Owner {
    if path.starts_with("/etc/letsencrypt/live/") { Owner::Other } else { Owner::Unknown }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_app_needs_its_whole_id() {
        assert!(matches!(app_owner("shop", Some("prod"), "web"), Owner::Porthmos(_)));
        assert_eq!(app_owner("shop", None, "web"), Owner::Unknown);
        assert_eq!(app_owner("shop", Some("prod"), "Web\n"), Owner::Unknown);
    }

    #[test]
    fn only_certbots_store_says_who_manages_a_certificate() {
        assert_eq!(certificate_owner("/etc/letsencrypt/live/a.example/cert.pem"), Owner::Other);
        for path in ["/var/lib/caddy/.local/share/caddy/certificates/a/a.crt", "/etc/ssl/a.pem", "letsencrypt"] {
            assert_eq!(certificate_owner(path), Owner::Unknown, "{path}");
        }
    }
}
