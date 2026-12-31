use std::sync::Arc;

use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, tasks::Scope};

use crate::{ID, Listing, Refusal, ResourcesCommand, list::list};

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
        match command {
            ResourcesCommand::List { run, connection } => {
                let exec = context
                    .usable_session_for(&connection)
                    .filter(|&id| context.session(id).is_some_and(|session| !session.container))
                    .and_then(|id| context.capability::<Arc<dyn Exec>>(id));
                let Some(exec) = exec else {
                    return context.emit(ID, Listing { run, result: Err(Refusal::NotConnected) });
                };
                let outbox = context.outbox();
                context.tasks().spawn("resources", Scope::Background, move |_| async move {
                    let result = list(exec.as_ref()).await;
                    outbox(Envelope::new(ID, ResourcesCommand::Listed(Listing { run, result })));
                });
            }
            ResourcesCommand::Listed(listing) => context.emit(ID, listing),
        }
    }
}
