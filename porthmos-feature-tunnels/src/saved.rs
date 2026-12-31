//! A tunnel as the app saves it: which connection it belongs to, what it is called and whether it starts by itself.

use std::fmt;

use porthmos_tunnel::Kind;

const MAX_NAME_CHARS: usize = 64;

/// Why a saved tunnel was refused: the app checks the connection and the name, the library the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecError {
    EmptyName,
    NameTooLong,
    NameHasControl,
    EmptyConnection,
    EmptyHost,
    HostTooLong,
    HostHasControl,
    BadHost,
    BadPort,
    ExternalNotAllowed,
    /// A reason a newer library has and this app has no words for.
    Other,
}

impl From<porthmos_tunnel::SpecError> for SpecError {
    fn from(error: porthmos_tunnel::SpecError) -> Self {
        use porthmos_tunnel::SpecError as Library;
        match error {
            Library::EmptyHost => Self::EmptyHost,
            Library::HostTooLong => Self::HostTooLong,
            Library::HostHasControl => Self::HostHasControl,
            Library::BadHost => Self::BadHost,
            Library::BadPort => Self::BadPort,
            Library::ExternalNotAllowed => Self::ExternalNotAllowed,
            _ => Self::Other,
        }
    }
}

impl fmt::Display for SpecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            SpecError::EmptyName => "the name is empty",
            SpecError::NameTooLong => "the name is longer than 64 characters",
            SpecError::NameHasControl => "the name contains a control or hidden character",
            SpecError::EmptyConnection => "no connection is named",
            SpecError::EmptyHost => "the host is empty",
            SpecError::HostTooLong => "the host is longer than 255 bytes",
            SpecError::HostHasControl => "the host contains a control character",
            SpecError::BadHost => "the host is not valid",
            SpecError::BadPort => "the port must be a number from 1 to 65535",
            SpecError::ExternalNotAllowed => "listening beyond this computer needs the explicit opt-in",
            SpecError::Other => "the tunnel is not valid",
        })
    }
}

/// Control characters and the invisible or direction-changing ones that can disguise a name.
fn hides_text(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
        )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelSpec {
    pub connection: String,
    pub name: String,
    pub kind: Kind,
    pub allow_external: bool,
    pub auto_start: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TunnelKey {
    pub connection: String,
    pub name: String,
}

impl TunnelSpec {
    pub fn key(&self) -> TunnelKey {
        TunnelKey { connection: self.connection.clone(), name: self.name.clone() }
    }

    /// The connection and the name first, then what the library checks.
    pub fn validate(&self) -> Result<(), SpecError> {
        if self.connection.is_empty() {
            return Err(SpecError::EmptyConnection);
        }
        if self.name.is_empty() {
            return Err(SpecError::EmptyName);
        }
        if self.name.chars().count() > MAX_NAME_CHARS {
            return Err(SpecError::NameTooLong);
        }
        if self.name.chars().any(hides_text) {
            return Err(SpecError::NameHasControl);
        }
        Ok(self.to_library().validate()?)
    }

    /// What the tunnel library validates and starts.
    pub(crate) fn to_library(&self) -> porthmos_tunnel::TunnelSpec {
        let mut spec = porthmos_tunnel::TunnelSpec::new(self.kind.clone());
        spec.allow_external = self.allow_external;
        spec
    }
}

#[cfg(test)]
mod tests {
    use porthmos_tunnel::Listen;

    use super::*;

    fn check(connection: &str, name: &str) -> Result<(), SpecError> {
        let kind = Kind::Dynamic { listen: Listen { address: std::net::Ipv4Addr::LOCALHOST.into(), port: 1080 } };
        let (connection, name) = (connection.to_string(), name.to_string());
        TunnelSpec { connection, name, kind, allow_external: false, auto_start: false }.validate()
    }

    #[test]
    fn the_connection_and_the_name_are_checked() {
        assert_eq!(check("web", &"é".repeat(64)), Ok(()));
        assert_eq!(check("", "db"), Err(SpecError::EmptyConnection));
        assert_eq!(check("web", ""), Err(SpecError::EmptyName));
        assert_eq!(check("web", &"é".repeat(65)), Err(SpecError::NameTooLong));
        for hidden in [
            '\n', '\u{7f}', '\u{85}', '\u{200b}', '\u{200f}', '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}',
            '\u{feff}',
        ] {
            assert_eq!(check("web", &format!("d{hidden}b")), Err(SpecError::NameHasControl), "{hidden:?}");
        }
    }
}
