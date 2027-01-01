use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use porthmos_connections::secrets::Secrets;
use porthmos_kernel::{AppTrail, Context, Envelope, Feature, FeatureId, Outbox, Step, tasks::Scope};
use tokio::sync::Mutex;

use crate::{
    Answer, Failure, HetznerCommand, ID, Order, Pending, Quote, Refusal, Reply, Server, ServerList, Setup, Token,
    api::{self, Api, WireServer},
    keys,
    store::Store,
    valid_name,
};

const POLL: Duration = Duration::from_secs(2);
const POLLS: u32 = 150;
const ACTION: &str = "hetzner.create";

pub struct HetznerFeature {
    engine: Arc<Engine>,
}

impl HetznerFeature {
    /// `ssh_dir` is where the public keys are looked for.
    pub fn new(state_dir: &Path, secrets: Secrets, ssh_dir: Option<PathBuf>) -> Self {
        Self { engine: Arc::new(Engine::new(state_dir, secrets, ssh_dir, api::BASE)) }
    }
}

pub(crate) struct Engine {
    store: Store,
    ssh_dir: Option<PathBuf>,
    base: String,
    /// The quote a create may use. Taking it is what makes a create happen once.
    quote: Mutex<Option<Quote>>,
    poll: Duration,
}

impl Engine {
    pub fn new(state_dir: &Path, secrets: Secrets, ssh_dir: Option<PathBuf>, base: &str) -> Self {
        let store = Store::new(state_dir, secrets);
        Self { store, ssh_dir, base: base.to_string(), quote: Mutex::new(None), poll: POLL }
    }

    async fn api(&self) -> Result<Api, Refusal> {
        let (token, _) = self.store.get().await?.ok_or(Refusal::BadToken)?;
        Api::new(&self.base, token)
    }

    async fn setup(&self) -> Setup {
        let keys = self.ssh_dir.as_deref().map(keys::list).unwrap_or_default();
        let (token, catalog, servers) = match self.store.get().await {
            Ok(None) => (None, None, None),
            Ok(Some((token, saved))) => {
                let (catalog, servers) = match Api::new(&self.base, token) {
                    Ok(api) => (api.catalog().await.map_err(Refusal::from), listed(&api).await),
                    Err(refusal) => (Err(refusal.clone()), Err(refusal)),
                };
                (Some(saved), Some(catalog), Some(servers))
            }
            // A token that can't be opened can still be forgotten.
            Err(refusal) => (Some(true), Some(Err(refusal)), None),
        };
        Setup { token, keys, catalog, servers, pending: self.store.pending() }
    }

    async fn set_token(&self, token: Token) -> Setup {
        let kept = async {
            Api::new(&self.base, token.clone())?.check_token().await?;
            self.store.put(token).await
        };
        match kept.await {
            Ok(()) => self.setup().await,
            Err(refusal) => Setup { catalog: Some(Err(refusal)), ..self.setup().await },
        }
    }

    async fn quoted(&self, run: u64, order: Order) -> Result<Quote, Refusal> {
        *self.quote.lock().await = None;
        if !valid_name(&order.name) {
            return Err(Refusal::Unavailable);
        }
        keys::read(&order.key)?;
        let (currency, server, ipv4) = self.api().await?.quote(&order).await?;
        let quote = Quote { run, order, currency, server, ipv4 };
        *self.quote.lock().await = Some(quote.clone());
        Ok(quote)
    }

    /// The server and the action that tells when it has started.
    async fn create(&self, run: u64, trail: &AppTrail) -> Result<(Server, Option<u64>), Failure> {
        let quote = self.quote.lock().await.take_if(|quote| quote.run == run);
        let order = quote.ok_or(Failure::Refused(Refusal::StaleQuote))?.order;
        let api = self.api().await.map_err(Failure::Refused)?;
        let line = keys::read(&order.key).map_err(Failure::Refused)?;
        let marker = marker().ok_or(Failure::Refused(Refusal::Unreadable))?;
        let summary = format!(
            "name={} type={} location={} image={} request={marker}",
            order.name, order.server_type, order.location, order.image
        );
        let pending = Pending { name: order.name.clone(), marker, identity: keys::identity(&order.key), summary };
        trail(ACTION, Step::Requested, &pending.summary);
        let refused = |refusal| {
            trail(ACTION, Step::Failed, &pending.summary);
            Failure::Refused(refusal)
        };
        let key = api.ensure_key(&line, &format!("porthmos-{}", pending.marker)).await.map_err(refused)?;
        // Noted before it is sent, so closing Porthmos during the request does not forget it.
        self.store.put_pending(&pending).map_err(refused)?;
        match api.create(&order, key, &pending.marker).await {
            Ok(created) => {
                self.store.clear_pending();
                trail(ACTION, Step::Done, &pending.summary);
                Ok((server(created.server, pending.identity), Some(created.action.id)))
            }
            Err(api::Error::Refused(refusal)) => {
                self.store.clear_pending();
                Err(refused(refusal))
            }
            Err(api::Error::Lost(_)) => self.check(pending, trail).await.map(|server| (server, None)),
        }
    }

    /// Looks for the server of a lost create. Finding none does not prove there is none, so it stays unknown.
    async fn check(&self, pending: Pending, trail: &AppTrail) -> Result<Server, Failure> {
        let found = match self.api().await {
            Ok(api) => api.marked(&pending.marker).await.ok().flatten(),
            Err(_) => None,
        };
        match found {
            Some(found) => {
                self.store.clear_pending();
                trail(ACTION, Step::Done, &pending.summary);
                Ok(server(found, pending.identity))
            }
            None => Err(Failure::Unknown(pending)),
        }
    }

    /// Waits for a new server to run. Only reads, so a failed one is asked again.
    async fn boot(&self, created: Server, action: Option<u64>) -> Result<Server, Refusal> {
        let api = self.api().await?;
        let mut last = Refusal::Unreachable;
        for _ in 0..POLLS {
            if let Some(id) = action {
                match api.action(id).await {
                    Ok(action) if action.status == "error" => {
                        let why = action.error.map(|error| error.message).unwrap_or_default();
                        return Err(Refusal::Api(api.scrubbed(&why)));
                    }
                    Ok(_) => {}
                    Err(error) => last = error.into(),
                }
            }
            match api.server(created.id).await {
                Ok(found) if found.status == "running" => return Ok(server(found, created.identity)),
                Ok(_) => {}
                Err(error) => last = error.into(),
            }
            tokio::time::sleep(self.poll).await;
        }
        Err(last)
    }

    pub(crate) async fn run(&self, command: HetznerCommand, trail: AppTrail, send: impl Fn(Reply)) {
        match command {
            HetznerCommand::Open { .. } => send(Reply::Setup(self.setup().await)),
            HetznerCommand::SetToken { token, .. } => send(Reply::Setup(self.set_token(token).await)),
            HetznerCommand::ForgetToken { .. } => {
                *self.quote.lock().await = None;
                let forgotten = self.store.forget().await;
                let mut setup = self.setup().await;
                if let Err(refusal) = forgotten {
                    setup.catalog = Some(Err(refusal));
                }
                send(Reply::Setup(setup));
            }
            HetznerCommand::Dismiss { .. } => self.store.clear_pending(),
            HetznerCommand::Quote { run, order } => send(Reply::Quoted(self.quoted(run, order).await)),
            HetznerCommand::Create { quote, .. } => match self.create(quote, &trail).await {
                Ok((created, action)) => {
                    send(Reply::Created(Ok(created.clone())));
                    send(Reply::Booted(self.boot(created, action).await));
                }
                Err(failure) => send(Reply::Created(Err(failure))),
            },
            HetznerCommand::Check { pending, .. } => match self.check(pending, &trail).await {
                Ok(found) => {
                    send(Reply::Created(Ok(found.clone())));
                    send(Reply::Booted(self.boot(found, None).await));
                }
                Err(failure) => send(Reply::Created(Err(failure))),
            },
            HetznerCommand::Done(_) => {}
        }
    }
}

fn marker() -> Option<String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).ok()?;
    Some(format!("{:016x}", u64::from_le_bytes(bytes)))
}

/// Every text is scrubbed of the token and cut short before it leaves the engine.
async fn listed(api: &Api) -> Result<ServerList, Refusal> {
    let (found, more) = api.servers().await?;
    let servers = found
        .into_iter()
        .map(|wire| {
            let found = server(wire, None);
            Server {
                name: api.scrubbed(&found.name),
                status: api.scrubbed(&found.status),
                ipv4: api.scrubbed(&found.ipv4),
                server_type: api.scrubbed(&found.server_type),
                location: api.scrubbed(&found.location),
                ..found
            }
        })
        .collect();
    Ok(ServerList { servers, more })
}

fn server(wire: WireServer, identity: Option<PathBuf>) -> Server {
    Server {
        id: wire.id,
        name: wire.name,
        status: wire.status,
        ipv4: wire.public_net.ipv4.map(|address| address.ip).unwrap_or_default(),
        server_type: wire.server_type.name,
        location: wire.location.name,
        identity,
    }
}

impl Feature for HetznerFeature {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        let Ok(command) = command.take::<HetznerCommand>() else {
            return;
        };
        let run = match &command {
            HetznerCommand::Done(answer) => return context.emit(ID, answer.clone()),
            HetznerCommand::Open { run }
            | HetznerCommand::SetToken { run, .. }
            | HetznerCommand::ForgetToken { run }
            | HetznerCommand::Quote { run, .. }
            | HetznerCommand::Create { run, .. }
            | HetznerCommand::Dismiss { run }
            | HetznerCommand::Check { run, .. } => *run,
        };
        let engine = self.engine.clone();
        let outbox: Outbox = context.outbox();
        let trail = context.app_trail();
        context.tasks().spawn("hetzner", Scope::Background, move |_| async move {
            engine
                .run(command, trail, |reply| outbox(Envelope::new(ID, HetznerCommand::Done(Answer { run, reply }))))
                .await;
        });
    }
}

#[cfg(test)]
mod tests;
