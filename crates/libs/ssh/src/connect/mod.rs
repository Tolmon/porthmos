use std::{future::Future, path::PathBuf};

use crate::{Answer, Prompter, Question, Target};
use anyhow::anyhow;
use porthmos_vfs::{Environment, ErrorKind, ProtocolError};
use russh::client::Handle;
use tokio::sync::mpsc;

use crate::{
    certificate,
    client::{self, HostKeyCheck, HostKeyDeclined, HostKeyQuestion, PasswordReply, PorthmosHandler, ServerId},
    discovery::{FALLBACK_USERNAME, identity_path},
    jump::{effective_jump, resolve_chain},
    proxy::{self, Route},
    ssh_config::{self, SshConfigHost},
};

#[derive(Debug, Clone)]
pub struct ConnectOptions {
    pub known_hosts: Option<PathBuf>,
    pub use_agent: bool,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self { known_hosts: None, use_agent: true }
    }
}

pub struct Session {
    handle: Handle<PorthmosHandler>,
    server: ServerId,
    _jumps: Vec<Handle<PorthmosHandler>>,
}

impl Session {
    pub fn handle(&self) -> &Handle<PorthmosHandler> {
        &self.handle
    }

    pub(crate) fn forwards(&self) -> crate::forwards::ForwardRegistry {
        self.server.forwards()
    }

    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    pub fn server_version(&self) -> Option<String> {
        self.server.version()
    }
}

// A plain `.into()` hides the root error from `downcast_ref` on the `source()` chain.
pub(crate) fn cause(error: anyhow::Error) -> Box<dyn std::error::Error + Send + Sync> {
    error.reallocate_into_boxed_dyn_error_without_backtrace()
}

pub(crate) fn connect_error(err: anyhow::Error) -> ProtocolError {
    if err.downcast_ref::<HostKeyDeclined>().is_some() {
        return ProtocolError::new(ErrorKind::Cancelled, "Connection cancelled");
    }
    ProtocolError::new(ErrorKind::Connect, cause(err))
}

pub(crate) async fn answer_host_key_questions<T>(
    connecting: impl Future<Output = T>, asked: &mut mpsc::Receiver<HostKeyQuestion>, prompter: &mut dyn Prompter,
    target: &Target,
) -> T {
    tokio::pin!(connecting);
    loop {
        tokio::select! {
            result = &mut connecting => return result,
            Some(question) = asked.recv() => {
                let HostKeyQuestion { key_type, fingerprint, reply } = question;
                let trust = Question::TrustHostKey {
                    name: target.name.clone(),
                    host: target.host.clone(),
                    port: target.port,
                    key_type,
                    fingerprint,
                };
                let trusted = matches!(prompter.ask(trust).await, Some(Answer::Confirmed));
                let _ = reply.send(trusted);
            }
        }
    }
}

struct Via<'a> {
    handle: &'a Handle<PorthmosHandler>,
    name: &'a str,
}

async fn reach_directly_or_by_proxy(
    target: &Target, route: Option<&Route>, local_user: &str, host_key: HostKeyCheck,
) -> anyhow::Result<(Handle<PorthmosHandler>, ServerId)> {
    let Some(route) = route else {
        return client::connect(host_key).await;
    };
    let local = proxy::Local::detect(local_user);
    let tokens = proxy::Tokens {
        host: &target.host,
        port: target.port,
        user: &target.username,
        name: &target.name,
        local: &local,
    };
    let opened =
        proxy::open_route(route, &tokens).await.map_err(|reason| anyhow!("Couldn't use the proxy: {reason}"))?;
    let diagnostics = opened.diagnostics.clone();
    match client::connect_over(opened.stream, host_key).await {
        Err(error) if error.downcast_ref::<HostKeyDeclined>().is_none() => {
            Err(proxy::explain(diagnostics, error).await)
        }
        other => other,
    }
}

const PASSWORD_ATTEMPTS: u32 = 3;

async fn open(
    target: &Target, via: Option<Via<'_>>, route: Option<&Route>, local_user: &str, prompter: &mut dyn Prompter,
    options: &ConnectOptions,
) -> Result<(Handle<PorthmosHandler>, ServerId), ProtocolError> {
    let (questions, mut asked) = mpsc::channel(1);
    let known_hosts = options.known_hosts.clone().or_else(client::default_known_hosts);
    let host_key = HostKeyCheck::new(&target.host, target.port, known_hosts, questions);
    let connecting = async {
        match via {
            Some(Via { handle, name }) => {
                let channel = handle
                    .channel_open_direct_tcpip(target.host.clone(), u32::from(target.port), "127.0.0.1", 0)
                    .await
                    .map_err(|err| {
                        anyhow!("the jump host {name} refused to forward to {}:{}: {err}", target.host, target.port)
                    })?;
                client::connect_over(channel.into_stream(), host_key).await
            }
            None => reach_directly_or_by_proxy(target, route, local_user, host_key).await,
        }
    };
    let (mut handle, server) =
        answer_host_key_questions(connecting, &mut asked, prompter, target).await.map_err(connect_error)?;

    let home = std::env::home_dir();
    let identity_file = target.option("identity_file").map(|path| identity_path(path, home.as_deref()));
    // A certificate replaces the agent and the key file: each further key is one more failed login.
    let (identity_file, use_agent) = match certificate::load(target)? {
        Some(certificate) => {
            if certificate.log_in(&mut handle, target).await? {
                return Ok((handle, server));
            }
            (None, false)
        }
        None => (identity_file, options.use_agent),
    };
    match client::authenticate_non_interactive(
        &mut handle,
        &target.username,
        identity_file.as_deref(),
        target.password.as_deref(),
        use_agent,
    )
    .await
    {
        Ok(true) => return Ok((handle, server)),
        Ok(false) => {}
        Err(err) => return Err(ProtocolError::new(ErrorKind::Auth, cause(err))),
    }

    for attempt in 0..PASSWORD_ATTEMPTS {
        let question = Question::Password {
            username: target.username.clone(),
            name: target.name.clone(),
            secret: crate::PASSWORD_LABEL,
            retry: attempt > 0,
        };
        let Some(Answer::Password(password)) = prompter.ask(question).await else {
            return Err(ProtocolError::new(ErrorKind::Cancelled, "Connection cancelled"));
        };

        match client::authenticate_password(&mut handle, &target.username, &password).await {
            Ok(PasswordReply::Accepted) => return Ok((handle, server)),
            Ok(PasswordReply::Wrong) => {}
            Ok(PasswordReply::NotTaken) => break,
            Err(err) => return Err(ProtocolError::new(ErrorKind::Auth, cause(err))),
        }
    }
    Err(ProtocolError::new(ErrorKind::AuthRejected, format!("Authentication failed for {}", target.name)))
}

fn jump_targets(target: &Target, hosts: &[SshConfigHost], fallback_user: &str) -> Result<Vec<Target>, ProtocolError> {
    let Some(spec) = effective_jump(target, hosts) else {
        return Ok(Vec::new());
    };
    resolve_chain(spec, hosts, fallback_user).map_err(|reason| {
        ProtocolError::new(ErrorKind::Connect, format!("Can't use the jump host setting \"{spec}\": {reason}"))
    })
}

fn reaching_jump(name: &str, error: ProtocolError) -> ProtocolError {
    match error.kind() {
        ErrorKind::Connect => {
            ProtocolError::new(ErrorKind::Connect, format!("Couldn't reach jump host {name}: {error}"))
        }
        _ => error,
    }
}

async fn connect_through(
    target: &Target, prompter: &mut dyn Prompter, options: &ConnectOptions, hosts: &[SshConfigHost],
    fallback_user: &str,
) -> Result<Session, ProtocolError> {
    let hops = jump_targets(target, hosts, fallback_user)?;
    let refused = |reason: String| ProtocolError::new(ErrorKind::Connect, reason);
    let target_route = proxy::route_for(target, hosts).map_err(refused)?;
    let first_route = match (target_route, hops.first()) {
        (Some(explicit), _) => Some(explicit),
        (None, Some(first_hop)) => proxy::route_for(first_hop, hosts).map_err(refused)?,
        (None, None) => None,
    };
    // So an expired certificate is reported before any server, jump hosts included, is contacted.
    for server in hops.iter().chain([target]) {
        certificate::load(server)?;
    }
    let mut jumps: Vec<Handle<PorthmosHandler>> = Vec::new();
    for hop in &hops {
        let via = jumps
            .last()
            .zip(jumps.len().checked_sub(1).and_then(|index| hops.get(index)))
            .map(|(handle, previous)| Via { handle, name: previous.name.as_str() });
        let route = if jumps.is_empty() { first_route.as_ref() } else { None };
        let (handle, _) = open(hop, via, route, fallback_user, prompter, options)
            .await
            .map_err(|error| reaching_jump(&hop.name, error))?;
        jumps.push(handle);
    }
    let via = jumps.last().zip(hops.last()).map(|(handle, last)| Via { handle, name: last.name.as_str() });
    let route = if hops.is_empty() { first_route.as_ref() } else { None };
    let (handle, server) = open(target, via, route, fallback_user, prompter, options).await?;
    Ok(Session { handle, server, _jumps: jumps })
}

pub async fn connect(
    target: &Target, prompter: &mut dyn Prompter, options: &ConnectOptions,
) -> Result<Session, ProtocolError> {
    let environment = Environment::from_process();
    let hosts = ssh_config::load(environment.home.as_deref()).unwrap_or_default();
    let fallback_user = environment.user.unwrap_or_else(|| FALLBACK_USERNAME.to_string());
    connect_through(target, prompter, options, &hosts, &fallback_user).await
}

/// Checks that the server takes the target's certificate, on a new connection that is closed again. Call it right
/// after changing which certificates a server trusts, such as with the `ssh-ca` blueprint, and undo the change if it
/// fails. Keep the connection that made the change open until then, and undo through it.
///
/// The certificate is offered once, and no other key: one failed login is too few for OpenSSH's `PerSourcePenalties`
/// to block the address, though several failed tests in quick succession add up. After a refusal the same certificate
/// is not offered again, so test again with a new one.
pub async fn test_certificate_login(
    target: &Target, prompter: &mut dyn Prompter, options: &ConnectOptions,
) -> Result<(), ProtocolError> {
    // Without one, a password or another key would pass for the certificate.
    if target.option("certificate_file").is_none() {
        let message = format!("Can't test a certificate login to {}: no certificate is set", target.name);
        return Err(ProtocolError::new(ErrorKind::Auth, message));
    }
    connect(target, prompter, options).await.map(drop)
}

#[cfg(test)]
mod tests;
