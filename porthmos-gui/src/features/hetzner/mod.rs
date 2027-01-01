//! The desktop half of the Hetzner Cloud page: keep a token, choose what to order, see its price, confirm, and get
//! the new server as a connection. Nothing is created before the review dialog is accepted. The project's servers
//! are listed; one that is not saved yet can be saved as a connection, and one can be deleted by typing its name.

use std::{net::Ipv4Addr, path::PathBuf};

use iced::Task;
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::profiles::{ConnectionEntry, ProfileDraft};
use porthmos_core::{Command, Envelope};
use porthmos_feature_hetzner::{
    Answer, Catalog, DeleteFailure, Deletion, Failure, HetznerCommand, ID as HETZNER_ID, Order, Pending, PendingDelete,
    PublicKey, Quote, Refusal, Reply, Server, Setup, Token, valid_name,
};
use zeroize::Zeroizing;

use super::{Enter, FeatureAction, FeatureId, FeatureView, ModalContent, Page, RailEntry, RailGroup, Shell};
use crate::icons::Icon;
use crate::theme::Palette;

pub mod view;

const SHOW: &str = "show_hetzner";
const DIALOG_WIDTH: f32 = 440.0;
/// What a new server's cloud image logs in as.
const USER: &str = "root";

/// What is typed in the token field. It has no `Debug` that shows it.
#[derive(Clone, Default)]
pub struct Typed(Zeroizing<String>);

impl Typed {
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    pub(crate) fn text(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Typed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Typed(..)")
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Refresh,
    Token(Typed),
    SaveToken,
    ForgetToken,
    Name(String),
    Location(String),
    Type(String),
    Image(String),
    Key(PathBuf),
    Review,
    /// Ask again about a create whose reply was lost.
    Check,
    /// Leave the last result and order another.
    Done,
    /// Go to the saved connections.
    Connections,
    /// Save the listed server with this id as a connection.
    Save(u64),
    /// Show the plan that installs the Node on the new server.
    InstallNode,
    /// Show what deleting the listed server with this id would destroy.
    Delete(u64),
    /// The server name typed in the delete dialog.
    Confirm(String),
    /// Ask again about a delete whose reply was lost.
    CheckDelete,
    /// Leave the result of the last delete.
    DeleteDone,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    Review(Box<Quote>),
    Delete(Box<Deletion>),
    Forget,
}

#[derive(Default)]
pub(crate) struct Choices {
    pub(crate) name: String,
    pub(crate) location: Option<String>,
    pub(crate) server_type: Option<String>,
    pub(crate) image: Option<String>,
    pub(crate) key: Option<PathBuf>,
}

/// What became of the last confirmed order.
pub(crate) enum Outcome {
    Creating,
    Unknown { pending: Pending, checking: bool },
    Made { server: Server, saved_as: String, boot: Option<Result<(), Refusal>> },
}

/// What became of the last confirmed delete.
pub(crate) enum Removal {
    Deleting { id: u64, name: String },
    Unknown { pending: PendingDelete, checking: bool },
    Deleted { name: String },
}

#[derive(Default)]
pub struct Hetzner {
    run: u64,
    setup_run: u64,
    quote_run: u64,
    create_run: u64,
    plan_run: u64,
    delete_run: u64,
    /// The server whose delete dialog is being prepared.
    pub(crate) planning: Option<u64>,
    /// What is typed in the delete dialog.
    pub(crate) confirm: String,
    pub(crate) removal: Option<Removal>,
    /// Why the server with this id was not deleted.
    pub(crate) kept: Option<(u64, Refusal)>,
    /// `None` until the first answer.
    pub(crate) setup: Option<Setup>,
    pub(crate) loading: bool,
    pub(crate) quoting: bool,
    pub(crate) token: Typed,
    pub(crate) choices: Choices,
    pub(crate) result: Option<Outcome>,
    /// Why the last order or create did not happen.
    pub(crate) refused: Option<Refusal>,
    pub(crate) open: Vec<String>,
    pub(crate) saved: Vec<String>,
    /// The host and name of each saved connection.
    pub(crate) hosts: Vec<(String, String)>,
    /// Addresses sent to be saved that the saved connections do not show yet.
    pub(crate) saving: Vec<String>,
}

/// The address of a listed server, if it is one a connection can be saved for.
fn address(server: &Server) -> Option<&str> {
    server.ipv4.parse::<Ipv4Addr>().is_ok().then_some(server.ipv4.as_str())
}

/// The server's name, or one made from its id when the name is not a plain host name.
fn connection_name(server: &Server) -> String {
    let plain = !server.name.is_empty()
        && server.name.len() <= 253
        && server.name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_');
    if plain { server.name.clone() } else { format!("hetzner-{}", server.id) }
}

/// `name`, or `name-2`, `name-3`… when a connection already has it.
fn free_name(name: &str, taken: &[ConnectionEntry]) -> String {
    let used = |candidate: &str| taken.iter().any(|entry| entry.name == candidate);
    std::iter::once(name.to_string())
        .chain((2..).map(|n| format!("{name}-{n}")))
        .find(|candidate| !used(candidate))
        .unwrap_or_else(|| name.to_string())
}

fn draft(name: &str, server: &Server) -> ProfileDraft {
    let mut draft = ProfileDraft {
        protocol: "sftp".into(),
        name: name.into(),
        host: server.ipv4.clone(),
        port: "22".into(),
        username: USER.into(),
        ..ProfileDraft::default()
    };
    if let Some(identity) = &server.identity {
        draft.options.insert("identity_file".into(), identity.to_string_lossy().into_owned());
    }
    draft
}

impl Hetzner {
    fn read(&mut self, shell: &Shell<'_, Modal>) {
        self.open = shell.open.clone();
        self.note(shell.entries);
    }

    fn note(&mut self, entries: &[ConnectionEntry]) {
        self.saved = entries.iter().map(|entry| entry.name.clone()).collect();
        self.hosts = entries.iter().map(|entry| (entry.host.clone(), entry.name.clone())).collect();
    }

    /// The saved connections changed, which is how a save is seen to have worked.
    pub(crate) fn entries_changed(&mut self, entries: &[ConnectionEntry]) {
        self.note(entries);
        self.saving.clear();
    }

    /// The connection that already points at this server.
    pub(crate) fn saved_for(&self, server: &Server) -> Option<&str> {
        let address = address(server)?;
        self.hosts.iter().find(|(host, _)| host == address).map(|(_, name)| name.as_str())
    }

    fn save(&mut self, shell: &mut Shell<'_, Modal>, id: u64) {
        let list = self.setup.as_ref().and_then(|setup| setup.servers.as_ref()?.as_ref().ok());
        let Some(server) = list.and_then(|list| list.servers.iter().find(|server| server.id == id)) else {
            return;
        };
        let Some(address) = address(server) else { return };
        if self.saved_for(server).is_some() || self.saving.iter().any(|sent| sent == address) {
            return;
        }
        let draft = Box::new(draft(&free_name(&connection_name(server), shell.entries), server));
        self.saving.push(address.to_string());
        shell.send(Command::SaveProfile { original: None, draft });
    }

    fn send(&mut self, shell: &mut Shell<'_, Modal>, command: HetznerCommand) {
        shell.send(Command::Feature(Envelope::new(HETZNER_ID, command)));
    }

    fn next(&mut self) -> u64 {
        self.run += 1;
        self.run
    }

    fn load(&mut self, shell: &mut Shell<'_, Modal>, command: impl FnOnce(u64) -> HetznerCommand) {
        self.setup_run = self.next();
        self.loading = true;
        let command = command(self.setup_run);
        self.send(shell, command);
    }

    pub(crate) fn catalog(&self) -> Option<&Catalog> {
        self.setup.as_ref()?.catalog.as_ref()?.as_ref().ok()
    }

    pub(crate) fn keys(&self) -> &[PublicKey] {
        self.setup.as_ref().map(|setup| setup.keys.as_slice()).unwrap_or_default()
    }

    /// Drops choices that the catalog or an earlier choice no longer allows.
    fn settle(&mut self) {
        let keys: Vec<PathBuf> = self.keys().iter().map(|key| key.path.clone()).collect();
        let choices = &mut self.choices;
        if choices.key.as_ref().is_none_or(|key| !keys.contains(key)) {
            choices.key = keys.first().cloned();
        }
        let Some(catalog) = self.setup.as_ref().and_then(|setup| setup.catalog.as_ref()?.as_ref().ok()) else {
            return;
        };
        if choices.location.as_ref().is_some_and(|name| !catalog.locations.iter().any(|one| one.name == *name)) {
            choices.location = None;
        }
        let kind = catalog.server_types.iter().find(|one| {
            Some(&one.name) == choices.server_type.as_ref()
                && choices.location.as_ref().is_some_and(|location| one.locations.contains(location))
        });
        let Some(kind) = kind else {
            choices.server_type = None;
            choices.image = None;
            return;
        };
        let fits = |name: &String| {
            catalog.images.iter().any(|image| image.name == *name && image.architecture == kind.architecture)
        };
        if choices.image.as_ref().is_some_and(|name| !fits(name)) {
            choices.image = None;
        }
    }

    /// The order the form describes, once it is complete.
    pub(crate) fn order(&self) -> Option<Order> {
        let choices = &self.choices;
        let name = choices.name.trim();
        valid_name(name).then_some(())?;
        Some(Order {
            name: name.to_string(),
            server_type: choices.server_type.clone()?,
            location: choices.location.clone()?,
            image: choices.image.clone()?,
            key: choices.key.clone()?,
        })
    }

    /// A create is on its way; another one must not start.
    pub(crate) fn busy(&self) -> bool {
        matches!(self.result, Some(Outcome::Creating | Outcome::Unknown { checking: true, .. }))
    }

    /// A delete is on its way or has no answer; no other one may start.
    pub(crate) fn deleting(&self) -> bool {
        matches!(self.removal, Some(Removal::Deleting { .. } | Removal::Unknown { .. }))
    }

    fn deleted(&mut self, shell: &mut Shell<'_, Modal>, gone: PendingDelete) {
        if matches!(&self.result, Some(Outcome::Made { server, .. }) if server.id == gone.id) {
            self.result = None;
        }
        self.removal = Some(Removal::Deleted { name: gone.name });
        self.load(shell, |run| HetznerCommand::Open { run });
    }

    fn made(&mut self, shell: &mut Shell<'_, Modal>, server: Server) {
        let saved_as = free_name(&server.name, shell.entries);
        if !server.ipv4.is_empty() {
            let draft = Box::new(draft(&saved_as, &server));
            shell.send(Command::SaveProfile { original: None, draft });
        }
        self.choices.name.clear();
        self.result = Some(Outcome::Made { server, saved_as, boot: None });
    }
}

impl FeatureView for Hetzner {
    type Message = Message;
    type Modal = Modal;

    const ID: FeatureId = HETZNER_ID;

    fn event(&mut self, shell: &mut Shell<'_, Modal>, event: &Envelope) -> Task<Message> {
        self.read(shell);
        let Some(Answer { run, reply }) = event.payload::<Answer>() else {
            return Task::none();
        };
        match reply {
            Reply::Setup(setup) if *run == self.setup_run => {
                self.loading = false;
                self.setup = Some(setup.clone());
                if self.result.is_none()
                    && let Some(pending) = &setup.pending
                {
                    self.result = Some(Outcome::Unknown { pending: pending.clone(), checking: false });
                }
                if !self.deleting()
                    && let Some(pending) = &setup.pending_delete
                {
                    self.removal = Some(Removal::Unknown { pending: pending.clone(), checking: false });
                }
                self.settle();
            }
            Reply::Planned(planned) if *run == self.plan_run => {
                let id = self.planning.take();
                match planned {
                    Ok(deletion) => {
                        self.confirm.clear();
                        shell.modal(Modal::Delete(Box::new(deletion.clone())));
                    }
                    Err(refusal) => self.kept = id.map(|id| (id, refusal.clone())),
                }
            }
            Reply::Deleted(deleted) if *run == self.delete_run => match deleted {
                Ok(gone) => self.deleted(shell, gone.clone()),
                Err(DeleteFailure::Unknown(pending)) => {
                    self.removal = Some(Removal::Unknown { pending: pending.clone(), checking: false });
                }
                Err(DeleteFailure::Refused(refusal)) => {
                    let id = match self.removal.take() {
                        Some(Removal::Deleting { id, .. }) => Some(id),
                        Some(Removal::Unknown { pending, .. }) => Some(pending.id),
                        _ => None,
                    };
                    self.kept = id.map(|id| (id, refusal.clone()));
                }
            },
            Reply::Quoted(quoted) if *run == self.quote_run => {
                self.quoting = false;
                match quoted {
                    Ok(quote) => shell.modal(Modal::Review(Box::new(quote.clone()))),
                    Err(refusal) => self.refused = Some(refusal.clone()),
                }
            }
            Reply::Created(created) if *run == self.create_run => match created {
                Ok(server) => self.made(shell, server.clone()),
                Err(Failure::Unknown(pending)) => {
                    self.result = Some(Outcome::Unknown { pending: pending.clone(), checking: false });
                }
                Err(Failure::Refused(refusal)) => {
                    self.result = None;
                    self.refused = Some(refusal.clone());
                }
            },
            Reply::Booted(booted) if *run == self.create_run => {
                if let Some(Outcome::Made { server, boot, .. }) = self.result.as_mut() {
                    *boot = Some(match booted {
                        Ok(found) => {
                            server.status.clone_from(&found.status);
                            Ok(())
                        }
                        Err(refusal) => Err(refusal.clone()),
                    });
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn update(&mut self, shell: &mut Shell<'_, Modal>, message: Message) -> Task<Message> {
        self.read(shell);
        match message {
            Message::Refresh => {
                self.refused = None;
                self.kept = None;
                self.saving.clear();
                self.load(shell, |run| HetznerCommand::Open { run });
            }
            Message::Token(typed) => self.token = typed,
            Message::SaveToken => {
                if let Some(token) = Token::new(self.token.text()) {
                    self.token = Typed::default();
                    self.load(shell, |run| HetznerCommand::SetToken { run, token });
                }
            }
            Message::ForgetToken => shell.modal(Modal::Forget),
            Message::Name(name) => self.choices.name = name,
            Message::Location(location) => self.choices.location = Some(location),
            Message::Type(server_type) => self.choices.server_type = Some(server_type),
            Message::Image(image) => self.choices.image = Some(image),
            Message::Key(key) => self.choices.key = Some(key),
            Message::Review => {
                if let Some(order) = self.order().filter(|_| !self.quoting && self.result.is_none()) {
                    self.quote_run = self.next();
                    self.quoting = true;
                    self.refused = None;
                    let run = self.quote_run;
                    self.send(shell, HetznerCommand::Quote { run, order });
                }
            }
            Message::Check => {
                if let Some(Outcome::Unknown { pending, checking: false }) = &self.result {
                    let pending = pending.clone();
                    self.result = Some(Outcome::Unknown { pending: pending.clone(), checking: true });
                    self.create_run = self.next();
                    let run = self.create_run;
                    self.send(shell, HetznerCommand::Check { run, pending });
                }
            }
            Message::Done => {
                if !self.busy() {
                    if matches!(self.result, Some(Outcome::Unknown { .. })) {
                        let run = self.next();
                        self.send(shell, HetznerCommand::Dismiss { run });
                    }
                    self.result = None;
                }
            }
            Message::Connections => shell.show_connections(),
            Message::Save(id) => self.save(shell, id),
            Message::InstallNode => {
                if let Some(Outcome::Made { saved_as, .. }) = &self.result
                    && self.open.contains(saved_as)
                {
                    shell.plan(saved_as.clone(), super::node::BLUEPRINT);
                }
            }
            Message::Delete(id) => {
                if self.planning.is_none() && !self.deleting() && !self.busy() {
                    self.plan_run = self.next();
                    self.planning = Some(id);
                    self.kept = None;
                    self.removal = None;
                    let run = self.plan_run;
                    self.send(shell, HetznerCommand::PlanDelete { run, id });
                }
            }
            Message::Confirm(typed) => self.confirm = typed,
            Message::CheckDelete => {
                if let Some(Removal::Unknown { pending, checking: false }) = &self.removal {
                    let pending = pending.clone();
                    self.removal = Some(Removal::Unknown { pending, checking: true });
                    self.delete_run = self.next();
                    let run = self.delete_run;
                    self.send(shell, HetznerCommand::CheckDelete { run });
                }
            }
            Message::DeleteDone => match self.removal {
                Some(Removal::Unknown { checking: false, .. }) => {
                    self.removal = None;
                    let run = self.next();
                    self.send(shell, HetznerCommand::DismissDelete { run });
                }
                Some(Removal::Deleted { .. }) => self.removal = None,
                _ => {}
            },
        }
        self.settle();
        Task::none()
    }

    fn rail_entry(&self) -> Option<RailEntry> {
        let title = i18n::text("gui.hetzner.title");
        Some(RailEntry { group: RailGroup::Connections, priority: 40, title, action: SHOW })
    }

    fn page<'a>(&'a self, palette: &'a Palette, _width: f32) -> Option<Page<'a, Message>> {
        Some(Page {
            icon: Icon::RailCloud,
            title: i18n::text("gui.hetzner.title"),
            summary: None,
            controls: view::controls(self, palette),
            body: view::body(self, palette),
        })
    }

    fn actions() -> &'static [FeatureAction] {
        &[FeatureAction { name: SHOW, title: || tr("Show Hetzner Cloud") }]
    }

    fn run_action(&mut self, shell: &mut Shell<'_, Modal>, name: &'static str) -> Task<Message> {
        if name == SHOW {
            self.read(shell);
            shell.show(HETZNER_ID);
            self.load(shell, |run| HetznerCommand::Open { run });
        }
        Task::none()
    }

    fn modal<'a>(&'a self, modal: &'a Modal, palette: &'a Palette) -> Option<ModalContent<'a, Message>> {
        let (title, body, accept) = match modal {
            Modal::Delete(deletion) => {
                (tr("Delete server"), view::deletion(self, deletion, palette), tr("Delete server"))
            }
            Modal::Review(quote) => (tr("Create server"), view::review(self, quote, palette), tr("Create server")),
            Modal::Forget => (tr("Forget token"), view::forget(palette), tr("Forget")),
        };
        Some(ModalContent { title, body, accept, cancel: tr("Cancel"), cautious: true, width: DIALOG_WIDTH })
    }

    fn modal_accepted(&mut self, shell: &mut Shell<'_, Modal>, modal: Modal) -> Task<Message> {
        self.read(shell);
        match modal {
            Modal::Review(quote) if quote.run == self.quote_run && self.result.is_none() => {
                self.create_run = self.next();
                self.result = Some(Outcome::Creating);
                let run = self.create_run;
                self.send(shell, HetznerCommand::Create { run, quote: quote.run });
            }
            Modal::Review(_) => {}
            Modal::Delete(deletion) => {
                if deletion.run == self.plan_run && self.confirm == deletion.name && !self.deleting() {
                    self.delete_run = self.next();
                    self.removal = Some(Removal::Deleting { id: deletion.id, name: deletion.name });
                    let (run, plan) = (self.delete_run, deletion.run);
                    let typed = std::mem::take(&mut self.confirm);
                    self.send(shell, HetznerCommand::Delete { run, plan, typed });
                }
            }
            Modal::Forget => self.load(shell, |run| HetznerCommand::ForgetToken { run }),
        }
        Task::none()
    }

    fn modal_refuses(&mut self, modal: &mut Modal) -> bool {
        matches!(modal, Modal::Delete(deletion) if self.confirm != deletion.name)
    }

    fn modal_enter(&self, modal: &Modal) -> Enter {
        match modal {
            // The name is being typed: Enter neither deletes nor throws the dialog away.
            Modal::Delete(_) => Enter::Ignored,
            Modal::Review(_) | Modal::Forget => Enter::Declines,
        }
    }
}

#[cfg(test)]
mod tests;
