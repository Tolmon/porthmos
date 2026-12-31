use std::sync::Arc;

use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, tasks::Scope};

use crate::{Answered, ID, NodeCommand, probe};

/// Keeps nothing between requests and writes nothing, on either end.
#[derive(Default)]
pub struct NodeFeature;

impl Feature for NodeFeature {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        let Ok(command) = command.take::<NodeCommand>() else {
            return;
        };
        match command {
            NodeCommand::Ask { run, connection } => {
                let exec = context
                    .usable_session_for(&connection)
                    .filter(|&id| context.session(id).is_some_and(|session| !session.container))
                    .and_then(|id| context.capability::<Arc<dyn Exec>>(id));
                let Some(exec) = exec else {
                    return context.emit(ID, Answered { run, node: None });
                };
                let outbox = context.outbox();
                context.tasks().spawn("node", Scope::Background, move |_| async move {
                    let node = Some(probe(exec.as_ref()).await);
                    outbox(Envelope::new(ID, NodeCommand::Asked(Answered { run, node })));
                });
            }
            NodeCommand::Asked(answered) => context.emit(ID, answered),
        }
    }
}
