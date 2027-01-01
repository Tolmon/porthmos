use std::{sync::Arc, time::Duration};

use porthmos_ca::CaKey;
use porthmos_core::{Passphrase, Severity, i18n};
use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Trail, tasks::Scope};
use porthmos_protocol::Target;
use porthmos_ssh::{ConnectOptions, test_certificate_login};

use crate::{
    CaCommand, CaState, Done, HandedCertificate, ID, Revocation, ServerResult, TrustRequest,
    store::{Holder, Server, Store, own_user},
    trust::{
        Cleaned, Cleanup, Kept, Trust, TrustError, clean_server, key_line, listed, record_revoked, revoke_server,
        trust_server,
    },
};

/// The test certificate is used at once.
const TEST_LIFETIME: Duration = Duration::from_secs(5 * 60);

/// The engine half of the certificate authority feature.
pub struct CaFeature {
    store: Store,
    busy: bool,
    problem: Option<String>,
    handed: Option<HandedCertificate>,
    revocation: Option<Revocation>,
}

/// An open connection to a server.
struct Link {
    exec: Arc<dyn Exec>,
    target: Target,
    trail: Trail,
}

impl CaFeature {
    pub fn new(paths: &porthmos_core::Paths) -> Self {
        let store = Store::new(&paths.config_dir, &paths.state_dir);
        Self { store, busy: false, problem: None, handed: None, revocation: None }
    }

    fn publish(&self, context: &Context<'_>) {
        // shortcut: an unreadable record shows as empty here; issuing and revoking report it.
        let mut servers: Vec<String> = self.store.servers().unwrap_or_default().iter().map(label).collect();
        servers.dedup();
        let state = CaState {
            public_key: self.store.public_key(),
            certificate: self.store.current_certificate(),
            identity_file: self.store.device_key().display().to_string(),
            certificate_file: self.store.certificate().display().to_string(),
            handed: self.handed.clone(),
            busy: self.busy,
            revoked: self.store.revoked().unwrap_or_default(),
            servers,
            revocation: self.revocation.clone(),
            problem: self.problem.clone(),
        };
        context.emit(ID, state);
    }

    /// Runs `work` as the one operation in progress; its result comes back as [`CaCommand::Finished`].
    fn start(&mut self, context: &Context<'_>, work: impl Future<Output = Result<Done, String>> + Send + 'static) {
        self.busy = true;
        self.problem = None;
        self.handed = None;
        let outbox = context.outbox();
        context.tasks().spawn("certificate authority", Scope::Background, move |_| async move {
            outbox(Envelope::new(ID, CaCommand::Finished(work.await)));
        });
        self.publish(context);
    }

    /// The open SSH connection to a server, if there is one.
    fn link(context: &Context<'_>, connection: &str) -> Option<Link> {
        let id = context.usable_session_for(connection)?;
        context.session(id).filter(|session| !session.container)?;
        let exec = context.capability::<Arc<dyn Exec>>(id)?;
        let target = context.capability::<Target>(id)?;
        Some(Link { exec, target, trail: context.trail(id) })
    }

    fn trust(&mut self, context: &Context<'_>, request: TrustRequest) {
        let Some(link) = Self::link(context, &request.connection) else {
            self.problem = Some(i18n::text_with("ca.not_connected", &[("name", &request.connection)]));
            return self.publish(context);
        };
        let store = self.store.clone();
        self.start(context, trust(store, link, request));
    }

    fn revoke(&mut self, context: &Context<'_>, passphrase: Passphrase, user: String, device: Option<String>) {
        let servers = match self.store.servers() {
            Ok(servers) => servers,
            Err(error) => {
                self.problem = Some(format!("{error:#}"));
                return self.publish(context);
            }
        };
        // One push per server: the list is for all its accounts.
        let mut seen = Vec::new();
        let links = servers.into_iter().filter(|server| {
            let key = (server.connection.clone(), server.host.clone(), server.port);
            let new = !seen.contains(&key);
            seen.push(key);
            new
        });
        let links: Vec<_> = links
            .map(|server| {
                let link = Self::link(context, &server.connection)
                    .filter(|link| link.target.host == server.host && link.target.port == server.port);
                (server, link)
            })
            .collect();
        let store = self.store.clone();
        self.start(context, revoke(store, passphrase, user, device, links));
    }
}

fn label(server: &Server) -> String {
    format!("{} ({})", server.connection, server.host)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Result<T, String> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(|error| format!("{error:#}")),
        Err(error) => Err(error.to_string()),
    }
}

/// Answers nothing: a test login must not be saved by a password or a new host key.
struct Silent;

#[porthmos_vfs::async_trait]
impl porthmos_ssh::Prompter for Silent {
    async fn ask(&mut self, _question: porthmos_ssh::Question) -> Option<porthmos_ssh::Answer> {
        None
    }
}

/// The session's target, logging in to `account` with the certificate alone.
fn test_target(target: Target, account: &str, store: &Store) -> porthmos_ssh::Target {
    let Target { name, host, port, mut options, .. } = target;
    options.insert("identity_file".to_string(), store.device_key().display().to_string());
    options.insert("certificate_file".to_string(), store.test_certificate().display().to_string());
    porthmos_ssh::Target { name, host, port, username: account.to_string(), password: None, options }
}

/// Signs the certificate of one test login as `user`, for this desktop's key, and returns the CA's public key. A
/// revoked user can still be named: the serial is new and the certificate never leaves this computer.
fn test_certificate(store: &Store, ca: &CaKey, user: String) -> anyhow::Result<String> {
    let holder = Holder { public_key: Some(store.device_public_key()?), user, device: "trust-test".into() };
    // Roles open no account; the CA wants one.
    store.sign(ca, &holder, &["viewer".into()], TEST_LIFETIME, Some(&store.test_certificate()))?;
    Ok(ca.public_key()?)
}

async fn test_login(target: porthmos_ssh::Target) -> Result<(), String> {
    let options = ConnectOptions { known_hosts: None, use_agent: false };
    test_certificate_login(&target, &mut Silent, &options).await.map_err(|error| error.to_string())
}

fn remove_test_certificate(store: &Store) {
    if let Err(error) = std::fs::remove_file(store.test_certificate()) {
        tracing::warn!("can't remove the test certificate: {error}");
    }
}

async fn trust(store: Store, link: Link, request: TrustRequest) -> Result<Done, String> {
    let TrustRequest { connection, account, users, recovery_key, passphrase } = request;
    let Link { exec, target, trail } = link;
    let me = own_user();
    // The test logs in as one of the listed users: the owner when they are one.
    let user = if users.contains(&me) { me.clone() } else { users.first().cloned().unwrap_or_default() };
    let server = Server {
        connection: connection.clone(),
        host: target.host.clone(),
        port: target.port,
        account: account.clone(),
        user: user.clone(),
    };
    let signer = store.clone();
    // Signed before the server is touched, so a wrong passphrase or a full disk changes nothing there.
    let (ca_key, serials) = blocking(move || {
        let ca = signer.unlock(passphrase.as_str())?;
        signer.name_current_certificate(&ca)?;
        // A server set up now refuses what was revoked before.
        let serials = signer.revoked_serials()?;
        Ok((test_certificate(&signer, &ca, user)?, serials))
    })
    .await?;
    let ca_key = key_line(&ca_key).ok_or_else(|| i18n::text("ca.bad_key"))?;
    let recovery_key = key_line(&recovery_key).ok_or_else(|| i18n::text("ca.bad_key"))?;
    let trust = Trust {
        ca_key: &ca_key,
        recovery_key: &recovery_key,
        account: &account,
        users: &users,
        me: &me,
        serials: &serials,
    };
    let outcome = trust_server(exec.as_ref(), &trust, test_login(test_target(target, &account, &store))).await;
    remove_test_certificate(&store);
    // Listed when the server trusts the authority now, or may still: revocations are sent to the listed ones.
    if matches!(outcome, Ok(_) | Err(TrustError::NotUndone(_))) {
        let remembering = store.clone();
        blocking(move || remembering.remember_server(&server)).await?;
    }
    trail("ssh_ca.trust", outcome.is_ok(), &format!("account={account} users={}", users.join(",")));
    match outcome {
        Ok(moved) => {
            let mut notice = i18n::text_with("ca.trusted", &[("name", &connection), ("account", &account)]);
            if !moved.is_empty() {
                let accounts = moved.join(", ");
                notice.push(' ');
                notice.push_str(&i18n::text_with("ca.moved", &[("accounts", &accounts), ("user", &me)]));
            }
            Ok(Done { notice, handed: None, revocation: None })
        }
        Err(error) => Err(explain(error)),
    }
}

fn explain(error: TrustError) -> String {
    match error {
        TrustError::OtherAuthority => i18n::text("ca.other_authority"),
        TrustError::Pending => i18n::text("ca.pending"),
        TrustError::NotTrusted => i18n::text("ca.not_trusted"),
        TrustError::Undone(why) => i18n::text_with("ca.undone", &[("why", &why)]),
        TrustError::NotUndone(why) => i18n::text_with("ca.not_undone", &[("why", &why)]),
    }
}

/// Records the revocation, which stops issuing at once, then tells each server in turn.
async fn revoke(
    store: Store, passphrase: Passphrase, user: String, device: Option<String>, links: Vec<(Server, Option<Link>)>,
) -> Result<Done, String> {
    let who = device.as_ref().map_or_else(|| user.clone(), |device| format!("{user}/{device}"));
    let signer = store.clone();
    // A whole user loses their place on the servers too; a device only its certificates.
    let whole = device.is_none().then(|| user.clone());
    let (ca, serials, revoked) = blocking(move || {
        // The passphrase first: a wrong one records nothing.
        let ca = signer.unlock(passphrase.as_str())?;
        signer.revoke(&user, device.as_deref())?;
        Ok((Arc::new(ca), signer.revoked_serials()?, signer.revoked()?))
    })
    .await?;
    let revocation = Revoking { store, ca, serials, revoked, whole };
    let mut servers = Vec::new();
    for (server, link) in links {
        let mut result = ServerResult { server: label(&server), problem: None, done: Vec::new(), unfinished: None };
        match link {
            None => result.problem = Some(i18n::text_with("ca.not_connected", &[("name", &server.connection)])),
            Some(link) => revocation.on(&server, link, &mut result).await,
        }
        servers.push(result);
    }
    let reached = servers.iter().filter(|server| server.problem.is_none()).count().to_string();
    let total = servers.len().to_string();
    let notice = i18n::text_with("ca.revoked", &[("name", &who), ("reached", &reached), ("total", &total)]);
    Ok(Done { notice, handed: None, revocation: Some(Revocation { who, servers }) })
}

/// What every server is told.
struct Revoking {
    store: Store,
    ca: Arc<CaKey>,
    serials: Vec<u64>,
    /// Users and devices, as [`Store::revoked`] lists them.
    revoked: Vec<String>,
    whole: Option<String>,
}

impl Revoking {
    async fn on(&self, server: &Server, link: Link, result: &mut ServerResult) {
        let Link { exec, target, trail } = link;
        let login = target.username.clone();
        let (pushed, ca_key) = match self.push(server, exec.as_ref(), target).await {
            Ok(pushed) => pushed,
            Err(problem) => (Err(problem), String::new()),
        };
        trail("ssh_ca.revoke", pushed == Ok(true), &format!("serials={}", self.serials.len()));
        match pushed {
            Ok(true) => {}
            // Nobody to log in as there, but sessions may still be open.
            Ok(false) => result.problem = Some(i18n::text("ca.not_sent")),
            Err(problem) => {
                result.problem = Some(problem);
                return;
            }
        }
        let cleanup = Cleanup { ca_key: &ca_key, serials: &self.serials, user: self.whole.as_deref(), login: &login };
        let cleaned = clean_server(exec.as_ref(), &cleanup).await;
        let summary = cleaned.as_ref().map_or_else(
            |_| String::new(),
            |c| format!("sessions={} accounts={} ungrouped={}", c.ended, c.removed.join(","), c.ungrouped.join(",")),
        );
        trail("ssh_ca.cleanup", cleaned.is_ok(), &summary);
        match cleaned {
            Ok(cleaned) => result.done = describe(&cleaned),
            Err(why) => result.unfinished = Some(why),
        }
    }

    /// Puts the serials on the server's list; `false` when they could only be saved for later. Also returns the CA's
    /// public key.
    async fn push(
        &self, server: &Server, exec: &dyn Exec, target: Target,
    ) -> Result<(Result<bool, String>, String), String> {
        let listed = listed(exec).await.map_err(explain)?;
        // Once the last user is removed no certificate is accepted there.
        let nobody = listed.as_ref().is_some_and(Vec::is_empty);
        let (account, user) = test_as(&listed.unwrap_or_default(), server, &self.revoked)
            .unwrap_or_else(|| (server.account.clone(), server.user.clone()));
        let (signer, ca) = (self.store.clone(), self.ca.clone());
        let ca_key = blocking(move || test_certificate(&signer, &ca, user)).await?;
        let ca_key = key_line(&ca_key).ok_or_else(|| i18n::text("ca.bad_key"))?;
        let outcome = if nobody {
            record_revoked(exec, &ca_key, &self.serials).await.map(|()| false)
        } else {
            let login = test_login(test_target(target, &account, &self.store));
            revoke_server(exec, &ca_key, &self.serials, login).await.map(|()| true)
        }
        .map_err(explain);
        remove_test_certificate(&self.store);
        Ok((outcome, ca_key))
    }
}

/// The account and user of the test login: one the server still accepts, since a revoked user's name is removed
/// after the first time. Someone not revoked, then the account the server is listed by, then this computer's user.
fn test_as(listed: &[(String, String)], server: &Server, revoked: &[String]) -> Option<(String, String)> {
    let me = own_user();
    listed
        .iter()
        .filter_map(|(account, line)| Some((account, line.strip_prefix(porthmos_ca::USER_PREFIX)?)))
        .min_by_key(|(account, user)| {
            let gone = revoked.iter().any(|entry| entry == user);
            (gone, **account != server.account, *user != me, *user != server.user)
        })
        .map(|(account, user)| (account.clone(), user.to_string()))
}

fn describe(cleaned: &Cleaned) -> Vec<String> {
    let Cleaned { ended, removed, ungrouped, kept } = cleaned;
    let mut done = vec![i18n::text_with("ca.ended", &[("count", &ended.to_string())])];
    if !removed.is_empty() {
        done.push(i18n::text_with("ca.removed", &[("accounts", &removed.join(", "))]));
    }
    if !ungrouped.is_empty() {
        done.push(i18n::text_with("ca.ungrouped", &[("accounts", &ungrouped.join(", "))]));
    }
    done.extend(kept.iter().map(|(account, why)| {
        let key = match why {
            Kept::Shared => "ca.kept_shared",
            Kept::Root => "ca.kept_root",
            Kept::Login => "ca.kept_login",
            Kept::LastOwner => "ca.kept_owner",
        };
        i18n::text_with(key, &[("account", account)])
    }));
    done
}

impl Feature for CaFeature {
    fn id(&self) -> FeatureId {
        ID
    }

    fn started(&mut self, context: &Context<'_>) {
        self.publish(context);
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        let Ok(command) = command.take::<CaCommand>() else {
            return;
        };
        if let CaCommand::Finished(result) = command {
            self.busy = false;
            match result {
                Ok(done) => {
                    self.handed = done.handed;
                    let missed = done
                        .revocation
                        .iter()
                        .flat_map(|r| &r.servers)
                        .any(|server| server.problem.is_some() || server.unfinished.is_some());
                    self.revocation = done.revocation.or(self.revocation.take());
                    if missed {
                        context.report(Severity::Warning, done.notice);
                    } else {
                        context.info(done.notice);
                    }
                }
                Err(problem) => {
                    // The problem may quote the server, so only that there is one is reported.
                    context.report(Severity::Error, i18n::text("ca.failed"));
                    self.problem = Some(problem);
                }
            }
            return self.publish(context);
        }
        if self.busy {
            return context.report(Severity::Warning, i18n::text("ca.busy"));
        }
        let store = self.store.clone();
        match command {
            CaCommand::Create { passphrase } => self.start(context, async move {
                blocking(move || store.create(passphrase.as_str())).await?;
                Ok(Done { notice: i18n::text("ca.created"), handed: None, revocation: None })
            }),
            CaCommand::Issue { passphrase, holder, roles, hours } => self.start(context, async move {
                let lifetime = Duration::from_secs(hours.saturating_mul(3600));
                blocking(move || {
                    let ca = store.unlock(passphrase.as_str())?;
                    let own = store.certificate();
                    let into = holder.public_key.is_none().then_some(own.as_path());
                    let issued = store.issue(&ca, &holder, &roles, lifetime, into)?;
                    let notice = i18n::text_with("ca.issued", &[("serial", &issued.serial.to_string())]);
                    let handed = holder
                        .public_key
                        .map(|_| HandedCertificate { user: holder.user, certificate: issued.certificate });
                    Ok(Done { notice, handed, revocation: None })
                })
                .await
            }),
            CaCommand::Trust(request) => self.trust(context, *request),
            CaCommand::Revoke { passphrase, user, device } => self.revoke(context, passphrase, user, device),
            CaCommand::Finished(_) => {}
        }
    }
}

#[cfg(test)]
mod tests;
