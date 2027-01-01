//! The desktop half of resources: what runs on a server, who owns it and how it differs from a manifest.
//! Nothing here changes a server or the manifest.

use std::path::PathBuf;

use iced::Task;
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::{Command, Envelope};
use porthmos_feature_resources::{ID as RESOURCES_ID, Inspected, Listing, Manifest, ResourcesCommand};
use porthmos_feature_resources::{Routed, Told, Worked};

use super::labels::{Id, Label, labels};
use super::{FeatureAction, FeatureId, FeatureView, Page, RailEntry, RailGroup, Shell};
use crate::icons::Icon;
use crate::theme::Palette;
use crate::view::text_fit::fit;

pub mod history;
mod network;
mod node;
pub mod search;
pub mod view;
mod workloads;

const SHOW: &str = "show_resources";
const SEARCH: &str = "search_containers";
const SEARCH_INPUT: &str = "resources-search";
/// The most manifest problems listed, and the widest each may be.
const PROBLEMS: usize = 10;
const PROBLEM_CELLS: usize = 200;

#[derive(Debug, Clone)]
pub enum Message {
    Connection(String),
    Refresh,
    /// Go and connect to a server.
    Connections,
    /// Choose the folder of a checked-out manifest repository.
    Browse,
    /// What the folder holds; `None` when the dialog was closed.
    Loaded(Option<Loaded>),
    Environment(String),
    /// The name the manifest gives the shown server.
    Host(String),
    /// The text to find in the containers, listening ports and services of connected servers.
    Query(String),
    Search,
    CloseSearch,
    /// Search one group or tag only, or all connected servers.
    Scope(Option<Id>),
}

#[derive(Debug, Clone)]
pub struct Loaded {
    root: PathBuf,
    result: Result<Box<Manifest>, String>,
}

#[derive(Default)]
pub struct Resources {
    pub(crate) connections: Vec<String>,
    /// Their groups and tags.
    pub(crate) labels: Vec<Label>,
    pub(crate) connection: Option<String>,
    /// The server the latest request was for.
    asked: Option<String>,
    run: u64,
    /// The answer to it; `None` while it is on the way.
    pub(crate) listing: Option<Listing>,
    /// Ports and certificates of the same request, which arrive on their own.
    inspected: Option<Inspected>,
    /// Services and Node apps of it, likewise.
    worked: Option<Worked>,
    /// The Node's routes and announcements of it, each on its own.
    routed: Option<Routed>,
    told: Option<Told>,
    root: Option<PathBuf>,
    pub(crate) manifest: Option<Box<Manifest>>,
    pub(crate) problem: Option<String>,
    pub(crate) environment: Option<String>,
    pub(crate) host: Option<String>,
    pub(crate) history: history::History,
    pub(crate) search: search::Search,
}

/// Reads and checks a manifest folder.
pub fn read_manifest(root: PathBuf) -> Loaded {
    let result = porthmos_feature_resources::load(&root).map(Box::new).map_err(|errors| {
        let lines = errors.iter().take(PROBLEMS).map(|error| fit(&error.to_string(), PROBLEM_CELLS));
        lines.collect::<Vec<_>>().join("\n")
    });
    Loaded { root, result }
}

async fn pick() -> Option<Loaded> {
    let folder = rfd::AsyncFileDialog::new().pick_folder().await?;
    Some(read_manifest(folder.path().to_path_buf()))
}

impl Resources {
    /// Keeps the choice of server valid: the open ones, starting from the active tab.
    fn read(&mut self, shell: &Shell<'_, ()>) {
        self.connections = shell.open.clone();
        self.labels = labels(shell.entries, &shell.open);
        // A group or tag with no server left is not kept as an invisible limit.
        self.search.scope.take_if(|id| !self.labels.iter().any(|label| label.id == *id));
        if self.connection.as_ref().is_none_or(|name| !self.connections.contains(name)) {
            self.choose(shell.active.clone().or_else(|| self.connections.first().cloned()));
        }
    }

    /// The manifest's name for a server belongs to the server it was chosen for.
    fn choose(&mut self, connection: Option<String>) {
        if self.connection != connection {
            self.connection = connection;
            self.host = self.manifest.as_ref().filter(|m| m.hosts.len() == 1).map(|m| m.hosts[0].clone());
        }
    }

    fn list(&mut self, shell: &mut Shell<'_, ()>) {
        let Some(connection) = self.connection.clone() else {
            return;
        };
        self.run += 1;
        self.listing = None;
        self.inspected = None;
        self.worked = None;
        self.routed = None;
        self.told = None;
        self.asked = Some(connection.clone());
        let list = ResourcesCommand::List { run: self.run, connection: connection.clone() };
        let inspect = ResourcesCommand::Inspect { run: self.run, connection: connection.clone() };
        let workloads = ResourcesCommand::Workloads { run: self.run, connection: connection.clone() };
        let node = ResourcesCommand::AskNode { run: self.run, connection };
        for command in [list, inspect, workloads, node] {
            shell.send(Command::Feature(Envelope::new(RESOURCES_ID, command)));
        }
    }

    /// The open servers a search reads: all, or those of the chosen group or tag.
    fn searched(&self) -> Vec<String> {
        let chosen = self.labels.iter().find(|label| Some(&label.id) == self.search.scope.as_ref());
        let within = |name: &&String| chosen.is_none_or(|label| label.servers.contains(*name));
        self.connections.iter().filter(within).cloned().collect()
    }

    fn ask(shell: &mut Shell<'_, ()>, requests: Vec<(u64, String)>) {
        for (run, connection) in requests {
            let list = ResourcesCommand::List { run, connection: connection.clone() };
            let inspect = ResourcesCommand::Inspect { run, connection: connection.clone() };
            for command in [list, inspect, ResourcesCommand::Workloads { run, connection }] {
                shell.send(Command::Feature(Envelope::new(RESOURCES_ID, command)));
            }
        }
    }

    /// The answer for the chosen server, never one left over from another.
    pub(crate) fn current(&self) -> Option<&Listing> {
        self.listing.as_ref().filter(|_| self.asked == self.connection)
    }

    pub(crate) fn inspected(&self) -> Option<&Inspected> {
        self.inspected.as_ref().filter(|_| self.asked == self.connection)
    }

    pub(crate) fn worked(&self) -> Option<&Worked> {
        self.worked.as_ref().filter(|_| self.asked == self.connection)
    }

    pub(crate) fn routed(&self) -> Option<&Routed> {
        self.routed.as_ref().filter(|_| self.asked == self.connection)
    }

    pub(crate) fn told(&self) -> Option<&Told> {
        self.told.as_ref().filter(|_| self.asked == self.connection)
    }

    /// The chosen server was asked, so an answer that is not here is on the way.
    pub(crate) fn asked_here(&self) -> bool {
        self.asked.is_some() && self.asked == self.connection
    }

    /// An answer is still on the way. The Node's announcements are not waited for: a quiet Node is slow to answer.
    pub(crate) fn waiting(&self) -> bool {
        let missing = self.listing.is_none() || self.inspected.is_none() || self.worked.is_none();
        missing && self.asked.is_some() && self.asked == self.connection
    }

    fn loaded(&mut self, loaded: Loaded) {
        self.root = Some(loaded.root);
        match loaded.result {
            Ok(manifest) => {
                let keep = |chosen: &mut Option<String>, offered: Vec<&String>| {
                    if chosen.as_ref().is_none_or(|name| !offered.contains(&name)) {
                        // Only a single choice is made for the person.
                        *chosen = (offered.len() == 1).then(|| offered[0].clone());
                    }
                };
                keep(&mut self.environment, manifest.environments.keys().collect());
                keep(&mut self.host, manifest.hosts.iter().collect());
                self.manifest = Some(manifest);
                self.problem = None;
            }
            // An old copy must not pass for what the folder says now.
            Err(problem) => {
                self.manifest = None;
                self.problem = Some(problem);
            }
        }
    }
}

impl FeatureView for Resources {
    type Message = Message;
    type Modal = ();

    const ID: FeatureId = RESOURCES_ID;

    fn event(&mut self, shell: &mut Shell<'_, ()>, event: &Envelope) -> Task<Message> {
        self.read(shell);
        if let Some(listing) = event.payload::<Listing>() {
            if listing.run == self.run {
                self.listing = Some(listing.clone());
            }
            Self::ask(shell, self.search.listed(listing));
        }
        if let Some(inspected) = event.payload::<Inspected>() {
            if inspected.run == self.run {
                self.inspected = Some(inspected.clone());
            }
            Self::ask(shell, self.search.inspected(inspected));
        }
        if let Some(worked) = event.payload::<Worked>() {
            if worked.run == self.run {
                self.worked = Some(worked.clone());
            }
            Self::ask(shell, self.search.worked(worked));
        }
        if let Some(routed) = event.payload::<Routed>()
            && routed.run == self.run
        {
            self.routed = Some(routed.clone());
        }
        if let Some(told) = event.payload::<Told>()
            && told.run == self.run
        {
            self.told = Some(told.clone());
        }
        Task::none()
    }

    fn update(&mut self, shell: &mut Shell<'_, ()>, message: Message) -> Task<Message> {
        self.read(shell);
        match message {
            Message::Connection(name) => {
                self.choose(Some(name));
                self.list(shell);
            }
            Message::Refresh => {
                self.list(shell);
                shell.send(Command::ReadChangeAudit);
                if let Some(root) = self.root.clone() {
                    return Task::perform(async move { Some(read_manifest(root)) }, Message::Loaded);
                }
            }
            Message::Connections => shell.show_connections(),
            Message::Browse => return Task::perform(pick(), Message::Loaded),
            Message::Loaded(Some(loaded)) => self.loaded(loaded),
            Message::Loaded(None) => {}
            Message::Environment(name) => self.environment = Some(name),
            Message::Host(name) => self.host = Some(name),
            Message::Query(text) => self.search.query = text,
            Message::Search => {
                let searched = self.searched();
                Self::ask(shell, self.search.start(&searched));
            }
            Message::Scope(scope) => self.search.scope = scope,
            Message::CloseSearch => self.search.close(),
        }
        Task::none()
    }

    fn rail_entry(&self) -> Option<RailEntry> {
        let title = i18n::text("gui.resources.title");
        Some(RailEntry { group: RailGroup::Server, priority: 35, title, action: SHOW })
    }

    fn page<'a>(&'a self, palette: &'a Palette, _width: f32) -> Option<Page<'a, Message>> {
        Some(Page {
            // The page's mark is painted in one colour, so it must be an outline.
            icon: Icon::Docker,
            title: i18n::text("gui.resources.title"),
            summary: view::summary(self),
            controls: view::controls(self, palette),
            body: view::body(self, palette),
        })
    }

    fn actions() -> &'static [FeatureAction] {
        &[
            FeatureAction { name: SHOW, title: || tr("Show resources") },
            FeatureAction { name: SEARCH, title: || tr("Search containers, ports and services on all servers") },
        ]
    }

    fn run_action(&mut self, shell: &mut Shell<'_, ()>, name: &'static str) -> Task<Message> {
        if name == SEARCH {
            self.read(shell);
            shell.show(RESOURCES_ID);
            return iced::widget::operation::focus(SEARCH_INPUT);
        }
        if name == SHOW {
            self.read(shell);
            shell.show(RESOURCES_ID);
            self.list(shell);
            shell.send(Command::ReadChangeAudit);
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests;
