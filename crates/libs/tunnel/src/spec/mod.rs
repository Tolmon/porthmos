use std::{
    fmt,
    net::{IpAddr, Ipv6Addr},
    str::FromStr,
};

/// How many connections a tunnel carries at once unless [`TunnelSpec::max_connections`] says otherwise.
pub const DEFAULT_MAX_CONNECTIONS: usize = 256;
const MAX_HOST_BYTES: usize = 255;

/// Why an address or a [`TunnelSpec`] was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpecError {
    /// The host is empty.
    EmptyHost,
    /// The host is longer than 255 bytes.
    HostTooLong,
    /// The host contains a control character.
    HostHasControl,
    /// The host is not a name or an IP address, or a listen address is not an IP address.
    BadHost,
    /// The port is missing, not a number, or 0 where a real port is needed.
    BadPort,
    /// The listener is not on loopback and [`TunnelSpec::allow_external`] is off.
    ExternalNotAllowed,
}

impl fmt::Display for SpecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            SpecError::EmptyHost => "the host is empty",
            SpecError::HostTooLong => "the host is longer than 255 bytes",
            SpecError::HostHasControl => "the host contains a control character",
            SpecError::BadHost => "the host is not valid",
            SpecError::BadPort => "the port must be a number from 1 to 65535",
            SpecError::ExternalNotAllowed => "listening beyond this computer needs the explicit opt-in",
        })
    }
}

impl std::error::Error for SpecError {}

/// Where a connection is made to. Parses from `host:port` or `[ipv6]:port`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// A host name or an IP address, without brackets.
    pub host: String,
    /// The port, never 0 when parsed.
    pub port: u16,
}

/// Where a tunnel listens. Parses from `ip:port`; names are not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    /// The address to bind.
    pub address: IpAddr,
    /// The port to bind.
    pub port: u16,
}

/// The direction of a tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Listen here, connect to `target` from the far side (`ssh -L`).
    Local {
        /// The local address.
        listen: Listen,
        /// The target as the far side sees it.
        target: Endpoint,
    },
    /// Listen here as a SOCKS5 proxy whose targets the client names (`ssh -D`).
    Dynamic {
        /// The local address.
        listen: Listen,
    },
    /// Listen on the far side, connect to `target` from here (`ssh -R`).
    Remote {
        /// The address on the far side; port 0 lets it choose.
        listen: Listen,
        /// The target as this computer sees it.
        target: Endpoint,
    },
}

/// What [`RunningTunnel::start`](crate::RunningTunnel::start) needs to run a tunnel.
///
/// ```
/// use porthmos_tunnel::{Kind, TunnelSpec};
///
/// let mut spec = TunnelSpec::new(Kind::Dynamic { listen: "127.0.0.1:1080".parse()? });
/// spec.max_connections = 32;
/// spec.validate()?;
/// # Ok::<(), porthmos_tunnel::SpecError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TunnelSpec {
    /// The direction and the addresses.
    pub kind: Kind,
    /// Lets the listener use an address that is not loopback.
    pub allow_external: bool,
    /// Connections carried at once; further ones are closed and counted as refused.
    pub max_connections: usize,
}

fn split_host_port(text: &str, port_zero_allowed: bool) -> Result<(&str, u16), SpecError> {
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (inside, after) = rest.split_once(']').ok_or(SpecError::BadHost)?;
        (inside, after.strip_prefix(':').ok_or(SpecError::BadPort)?)
    } else {
        let (host, port) =
            text.rsplit_once(':').ok_or(if text.is_empty() { SpecError::EmptyHost } else { SpecError::BadPort })?;
        if host.contains(':') {
            return Err(SpecError::BadHost);
        }
        (host, port)
    };
    Ok((host, parse_port(port, port_zero_allowed)?))
}

fn parse_port(text: &str, port_zero_allowed: bool) -> Result<u16, SpecError> {
    match text.parse::<u16>() {
        Ok(0) if !port_zero_allowed => Err(SpecError::BadPort),
        Err(_) => Err(SpecError::BadPort),
        Ok(port) => Ok(port),
    }
}

fn check_host(host: &str) -> Result<(), SpecError> {
    if host.is_empty() {
        return Err(SpecError::EmptyHost);
    }
    if host.len() > MAX_HOST_BYTES {
        return Err(SpecError::HostTooLong);
    }
    if host.chars().any(char::is_control) {
        return Err(SpecError::HostHasControl);
    }
    if host.chars().any(char::is_whitespace) || host.contains(['[', ']']) {
        return Err(SpecError::BadHost);
    }
    if host.contains(':') && host.parse::<Ipv6Addr>().is_err() {
        return Err(SpecError::BadHost);
    }
    Ok(())
}

impl Endpoint {
    pub(crate) fn checked(host: String, port: u16) -> Result<Self, SpecError> {
        if port == 0 {
            return Err(SpecError::BadPort);
        }
        check_host(&host)?;
        Ok(Self { host, port })
    }
}

impl FromStr for Endpoint {
    type Err = SpecError;

    fn from_str(text: &str) -> Result<Self, SpecError> {
        let (host, port) = split_host_port(text, false)?;
        if text.starts_with('[') {
            host.parse::<Ipv6Addr>().map_err(|_| SpecError::BadHost)?;
        } else {
            check_host(host)?;
        }
        Ok(Self { host: host.to_string(), port })
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(formatter, "[{}]:{}", self.host, self.port)
        } else {
            write!(formatter, "{}:{}", self.host, self.port)
        }
    }
}

impl FromStr for Listen {
    type Err = SpecError;

    fn from_str(text: &str) -> Result<Self, SpecError> {
        Self::parse(text, false)
    }
}

impl fmt::Display for Listen {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        std::net::SocketAddr::new(self.address, self.port).fmt(formatter)
    }
}

impl Listen {
    fn parse(text: &str, port_zero_allowed: bool) -> Result<Self, SpecError> {
        let (host, port) = split_host_port(text, port_zero_allowed)?;
        let address = host.parse::<IpAddr>().map_err(|_| SpecError::BadHost)?;
        Ok(Self { address, port })
    }

    /// Like parsing, but accepts port 0: the far side of a remote tunnel then chooses one.
    ///
    /// # Errors
    ///
    /// [`SpecError`] when the text is not `ip:port`.
    pub fn parse_server_side(text: &str) -> Result<Self, SpecError> {
        Self::parse(text, true)
    }

    /// Whether only this computer can reach the address.
    pub fn is_loopback(&self) -> bool {
        self.address.is_loopback()
    }
}

impl Kind {
    /// Where the tunnel listens.
    pub fn listen(&self) -> &Listen {
        match self {
            Kind::Local { listen, .. } | Kind::Dynamic { listen } | Kind::Remote { listen, .. } => listen,
        }
    }

    /// The matching `ssh` option: `-L`, `-D` or `-R`.
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Local { .. } => "-L",
            Kind::Dynamic { .. } => "-D",
            Kind::Remote { .. } => "-R",
        }
    }
}

impl TunnelSpec {
    /// A loopback-only spec with the default connection limit.
    pub fn new(kind: Kind) -> Self {
        Self { kind, allow_external: false, max_connections: DEFAULT_MAX_CONNECTIONS }
    }

    /// Checks the ports, the target host and the loopback rule.
    ///
    /// # Errors
    ///
    /// The first [`SpecError`] found.
    pub fn validate(&self) -> Result<(), SpecError> {
        let listen = self.kind.listen();
        if listen.port == 0 && !matches!(self.kind, Kind::Remote { .. }) {
            return Err(SpecError::BadPort);
        }
        if let Kind::Local { target, .. } | Kind::Remote { target, .. } = &self.kind {
            if target.port == 0 {
                return Err(SpecError::BadPort);
            }
            check_host(&target.host)?;
        }
        if !listen.is_loopback() && !self.allow_external {
            return Err(SpecError::ExternalNotAllowed);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
