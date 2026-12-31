use std::sync::Arc;

use porthmos_exec::Exec;
use porthmos_feature_score::{Refusal as InventoryRefusal, inventory};
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, tasks::Scope};

use crate::{ID, Inspected, Listing, Refusal, ResourcesCommand, list::list};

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
        }
    }
}
