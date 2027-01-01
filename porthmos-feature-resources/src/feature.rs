use std::sync::Arc;

use porthmos_exec::Exec;
use porthmos_feature_node::{apps, events, routes};
use porthmos_feature_score::{Refusal as InventoryRefusal, inventory};
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, tasks::Scope};

use crate::{ID, Inspected, Listing, Refusal, ResourcesCommand, Routed, Told, Worked, Workloads};
use crate::{list::list, services::services};

/// Keeps nothing between requests and writes nothing, on either end.
#[derive(Default)]
pub struct ResourcesFeature;

impl Feature for ResourcesFeature {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        let Ok(command) = command.take::<ResourcesCommand>() else {
            return;
        };
        let exec = |connection: &str| {
            context
                .usable_session_for(connection)
                .filter(|&id| context.session(id).is_some_and(|session| !session.container))
                .and_then(|id| context.capability::<Arc<dyn Exec>>(id))
        };
        match command {
            ResourcesCommand::List { run, connection } => {
                let Some(exec) = exec(&connection) else {
                    return context.emit(ID, Listing { run, result: Err(Refusal::NotConnected) });
                };
                let outbox = context.outbox();
                context.tasks().spawn("resources", Scope::Background, move |_| async move {
                    let result = list(exec.as_ref()).await;
                    outbox(Envelope::new(ID, ResourcesCommand::Listed(Listing { run, result })));
                });
            }
            ResourcesCommand::Listed(listing) => context.emit(ID, listing),
            ResourcesCommand::Inspect { run, connection } => {
                let Some(exec) = exec(&connection) else {
                    return context.emit(ID, Inspected { run, result: Err(InventoryRefusal::NotConnected) });
                };
                let outbox = context.outbox();
                context.tasks().spawn("resources", Scope::Background, move |_| async move {
                    let result = inventory(exec.as_ref()).await;
                    outbox(Envelope::new(ID, ResourcesCommand::Inspected(Box::new(Inspected { run, result }))));
                });
            }
            ResourcesCommand::Inspected(inspected) => context.emit(ID, *inspected),
            ResourcesCommand::Workloads { run, connection } => {
                let Some(exec) = exec(&connection) else {
                    return context.emit(ID, Worked { run, found: None });
                };
                let outbox = context.outbox();
                context.tasks().spawn("resources", Scope::Background, move |_| async move {
                    let found = Workloads { services: services(exec.as_ref()).await, apps: apps(exec.as_ref()).await };
                    let worked = Worked { run, found: Some(found) };
                    outbox(Envelope::new(ID, ResourcesCommand::Worked(Box::new(worked))));
                });
            }
            ResourcesCommand::Worked(worked) => context.emit(ID, *worked),
            ResourcesCommand::AskNode { run, connection } => {
                let Some(exec) = exec(&connection) else {
                    context.emit(ID, Routed { run, found: None });
                    return context.emit(ID, Told { run, found: None });
                };
                let (outbox, shared) = (context.outbox(), exec.clone());
                context.tasks().spawn("resources", Scope::Background, move |_| async move {
                    let routed = Routed { run, found: Some(routes(shared.as_ref()).await) };
                    outbox(Envelope::new(ID, ResourcesCommand::Routed(Box::new(routed))));
                });
                let outbox = context.outbox();
                context.tasks().spawn("resources", Scope::Background, move |_| async move {
                    let told = Told { run, found: Some(events(exec.as_ref()).await) };
                    outbox(Envelope::new(ID, ResourcesCommand::Told(Box::new(told))));
                });
            }
            ResourcesCommand::Routed(routed) => context.emit(ID, *routed),
            ResourcesCommand::Told(told) => context.emit(ID, *told),
        }
    }
}
