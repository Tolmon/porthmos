use std::sync::Arc;

use porthmos_exec::Exec;
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, tasks::Scope};

use crate::{ID, Refusal, ScoreCommand, Scored, scan::scan};

/// Keeps nothing between requests and writes nothing, on either end.
#[derive(Default)]
pub struct ScoreFeature;

impl Feature for ScoreFeature {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        let Ok(command) = command.take::<ScoreCommand>() else {
            return;
        };
        match command {
            ScoreCommand::Check { run, connection } => {
                let exec = context
                    .usable_session_for(&connection)
                    .filter(|&id| context.session(id).is_some_and(|session| !session.container))
                    .and_then(|id| context.capability::<Arc<dyn Exec>>(id));
                let Some(exec) = exec else {
                    return context.emit(ID, Scored { run, result: Err(Refusal::NotConnected) });
                };
                let outbox = context.outbox();
                context.tasks().spawn("score", Scope::Background, move |_| async move {
                    let result = scan(exec.as_ref()).await;
                    outbox(Envelope::new(ID, ScoreCommand::Checked(Box::new(Scored { run, result }))));
                });
            }
            ScoreCommand::Checked(scored) => context.emit(ID, *scored),
        }
    }
}
