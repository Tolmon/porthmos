//! Where the shell hands work to the features plugged into it, and applies what they ask for.

use iced::Task;
use iced::widget::operation::{self, RelativeOffset};
use porthmos_core::{Envelope, FeatureId};

use super::{App, Message};
use crate::{
    features::{
        Effect, FeatureMessage, FeatureModal, Features, Inputs, Outcome,
        terminal::{self, TerminalReply},
    },
    modal::Modal,
    workspace::Workspace,
};

impl App {
    pub(in crate::app) fn plugged() -> Features {
        Features {
            tunnels: Default::default(),
            ca: Default::default(),
            plans: Default::default(),
            resources: Default::default(),
            score: Default::default(),
            kubernetes: Default::default(),
            node: Default::default(),
            hetzner: Default::default(),
        }
    }

    pub(in crate::app) fn feature_message(&mut self, message: FeatureMessage) {
        let inputs = Inputs { open: self.open_names(), active: self.active_name(), entries: self.manager.entries() };
        let outcome = self.features.update(inputs, message);
        self.apply_outcome(outcome);
    }

    pub(in crate::app) fn feature_event(&mut self, envelope: &Envelope) {
        match terminal::reply(envelope) {
            Some(TerminalReply::Opened { id, stream, .. }) => return self.terminal_opened(*id, stream.clone()),
            Some(TerminalReply::OpenFailed { id, message }) => return self.terminal_open_failed(*id, message.clone()),
            None => {}
        }
        let inputs = Inputs { open: self.open_names(), active: self.active_name(), entries: self.manager.entries() };
        match self.features.event(inputs, envelope) {
            Some(outcome) => self.apply_outcome(outcome),
            None => tracing::warn!(feature = envelope.to().0, "an event names a feature that is not plugged in"),
        }
    }

    pub(in crate::app) fn feature_action(&mut self, id: FeatureId, name: &'static str) {
        let inputs = Inputs { open: self.open_names(), active: self.active_name(), entries: self.manager.entries() };
        if let Some(outcome) = self.features.run_action(inputs, id, name) {
            self.apply_outcome(outcome);
        }
    }

    pub(in crate::app) fn feature_modal_accepted(&mut self, modal: FeatureModal) {
        let inputs = Inputs { open: self.open_names(), active: self.active_name(), entries: self.manager.entries() };
        let outcome = self.features.modal_accepted(inputs, modal);
        self.apply_outcome(outcome);
    }

    /// True when the dialog in front is a feature's and its feature refuses to accept it as it stands.
    pub(in crate::app) fn feature_modal_refused(&mut self) -> bool {
        let refused = match self.modals.front_mut() {
            Some(Modal::Feature(modal)) => self.features.modal_refuses(modal),
            _ => false,
        };
        // A certificate form ends with the reason, which a low window has scrolled out of sight. Other forms put
        // theirs under the field.
        if refused && matches!(self.modals.front_mut(), Some(Modal::Feature(FeatureModal::Certificates(_)))) {
            self.feature_tasks.push(operation::snap_to(App::dialog_body_id(), RelativeOffset::END));
        }
        refused
    }

    /// The work features started since the last call, to batch into the task `update` returns.
    pub(in crate::app) fn take_feature_tasks(&mut self) -> Task<Message> {
        Task::batch(std::mem::take(&mut self.feature_tasks))
    }

    fn open_names(&self) -> Vec<String> {
        self.sessions.names().into_iter().map(|tab| tab.name).collect()
    }

    fn active_name(&self) -> Option<String> {
        self.sessions.active().map(|session| session.name.clone())
    }

    fn apply_outcome(&mut self, outcome: Outcome) {
        self.feature_tasks.push(outcome.task.map(Message::Feature));
        for effect in outcome.effects {
            match effect {
                Effect::Command(command) => self.core.send(command),
                Effect::Notice(severity, text) => self.push_notice(severity, text),
                Effect::Show(id) => {
                    let entry = self.features.rail_entries().into_iter().find(|(feature, _)| *feature == id);
                    match entry {
                        Some((_, entry)) => self.show_view(Workspace::Feature(id, entry.group)),
                        None => tracing::warn!(feature = id.0, "a feature without a rail entry asked to show its page"),
                    }
                }
                Effect::ShowConnections => {
                    let task = self.handle(Message::ManagerToggled);
                    self.feature_tasks.push(task);
                }
                Effect::Modal(modal) => self.modals.push(Modal::Feature(modal)),
                Effect::Plan { connection, blueprint } => {
                    let inputs =
                        Inputs { open: self.open_names(), active: self.active_name(), entries: self.manager.entries() };
                    let outcome = self.features.open_plan(inputs, connection, blueprint);
                    self.apply_outcome(outcome);
                }
                Effect::AcceptModal => self.feature_tasks.push(Task::done(Message::ModalAccepted)),
            }
        }
    }
}

#[cfg(test)]
mod tests;
