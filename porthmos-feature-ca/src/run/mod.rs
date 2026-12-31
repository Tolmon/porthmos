use std::{sync::Arc, time::Duration};

use porthmos_core::{Severity, i18n};
use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Trail, tasks::Scope};
use porthmos_protocol::Target;
use porthmos_ssh::{ConnectOptions, test_certificate_login};

use crate::{
    CaCommand, CaState, ID, TrustRequest,
    store::Store,
    trust::{Trust, TrustError, key_line, trust_server},
};

/// The test certificate is used at once.
const TEST_LIFETIME: Duration = Duration::from_secs(5 * 60);

/// The engine half of the certificate authority feature.
pub struct CaFeature {
    store: Store,
    busy: bool,
    problem: Option<String>,
}

impl CaFeature {
    pub fn new(paths: &porthmos_core::Paths) -> Self {
        Self { store: Store::new(&paths.config_dir, &paths.state_dir), busy: false, problem: None }
    }

    fn publish(&self, context: &Context<'_>) {
        let state = CaState {
            public_key: self.store.public_key(),
            certificate: self.store.current_certificate(),
            identity_file: self.store.device_key().display().to_string(),
            certificate_file: self.store.certificate().display().to_string(),
            busy: self.busy,
            problem: self.problem.clone(),
        };
        context.emit(ID, state);
    }

    /// Runs `work` as the one operation in progress; its result comes back as [`CaCommand::Finished`].
    fn start(&mut self, context: &Context<'_>, work: impl Future<Output = Result<String, String>> + Send + 'static) {
        self.busy = true;
        self.problem = None;
        let outbox = context.outbox();
        context.tasks().spawn("certificate authority", Scope::Background, move |_| async move {
            outbox(Envelope::new(ID, CaCommand::Finished(work.await)));
        });
        self.publish(context);
    }

    fn trust(&mut self, context: &Context<'_>, request: TrustRequest) {
        let session = context.usable_session_for(&request.connection);
        let server = session.filter(|&id| context.session(id).is_some_and(|session| !session.container));
        let found = server
            .and_then(|id| Some((id, context.capability::<Arc<dyn Exec>>(id)?, context.capability::<Target>(id)?)));
        let Some((session, exec, target)) = found else {
            self.problem = Some(i18n::text_with("ca.not_connected", &[("name", &request.connection)]));
            return self.publish(context);
        };
        let trail = context.trail(session);
        let store = self.store.clone();
        self.start(context, trust(store, exec, target, request, trail));
    }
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

async fn trust(
    store: Store, exec: Arc<dyn Exec>, target: Target, request: TrustRequest, trail: Trail,
) -> Result<String, String> {
    let TrustRequest { connection, account, roles, recovery_key, passphrase } = request;
    let (signer, wanted) = (store.clone(), roles.clone());
    // Signed before the server is touched, so a wrong passphrase or a full disk changes nothing there.
    let ca_key = blocking(move || {
        let ca = signer.unlock(passphrase.as_str())?;
        let public_key = ca.public_key()?;
        signer.issue(&ca, &wanted, TEST_LIFETIME, &signer.test_certificate())?;
        Ok(public_key)
    })
    .await?;
    let ca_key = key_line(&ca_key).ok_or_else(|| i18n::text("ca.bad_key"))?;
    let recovery_key = key_line(&recovery_key).ok_or_else(|| i18n::text("ca.bad_key"))?;
    let server = Trust { ca_key: &ca_key, recovery_key: &recovery_key, account: &account, roles: &roles };
    let target = test_target(target, &account, &store);
    let options = ConnectOptions { known_hosts: None, use_agent: false };
    let outcome = trust_server(exec.as_ref(), &server, async {
        test_certificate_login(&target, &mut Silent, &options).await.map_err(|error| error.to_string())
    })
    .await;
    if let Err(error) = std::fs::remove_file(store.test_certificate()) {
        tracing::warn!("can't remove the test certificate: {error}");
    }
    trail("ssh_ca.trust", outcome.is_ok(), &format!("account={account} roles={}", roles.join(",")));
    match outcome {
        Ok(()) => Ok(i18n::text_with("ca.trusted", &[("name", &connection), ("account", &account)])),
        Err(TrustError::OtherAuthority) => Err(i18n::text("ca.other_authority")),
        Err(TrustError::Pending) => Err(i18n::text("ca.pending")),
        Err(TrustError::Undone(why)) => Err(i18n::text_with("ca.undone", &[("why", &why)])),
        Err(TrustError::NotUndone(why)) => Err(i18n::text_with("ca.not_undone", &[("why", &why)])),
    }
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
                Ok(notice) => context.info(notice),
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
                Ok(i18n::text("ca.created"))
            }),
            CaCommand::Issue { passphrase, roles, hours } => self.start(context, async move {
                let lifetime = Duration::from_secs(hours.saturating_mul(3600));
                let serial = blocking(move || {
                    let ca = store.unlock(passphrase.as_str())?;
                    Ok(store.issue(&ca, &roles, lifetime, &store.certificate())?.serial)
                })
                .await?;
                Ok(i18n::text_with("ca.issued", &[("serial", &serial.to_string())]))
            }),
            CaCommand::Trust(request) => self.trust(context, *request),
            CaCommand::Finished(_) => {}
        }
    }
}

#[cfg(test)]
mod tests;
