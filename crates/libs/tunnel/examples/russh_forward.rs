//! `ssh -L` over russh: `russh_forward USER HOST:PORT KEY_FILE LISTEN TARGET`, for example
//! `russh_forward me server:22 ~/.ssh/id_ed25519 127.0.0.1:8080 localhost:80`.
//!
//! The server must already be in `~/.ssh/known_hosts`, and the key must have no passphrase.

use std::{sync::Arc, time::Duration};

use porthmos_tunnel::{
    Endpoint, ErrorKind, ForwardStream, Kind, PortForwarder, ProtocolError, RunningTunnel, TunnelSpec, async_trait,
};
use russh::{
    client::{self, AuthResult, Handle},
    keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate, check_known_hosts, load_secret_key},
};

struct Server(Endpoint);

impl client::Handler for Server {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, russh::Error> {
        // Anything but a key already on record for this host is refused.
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else { return Ok(false) };
        Ok(check_known_hosts(&self.0.host, self.0.port, key)?)
    }
}

struct Ssh(Handle<Server>);

#[async_trait]
impl PortForwarder for Ssh {
    async fn connect(&self, host: &str, port: u16) -> Result<ForwardStream, ProtocolError> {
        match self.0.channel_open_direct_tcpip(host, u32::from(port), "127.0.0.1", 0).await {
            Ok(channel) => Ok(Box::new(channel.into_stream())),
            Err(error) => Err(ProtocolError::new(ErrorKind::Connect, error.to_string())),
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [user, server, key_file, listen, target] = arguments.as_slice() else {
        return Err("usage: russh_forward USER HOST:PORT KEY_FILE LISTEN TARGET".into());
    };
    let server: Endpoint = server.parse()?;
    let spec = TunnelSpec::new(Kind::Local { listen: listen.parse()?, target: target.parse()? });

    let address = (server.host.clone(), server.port);
    let mut handle = client::connect(Arc::new(client::Config::default()), address, Server(server)).await?;
    let hash = handle.best_supported_rsa_hash().await?.flatten();
    let key = PrivateKeyWithHashAlg::new(Arc::new(load_secret_key(key_file, None)?), hash);
    if !matches!(handle.authenticate_publickey(user, key).await?, AuthResult::Success) {
        return Err("the server refused the key".into());
    }

    let tunnel = RunningTunnel::start(&spec, Arc::new(Ssh(handle))).await?;
    println!("listening on {}; Ctrl-C to stop", tunnel.local_addr());
    loop {
        tokio::time::sleep(Duration::from_secs(10)).await;
        println!("{:?}", tunnel.stats());
    }
}
