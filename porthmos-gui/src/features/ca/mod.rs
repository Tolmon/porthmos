//! The desktop half of the certificate authority feature: its page and its dialogs.

use crate::icons::Icon;
use iced::Task;
use porthmos_core::i18n::label as tr;
use porthmos_core::profiles::ConnectionSource;
use porthmos_core::{Command, Envelope, Severity, i18n};
use porthmos_feature_ca::{CaState, ID as CA_ID};

use self::form::{Change, Draft, Kind};
use super::{Enter, FeatureAction, FeatureId, FeatureView, ModalContent, Page, RailEntry, RailGroup, Shell};
use crate::theme::Palette;

pub mod form;
pub mod view;

const DIALOG_WIDTH: f32 = 560.0;
const SHOW: &str = "show_certificates";

#[derive(Debug, Clone)]
pub enum Message {
    Open(Kind),
    Draft(Change),
    /// Enter in a field: the same as pressing the accept button.
    Submit,
    Copy(String),
}

/// The typed text lives in the feature, so the dialog is only a marker.
#[derive(Debug, Clone, PartialEq)]
pub struct Modal;

#[derive(Default)]
pub struct Certificates {
    pub(crate) state: CaState,
    pub(crate) draft: Option<Draft>,
}

impl Certificates {
    fn open(&mut self, shell: &mut Shell<'_, Modal>, kind: Kind) {
        let mut draft = Draft::new(kind);
        if kind == Kind::Trust {
            let Some(connection) = shell.active.clone().or_else(|| shell.open.first().cloned()) else {
                return;
            };
            draft.connections = shell.open.clone();
            draft.account = username(shell, &connection);
            draft.connection = connection;
        }
        if kind == Kind::Use {
            draft.connections = shell
                .entries
                .iter()
                .filter(|entry| entry.source == ConnectionSource::Profile)
                .filter(|entry| porthmos_core::snippet_protocol_runs_commands(&entry.protocol))
                .map(|entry| entry.name.clone())
                .collect();
            let active = shell.active.clone().filter(|name| draft.connections.contains(name));
            let Some(connection) = active.or_else(|| draft.connections.first().cloned()) else {
                return shell.notice(Severity::Warning, i18n::text("gui.keys.no_saved_connection"));
            };
            draft.connection = connection;
        }
        if kind == Kind::Revoke {
            draft.servers = self.state.servers.clone();
        }
        self.draft = Some(draft);
        shell.modal(Modal);
    }
}

fn username(shell: &Shell<'_, Modal>, connection: &str) -> String {
    shell.entries.iter().find(|entry| entry.name == connection).map(|entry| entry.username.clone()).unwrap_or_default()
}

impl FeatureView for Certificates {
    type Message = Message;
    type Modal = Modal;

    const ID: FeatureId = CA_ID;

    fn event(&mut self, _shell: &mut Shell<'_, Modal>, event: &Envelope) -> Task<Message> {
        if let Some(state) = event.payload::<CaState>() {
            self.state = state.clone();
        }
        Task::none()
    }

    fn update(&mut self, shell: &mut Shell<'_, Modal>, message: Message) -> Task<Message> {
        match message {
            Message::Open(kind) => self.open(shell, kind),
            Message::Draft(change) => {
                if let Some(draft) = self.draft.as_mut() {
                    if let Change::Connection(connection) = &change {
                        draft.account = username(shell, connection);
                    }
                    draft.apply(change);
                }
            }
            // Enter must not revoke: it cannot be taken back.
            Message::Submit if self.draft.as_ref().is_some_and(|draft| draft.kind == Kind::Revoke) => {}
            Message::Submit => shell.accept_modal(),
            Message::Copy(text) => return iced::clipboard::write(text),
        }
        Task::none()
    }

    fn rail_entry(&self) -> Option<RailEntry> {
        let title = i18n::text("gui.rail.certificates");
        Some(RailEntry { group: RailGroup::Connections, priority: 30, title, action: SHOW })
    }

    fn page<'a>(&'a self, palette: &'a Palette, _width: f32) -> Option<Page<'a, Message>> {
        Some(Page {
            title: i18n::text("gui.rail.certificates"),
            icon: Icon::RailConnections,
            summary: None,
            controls: view::controls(&self.state, palette),
            body: view::body(&self.state, palette),
        })
    }

    fn actions() -> &'static [FeatureAction] {
        &[FeatureAction { name: SHOW, title: || tr("Show certificates") }]
    }

    fn run_action(&mut self, shell: &mut Shell<'_, Modal>, name: &'static str) -> Task<Message> {
        if name == SHOW {
            shell.show(CA_ID);
        }
        Task::none()
    }

    fn modal<'a>(&'a self, _modal: &'a Modal, palette: &'a Palette) -> Option<ModalContent<'a, Message>> {
        let draft = self.draft.as_ref()?;
        let (title, accept) = match draft.kind {
            Kind::Create => (tr("Create certificate authority"), tr("Create")),
            Kind::Issue => (tr("Issue certificate"), tr("Issue")),
            Kind::Trust => (tr("Trust on a server"), tr("Trust")),
            Kind::Use => (tr("Use for connection"), tr("Use")),
            Kind::Revoke => (tr("Revoke certificates"), tr("Revoke")),
        };
        Some(ModalContent {
            title,
            body: view::dialog(draft, palette),
            accept,
            cancel: tr("Cancel"),
            cautious: draft.kind == Kind::Revoke,
            width: DIALOG_WIDTH,
        })
    }

    fn modal_accepted(&mut self, shell: &mut Shell<'_, Modal>, _modal: Modal) -> Task<Message> {
        // Dropping the draft wipes the passphrase.
        let Some(draft) = self.draft.take() else {
            return Task::none();
        };
        if draft.kind == Kind::Use {
            shell.send(Command::SetConnectionCertificate {
                connection: draft.connection,
                identity_file: self.state.identity_file.clone(),
                certificate_file: self.state.certificate_file.clone(),
            });
        } else if let Ok(command) = draft.build() {
            shell.send(Command::Feature(Envelope::new(CA_ID, command)));
        }
        Task::none()
    }

    fn modal_refuses(&mut self, _modal: &mut Modal) -> bool {
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        draft.error = if draft.kind == Kind::Use { None } else { draft.build().err() };
        draft.error.is_some()
    }

    fn modal_enter(&self, _modal: &Modal) -> Enter {
        Enter::Ignored
    }
}

#[cfg(test)]
mod tests;
