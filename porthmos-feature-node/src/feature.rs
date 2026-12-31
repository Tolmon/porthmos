use std::sync::Arc;

use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, tasks::Scope};

use crate::{Answered, ID, NodeCommand, Recalled, history, probe};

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
                let Some(exec) = exec_of(context, &connection) else {
                    return context.emit(ID, Answered { run, node: None });
                };
                let outbox = context.outbox();
                context.tasks().spawn("node", Scope::Background, move |_| async move {
                    let node = Some(probe(exec.as_ref()).await);
                    outbox(Envelope::new(ID, NodeCommand::Asked(Answered { run, node })));
                });
            }
            NodeCommand::Asked(answered) => context.emit(ID, answered),
            NodeCommand::History { run, connection, range } => {
                let Some(exec) = exec_of(context, &connection) else {
                    return context.emit(ID, Recalled { run, history: None });
                };
                let outbox = context.outbox();
                context.tasks().spawn("node", Scope::Background, move |_| async move {
                    let history = Some(history(exec.as_ref(), range).await);
                    outbox(Envelope::new(ID, NodeCommand::Recalled(Recalled { run, history })));
                });
            }
            NodeCommand::Recalled(recalled) => context.emit(ID, recalled),
        }
    }
}

/// The server's own shell; a container's has no Node.
fn exec_of(context: &Context<'_>, connection: &str) -> Option<Arc<dyn Exec>> {
    context
        .usable_session_for(connection)
        .filter(|&id| context.session(id).is_some_and(|session| !session.container))
        .and_then(|id| context.capability::<Arc<dyn Exec>>(id))
}
