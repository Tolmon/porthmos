//! A tunnel as the app saves it: which connection it belongs to, what it is called and whether it starts by itself.

use porthmos_tunnel::{Kind, SpecError};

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

    pub fn validate(&self) -> Result<(), SpecError> {
        self.to_library().validate()
    }

    /// What the tunnel library validates and starts.
    pub(crate) fn to_library(&self) -> porthmos_tunnel::TunnelSpec {
        porthmos_tunnel::TunnelSpec {
            connection: self.connection.clone(),
            name: self.name.clone(),
            kind: self.kind.clone(),
            allow_external: self.allow_external,
            auto_start: self.auto_start,
        }
    }
}
