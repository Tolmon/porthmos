//! Who manages what has no labels: only what its place proves.

use porthmos_manifest::Owner;

/// Certbot keeps these, and nothing in Porthmos installs or runs certbot. Every other place stays unknown:
/// Porthmos itself installs Caddy, so a certificate in Caddy's store does not say who is behind it.
pub fn certificate_owner(path: &str) -> Owner {
    if path.starts_with("/etc/letsencrypt/live/") { Owner::Other } else { Owner::Unknown }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_certbots_store_says_who_manages_a_certificate() {
        assert_eq!(certificate_owner("/etc/letsencrypt/live/a.example/cert.pem"), Owner::Other);
        for path in ["/var/lib/caddy/.local/share/caddy/certificates/a/a.crt", "/etc/ssl/a.pem", "letsencrypt"] {
            assert_eq!(certificate_owner(path), Owner::Unknown, "{path}");
        }
    }
}
