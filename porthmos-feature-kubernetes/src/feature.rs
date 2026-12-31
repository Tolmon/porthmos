use std::sync::Arc;

use porthmos_connections::secrets::Secrets;
use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, tasks::Scope};

use crate::{
    Answer, Cluster, ID, KubeCommand, Kubeconfig, Refusal, Reply, cluster,
    store::{Entry, Store},
};

pub struct KubernetesFeature {
    store: Arc<Store>,
}

impl KubernetesFeature {
    pub fn new(state_dir: &std::path::Path, secrets: Secrets) -> Self {
        Self { store: Arc::new(Store::new(state_dir, secrets)) }
    }
}

pub(crate) async fn add(
    store: &Store, exec: &dyn Exec, connection: &str, kubeconfig: Kubeconfig,
) -> Result<Cluster, Refusal> {
    // A file `kubectl` can't read is not kept.
    let view = cluster::view(exec, &kubeconfig).await?;
    store.put(connection, Some(Entry::new(&kubeconfig, view.risks.is_empty()))).await?;
    load(store, exec, connection, None, false).await
}

/// `allow` records the owner's yes to what the kubeconfig runs and reads.
pub(crate) async fn load(
    store: &Store, exec: &dyn Exec, connection: &str, namespace: Option<String>, allow: bool,
) -> Result<Cluster, Refusal> {
    let Some((mut entry, mut saved)) = store.get(connection).await? else {
        return Ok(Cluster::Missing);
    };
    let kubeconfig = entry.kubeconfig();
    let view = cluster::view(exec, &kubeconfig).await?;
    if !view.risks.is_empty() && !entry.allowed {
        if !allow {
            return Ok(Cluster::Consent(view.risks));
        }
        entry.allowed = true;
        saved = store.put(connection, Some(entry)).await?;
    }
    Ok(Cluster::Loaded(Box::new(cluster::overview(exec, &kubeconfig, view, namespace, saved).await)))
}

pub(crate) async fn logs(
    store: &Store, exec: &dyn Exec, connection: &str, namespace: &str, pod: &str,
) -> Result<Vec<String>, Refusal> {
    let (entry, _) = store.get(connection).await?.ok_or(Refusal::Unreadable)?;
    let kubeconfig = entry.kubeconfig();
    if !entry.allowed && !cluster::view(exec, &kubeconfig).await?.risks.is_empty() {
        return Err(Refusal::Unreadable);
    }
    cluster::logs(exec, &kubeconfig, namespace, pod).await
}

impl Feature for KubernetesFeature {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        let Ok(command) = command.take::<KubeCommand>() else {
            return;
        };
        let (run, connection) = match &command {
            KubeCommand::Done(answer) => return context.emit(ID, answer.clone()),
            KubeCommand::Add { run, connection, .. }
            | KubeCommand::Load { run, connection, .. }
            | KubeCommand::Allow { run, connection, .. }
            | KubeCommand::Logs { run, connection, .. }
            | KubeCommand::Forget { run, connection } => (*run, connection.clone()),
        };
        let store = self.store.clone();
        let exec = context
            .usable_session_for(&connection)
            .filter(|&id| context.session(id).is_some_and(|session| !session.container))
            .and_then(|id| context.capability::<Arc<dyn Exec>>(id));
        let outbox = context.outbox();
        context.tasks().spawn("kubernetes", Scope::Background, move |_| async move {
            let reply = reply(&store, exec, &connection, command).await;
            outbox(Envelope::new(ID, KubeCommand::Done(Answer { run, reply })));
        });
    }
}

async fn reply(store: &Store, exec: Option<Arc<dyn Exec>>, connection: &str, command: KubeCommand) -> Reply {
    // Forgetting needs no server.
    if let KubeCommand::Forget { .. } = command {
        return Reply::Cluster(store.put(connection, None).await.map(|_| Cluster::Missing));
    }
    let logs_asked = matches!(command, KubeCommand::Logs { .. });
    let Some(exec) = exec else {
        let refused = Refusal::NotConnected;
        return if logs_asked { Reply::Logs(Err(refused)) } else { Reply::Cluster(Err(refused)) };
    };
    let exec = exec.as_ref();
    match command {
        KubeCommand::Add { kubeconfig, .. } => Reply::Cluster(add(store, exec, connection, kubeconfig).await),
        KubeCommand::Load { namespace, .. } => Reply::Cluster(load(store, exec, connection, namespace, false).await),
        KubeCommand::Allow { namespace, .. } => Reply::Cluster(load(store, exec, connection, namespace, true).await),
        KubeCommand::Logs { namespace, pod, .. } => Reply::Logs(logs(store, exec, connection, &namespace, &pod).await),
        KubeCommand::Forget { .. } | KubeCommand::Done(_) => Reply::Cluster(Err(Refusal::Unreadable)),
    }
}

#[cfg(test)]
mod tests;
