//! Sign-in, the downloaded runtime and the shared sessions for GitHub Copilot.

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use porthmos_provider::{
    CopilotEndpoints, CopilotProvider, CopilotSessions, ErrorKind, Provider, ProviderError, ProviderId, ProviderKind,
    SdkRuntime, SdkSettings, Secret, SignInError, begin_device_sign_in, finish_device_sign_in,
};
use porthmos_update::{Pinned, PinnedError, install_pinned, pinned_program, remove_pinned, running_target};
use tokio::sync::oneshot;

use super::providers::account;
use crate::{
    Message, Severity,
    copilot_runtime::pin_for,
    engine::{Engine, Event, SignInUrl},
    i18n,
    tasks::Scope,
};

/// The GitHub OAuth app registered for Porthmos, with device flow enabled. It is not a secret.
const CLIENT_ID: &str = "Ov23lioEdfzE8VC3rf8W";
const SCOPE: &str = "read:user";
/// Where `install_pinned` downloads to, inside the folder it is given.
const PARTIAL: &str = ".partial";

/// Marks `folder` as used by this instance, after clearing what an earlier run left there.
fn claim(folder: &Path) -> Option<File> {
    std::fs::create_dir_all(folder).ok()?;
    let lock = File::options().create(true).truncate(false).write(true).open(folder.join("in-use")).ok()?;
    // Only an instance that is alone may clear: the runtime keeps transcripts, and none is wanted from an earlier run.
    if lock.try_lock().is_ok() {
        let _ = std::fs::remove_dir_all(folder.join("state"));
        let _ = lock.unlock();
    }
    lock.lock_shared().ok()?;
    Some(lock)
}

struct Running {
    token: String,
    runtime: Arc<SdkRuntime>,
    sessions: Arc<CopilotSessions>,
}

/// One runtime and its sessions, shared by every turn made with the same token.
pub(crate) struct CopilotHub {
    folder: PathBuf,
    pin: Mutex<Option<Pinned<'static>>>,
    running: Mutex<Option<Running>>,
    /// Held while the runtime folder is written or removed.
    installing: tokio::sync::Mutex<()>,
    /// Locked, shared, for as long as this instance lives.
    in_use: OnceLock<Option<File>>,
}

impl CopilotHub {
    fn new(state_dir: &Path) -> Self {
        let folder = state_dir.join("copilot");
        let hub = Self {
            folder,
            pin: Mutex::new(pin_for(running_target())),
            running: Mutex::new(None),
            installing: tokio::sync::Mutex::new(()),
            in_use: OnceLock::new(),
        };
        // Without a folder there is nothing to clear, and starting Porthmos must not create one.
        if hub.folder.is_dir() {
            hub.claim();
        }
        hub
    }

    fn claim(&self) {
        self.in_use.get_or_init(|| claim(&self.folder));
    }

    /// Returns `None` when `cancelled` fired first.
    async fn install(
        &self, pin: &Pinned<'static>, cancelled: &mut oneshot::Receiver<()>,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Option<Result<(), PinnedError>> {
        let _one = tokio::select! {
            _ = &mut *cancelled => return None,
            one = self.installing.lock() => one,
        };
        // A cancelled install that was already unpacking has finished the job.
        if self.program().is_some() {
            return Some(Ok(()));
        }
        let folder = self.runtime_folder();
        let (never, fetched) = (AtomicBool::new(false), AtomicBool::new(false));
        let mut watched = |done: u64, total: u64| {
            fetched.store(done == total, Ordering::Relaxed);
            progress(done, total);
        };
        let mut install = Box::pin(install_pinned(&folder, pin, "Porthmos", true, &never, &mut watched));
        tokio::select! {
            outcome = &mut install => Some(outcome.map(drop)),
            _ = cancelled => {
                if fetched.load(Ordering::Relaxed) {
                    // Dropping would not stop the thread that unpacks, so keep the lock until it ends.
                    let _ = install.await;
                } else {
                    // A stalled download never looks at a cancel flag, so drop it and tidy up here.
                    drop(install);
                    let _ = std::fs::remove_dir_all(folder.join(PARTIAL));
                }
                None
            }
        }
    }

    fn pin(&self) -> Option<Pinned<'static>> {
        *self.pin.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn runtime_folder(&self) -> PathBuf {
        self.folder.join("runtime")
    }

    fn program(&self) -> Option<PathBuf> {
        pinned_program(&self.runtime_folder(), &self.pin()?)
    }

    pub(crate) fn provider(&self, token: Secret) -> Result<Arc<dyn Provider>, ProviderError> {
        // Not Auth: that would forget a token that is still good, for example after an update that pins a newer runtime.
        let program = self.program().ok_or_else(|| {
            ProviderError::new(ErrorKind::InvalidRequest, None, i18n::text("agent.copilot_no_program"))
        })?;
        self.claim();
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let sessions = match running.as_ref().filter(|running| running.token == token.expose()) {
            Some(running) => running.sessions.clone(),
            None => {
                let runtime = Arc::new(SdkRuntime::new(SdkSettings {
                    program,
                    state_folder: self.folder.join("state"),
                    working_folder: self.folder.join("work"),
                    token: token.clone(),
                }));
                let sessions = Arc::new(CopilotSessions::new(runtime.clone()));
                *running = Some(Running { token: token.expose().to_string(), runtime, sessions: sessions.clone() });
                sessions
            }
        };
        Ok(Arc::new(CopilotProvider::new(sessions)))
    }

    /// Removes what the runtime wrote about conversations, unless another instance is using the folder.
    pub(crate) async fn forget_transcripts(&self) {
        self.stop().await;
        let Some(Some(lock)) = self.in_use.get() else {
            return;
        };
        let _ = lock.unlock();
        if lock.try_lock().is_ok() {
            if let Err(error) = std::fs::remove_dir_all(self.folder.join("state"))
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("couldn't remove Copilot's transcripts: {error}");
            }
            let _ = lock.unlock();
        }
        let _ = lock.lock_shared();
    }

    async fn stop(&self) {
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(running) = running {
            running.runtime.shutdown().await;
        }
    }
}

pub(crate) struct CopilotRun {
    pub(crate) hub: Arc<CopilotHub>,
    endpoints: CopilotEndpoints,
    client_id: String,
    /// Dropping it stops the sign-in that is waiting.
    signing_in: Option<oneshot::Sender<()>>,
}

impl CopilotRun {
    pub(crate) fn new(state_dir: &Path) -> Self {
        Self {
            hub: Arc::new(CopilotHub::new(state_dir)),
            endpoints: CopilotEndpoints::default(),
            client_id: CLIENT_ID.to_string(),
            signing_in: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn runtime_folder(&self) -> PathBuf {
        self.hub.runtime_folder()
    }
}

fn failure(error: &SignInError) -> Message {
    Message::new(match error {
        SignInError::Denied | SignInError::PlanNotAllowed => i18n::text("copilot.denied"),
        SignInError::TimedOut => i18n::text("copilot.timed_out"),
        SignInError::Network => i18n::text("copilot.network"),
        SignInError::Incomplete => i18n::text("copilot.incomplete"),
        SignInError::Rejected(code) => i18n::text_with("copilot.rejected", &[("reason", code)]),
    })
}

fn provider_id() -> ProviderId {
    ProviderKind::Copilot.into()
}

impl Engine {
    pub(crate) fn copilot_sign_in(&mut self, download_confirmed: bool) {
        let copilot = &mut self.agent_run.copilot;
        let (hub, endpoints, client_id) = (copilot.hub.clone(), copilot.endpoints.clone(), copilot.client_id.clone());
        let refused = |key: &str| Event::CopilotSignInEnded { error: Some(Message::new(i18n::text(key))) };
        if client_id.is_empty() {
            return self.emit(refused("copilot.no_client_id"));
        }
        let Some(pin) = hub.pin() else {
            return self.emit(refused("copilot.unsupported"));
        };
        let missing = hub.program().is_none();
        if missing && !download_confirmed {
            return self.emit(Event::CopilotNeedsDownload { bytes: pin.bytes });
        }
        let (keep, cancelled) = oneshot::channel();
        self.agent_run.copilot.signing_in = Some(keep);
        let (events, secrets, reporter) = (self.events.clone(), self.secrets.clone(), self.reporter.clone());
        self.tasks.spawn("copilot-sign-in", Scope::Background, move |_| async move {
            let mut cancelled = cancelled;
            if missing {
                let mut shown = u64::MAX;
                let mut progress = |done: u64, total: u64| {
                    let percent = done * 100 / total.max(1);
                    if percent != shown {
                        shown = percent;
                        let _ = events.send(Event::CopilotDownload { done, total });
                    }
                };
                match hub.install(&pin, &mut cancelled, &mut progress).await {
                    None => return,
                    Some(Ok(())) => {}
                    Some(Err(error)) => {
                        let reason = error.to_string();
                        let text = i18n::text_with("copilot.download_failed", &[("reason", &reason)]);
                        let _ = events.send(Event::CopilotSignInEnded { error: Some(Message::new(text)) });
                        return;
                    }
                }
            }
            let attempt = async {
                let code = begin_device_sign_in(&endpoints, &client_id, SCOPE).await.map_err(|e| failure(&e))?;
                let _ = events.send(Event::CopilotSignInStarted {
                    code: SignInUrl::new(code.user_code.clone()),
                    url: SignInUrl::new(code.verification_uri.clone()),
                });
                finish_device_sign_in(&endpoints, &client_id, &code).await.map_err(|e| failure(&e))
            };
            let outcome = tokio::select! {
                _ = cancelled => return,
                outcome = attempt => outcome,
            };
            let token = match outcome {
                Ok(token) => token,
                Err(error) => {
                    let _ = events.send(Event::CopilotSignInEnded { error: Some(error) });
                    return;
                }
            };
            let account = account(&provider_id());
            let session_only = match secrets.save(&account, token.expose()).await {
                Ok(true) => {
                    secrets.uncache(&account);
                    false
                }
                Ok(false) => true,
                Err(error) => {
                    tracing::warn!("saving the Copilot sign-in to the system keyring failed: {error}");
                    reporter.report(Severity::Warning, i18n::text("copilot.not_saved"));
                    true
                }
            };
            let _ = events.send(Event::CopilotSignInEnded { error: None });
            let _ = events.send(Event::ProviderKeySaved { provider: provider_id(), session_only });
        });
    }

    pub(crate) fn copilot_cancel(&mut self) {
        self.agent_run.copilot.signing_in = None;
    }

    /// Also used when GitHub rejects the token.
    pub(crate) fn copilot_sign_out(&mut self, remove_runtime: bool) {
        self.agent_run.copilot.signing_in = None;
        let hub = self.agent_run.copilot.hub.clone();
        let (events, secrets, reporter) = (self.events.clone(), self.secrets.clone(), self.reporter.clone());
        self.tasks.spawn("copilot-sign-out", Scope::Background, move |_| async move {
            hub.stop().await;
            let account = account(&provider_id());
            secrets.uncache(&account);
            if let Err(error) = secrets.forget(&account, true).await {
                let (name, cause) = (provider_id().to_string(), error.to_string());
                let text = i18n::text_with("keyring.remove_failed", &[("name", &name), ("cause", &cause)]);
                reporter.report(Severity::Warning, text);
            }
            let _ = std::fs::remove_dir_all(hub.folder.join("state"));
            if remove_runtime {
                let _one = hub.installing.lock().await;
                if let Err(error) = remove_pinned(&hub.runtime_folder()) {
                    tracing::warn!("removing the Copilot runtime failed: {error}");
                }
            }
            let _ = events.send(Event::ProviderKeySaved { provider: provider_id(), session_only: false });
        });
    }

    #[cfg(test)]
    pub(crate) fn use_copilot(&mut self, endpoints: CopilotEndpoints, client_id: &str, pin: Pinned<'static>) {
        let copilot = &mut self.agent_run.copilot;
        copilot.endpoints = endpoints;
        copilot.client_id = client_id.to_string();
        *copilot.hub.pin.lock().unwrap_or_else(PoisonError::into_inner) = Some(pin);
    }
}

#[cfg(test)]
mod tests;
