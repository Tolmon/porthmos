//! The desktop half of the Node page: what the server's Node can do, and the plan that installs or updates it.
//! Nothing here changes a server; the plan is read and approved on the Plans page.

use iced::Task;
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::{Command, Envelope};
use porthmos_feature_node::{Answered, ID as NODE_ID, Node, NodeCommand};

use super::{FeatureAction, FeatureId, FeatureView, Page, RailEntry, RailGroup, Shell};
use crate::icons::Icon;
use crate::theme::Palette;

pub mod view;

const SHOW: &str = "show_node";
/// The built-in blueprint that installs the Node, and updates one that is older than its latest release.
pub const BLUEPRINT: &str = "node";

#[derive(Debug, Clone)]
pub enum Message {
    Connection(String),
    Refresh,
    /// Go and connect to a server.
    Connections,
    /// Show the plan that installs or updates the Node.
    Plan,
    /// Fold or unfold the old-Node banner.
    Fold,
}

#[derive(Default)]
pub struct NodePage {
    pub(crate) connections: Vec<String>,
    pub(crate) connection: Option<String>,
    /// The server the latest question was for.
    asked: Option<String>,
    run: u64,
    /// The answer to it; `None` while it is on the way.
    answer: Option<Answered>,
    pub(crate) folded: bool,
}

impl NodePage {
    /// Keeps the choice of server valid: the open ones, starting from the active tab.
    fn read(&mut self, shell: &Shell<'_, ()>) {
        self.connections = shell.open.clone();
        if self.connection.as_ref().is_none_or(|name| !self.connections.contains(name)) {
            self.connection = shell.active.clone().or_else(|| self.connections.first().cloned());
        }
    }

    fn ask(&mut self, shell: &mut Shell<'_, ()>) {
        let Some(connection) = self.connection.clone() else {
            return;
        };
        self.run += 1;
        self.answer = None;
        self.asked = Some(connection.clone());
        let command = NodeCommand::Ask { run: self.run, connection };
        shell.send(Command::Feature(Envelope::new(NODE_ID, command)));
    }

    /// The answer about the chosen server, never one left over from another. `Some(None)`: not connected.
    pub(crate) fn current(&self) -> Option<Option<&Node>> {
        self.answer.as_ref().filter(|_| self.asked == self.connection).map(|answer| answer.node.as_ref())
    }

    pub(crate) fn waiting(&self) -> bool {
        self.answer.is_none() && self.asked.is_some() && self.asked == self.connection
    }
}

impl FeatureView for NodePage {
    type Message = Message;
    type Modal = ();

    const ID: FeatureId = NODE_ID;

    fn event(&mut self, shell: &mut Shell<'_, ()>, event: &Envelope) -> Task<Message> {
        self.read(shell);
        if let Some(answered) = event.payload::<Answered>()
            && answered.run == self.run
        {
            self.answer = Some(answered.clone());
        }
        Task::none()
    }

    fn update(&mut self, shell: &mut Shell<'_, ()>, message: Message) -> Task<Message> {
        self.read(shell);
        match message {
            Message::Connection(name) => {
                self.connection = Some(name);
                self.ask(shell);
            }
            Message::Refresh => self.ask(shell),
            Message::Connections => shell.show_connections(),
            Message::Plan => {
                if let Some(connection) = self.connection.clone() {
                    shell.plan(connection, BLUEPRINT);
                }
            }
            Message::Fold => self.folded = !self.folded,
        }
        Task::none()
    }

    fn rail_entry(&self) -> Option<RailEntry> {
        let title = i18n::text("gui.node.title");
        Some(RailEntry { group: RailGroup::Server, priority: 38, title, action: SHOW })
    }

    fn page<'a>(&'a self, palette: &'a Palette, _width: f32) -> Option<Page<'a, Message>> {
        Some(Page {
            icon: Icon::RailNode,
            title: i18n::text("gui.node.title"),
            summary: view::summary(self),
            controls: view::controls(self, palette),
            body: view::body(self, palette),
        })
    }

    fn actions() -> &'static [FeatureAction] {
        &[FeatureAction { name: SHOW, title: || tr("Show Porthmos Node") }]
    }

    fn run_action(&mut self, shell: &mut Shell<'_, ()>, name: &'static str) -> Task<Message> {
        if name == SHOW {
            self.read(shell);
            shell.show(NODE_ID);
            self.ask(shell);
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests;
