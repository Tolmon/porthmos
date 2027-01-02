use std::{collections::BTreeMap, fmt};

/// The server to connect to. `options` holds the rest, such as `identity_file`, `proxy_jump` or
/// `certificate_file` (an OpenSSH user certificate for the `identity_file` key).
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub options: BTreeMap<String, String>,
}

impl Target {
    pub fn option(&self, key: &str) -> Option<&str> {
        self.options.get(key).map(String::as_str)
    }
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Target")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("options", &self.options.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_shows_option_keys_but_no_secret() {
        let target = Target {
            name: "web".into(),
            host: "example.com".into(),
            port: 22,
            username: "deploy".into(),
            password: Some("hunter2".into()),
            options: BTreeMap::from([("token".to_string(), "s3cr3t".to_string())]),
        };
        let printed = format!("{target:?}");
        assert!(printed.contains("token") && printed.contains("<redacted>"));
        assert!(!printed.contains("hunter2") && !printed.contains("s3cr3t"));
    }
}
