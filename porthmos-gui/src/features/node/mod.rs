//! The desktop half of the Node page: what the server's Node can do and deploys, and the plan that installs or updates
//! it.
//! The one change made from here is silencing a check; a plan is read and approved on the Plans page.

use std::collections::BTreeMap;

use iced::Task;
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::{Command, Envelope};
use porthmos_feature_node::{
    Answered, Apps, CheckState, Checked, Checks, History, Hushed, ID as NODE_ID, Length, Listed, Node, NodeCommand,
    Part, Range, Recalled, Silence,
};

use super::{FeatureAction, FeatureId, FeatureView, Page, RailEntry, RailGroup, Shell};
use crate::icons::Icon;
use crate::theme::Palette;

pub mod alerts;
pub mod apps;
pub mod history;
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
    Tab(Tab),
    Range(Range),
    Container(String),
    /// Offer, or stop offering, how long to silence the alert of this group.
    Offer(String),
    Silence(String, Length),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Overview,
    History,
    Alerts,
    Apps,
}

/// What became of silencing one group on one server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Hush {
    Waiting,
    /// Every failing check is already silenced for at least as long.
    Longer,
    /// `None`: not connected.
    Done(Option<Silence>),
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
    pub(crate) tab: Tab,
    pub(crate) range: Range,
    pub(crate) container: Option<String>,
    history_run: u64,
    /// Asked for the server and range on screen; `history` is `None` while the answer is on the way.
    recalled: bool,
    history: Option<Recalled>,
    apps_run: u64,
    /// Asked for the server on screen; `apps` is `None` while the answer is on the way.
    listing: bool,
    apps: Option<Listed>,
    checks_run: u64,
    /// The servers the latest `checks` question went to.
    checks_asked: Vec<String>,
    /// Their answers; `None`: not connected.
    checked: BTreeMap<String, Option<Checks>>,
    /// The group whose lengths of silence are on screen.
    pub(crate) offering: Option<String>,
    silence_run: u64,
    /// By group and server: the request and what became of it.
    pub(crate) hushed: BTreeMap<(String, String), (u64, Hush)>,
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
        self.forget();
        self.asked = Some(connection.clone());
        let command = NodeCommand::Ask { run: self.run, connection };
        shell.send(Command::Feature(Envelope::new(NODE_ID, command)));
    }

    /// Asks every open server how its checks stand.
    fn ask_checks(&mut self, shell: &mut Shell<'_, ()>) {
        self.checks_run += 1;
        self.checked.clear();
        self.offering = None;
        self.hushed.clear();
        self.checks_asked = self.connections.clone();
        for connection in &self.connections {
            let command = NodeCommand::Checks { run: self.checks_run, connection: connection.clone() };
            shell.send(Command::Feature(Envelope::new(NODE_ID, command)));
        }
    }

    pub(crate) fn silencing(&self) -> bool {
        self.hushed.values().any(|(_, hush)| *hush == Hush::Waiting)
    }

    /// Silences the failing checks of `group` on every open server that has some.
    fn silence(&mut self, shell: &mut Shell<'_, ()>, group: &str, length: Length) {
        self.offering = None;
        let now = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or_default();
        let end = now.saturating_add(u64::try_from(length.duration().as_millis()).unwrap_or(u64::MAX));
        for connection in self.connections.clone() {
            let Some(Some(Checks::Read(report))) = self.checked(&connection) else { continue };
            let failing: Vec<_> = report
                .checks
                .iter()
                .filter(|check| check.group == group && check.state == CheckState::Failing)
                .collect();
            if failing.is_empty() {
                continue;
            }
            // A longer silence set on the server is not cut short.
            let names: Vec<String> = failing
                .iter()
                .filter(|check| check.silenced_until.is_none_or(|until| until < end))
                .map(|check| check.name.clone())
                .collect();
            self.silence_run += 1;
            let run = self.silence_run;
            let hush = if names.is_empty() { Hush::Longer } else { Hush::Waiting };
            self.hushed.insert((group.into(), connection.clone()), (run, hush));
            if !names.is_empty() {
                let command = NodeCommand::Silence { run, connection, group: group.into(), names, length };
                shell.send(Command::Feature(Envelope::new(NODE_ID, command)));
            }
        }
    }

    /// What `server` said; `None` while on the way or when it was not asked, `Some(None)`: not connected.
    pub(crate) fn checked(&self, server: &str) -> Option<Option<&Checks>> {
        self.checked.get(server).map(Option::as_ref)
    }

    /// Servers that were asked and have not answered.
    pub(crate) fn checking(&self) -> usize {
        self.connections
            .iter()
            .filter(|server| self.checks_asked.contains(server) && !self.checked.contains_key(*server))
            .count()
    }

    /// Drops the history, and any answer about it that is still on the way.
    fn forget(&mut self) {
        self.history_run += 1;
        self.recalled = false;
        self.history = None;
        self.apps_run += 1;
        self.listing = false;
        self.apps = None;
    }

    /// Asks for the apps when they are on screen and the server's Node answers.
    fn list(&mut self, shell: &mut Shell<'_, ()>) {
        let ready = matches!(self.current(), Some(Some(Node::Ready { .. })));
        let Some(connection) = self.connection.clone().filter(|_| ready && self.tab == Tab::Apps) else {
            return;
        };
        self.apps_run += 1;
        self.listing = true;
        self.apps = None;
        let command = NodeCommand::Apps { run: self.apps_run, connection };
        shell.send(Command::Feature(Envelope::new(NODE_ID, command)));
    }

    /// `None` while on the way, `Some(None)`: not connected.
    pub(crate) fn apps(&self) -> Option<Option<&Apps>> {
        self.apps.as_ref().map(|listed| listed.apps.as_ref())
    }

    /// Asks for the history when it is on screen and the server's Node records one.
    fn recall(&mut self, shell: &mut Shell<'_, ()>) {
        let records = self
            .current()
            .flatten()
            .is_some_and(|node| view::availability(node, Part::Metrics) == view::Availability::Available);
        let Some(connection) = self.connection.clone().filter(|_| records && self.tab == Tab::History) else {
            return;
        };
        self.history_run += 1;
        self.history = None;
        self.recalled = true;
        let command = NodeCommand::History { run: self.history_run, connection, range: self.range };
        shell.send(Command::Feature(Envelope::new(NODE_ID, command)));
    }

    /// `None` while on the way, `Some(None)`: not connected.
    pub(crate) fn history(&self) -> Option<Option<&History>> {
        self.history.as_ref().map(|recalled| recalled.history.as_ref())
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
            self.recall(shell);
            self.list(shell);
        }
        if let Some(listed) = event.payload::<Listed>()
            && listed.run == self.apps_run
        {
            self.apps = Some(listed.clone());
        }
        if let Some(recalled) = event.payload::<Recalled>()
            && recalled.run == self.history_run
        {
            self.history = Some(recalled.clone());
        }
        if let Some(checked) = event.payload::<Checked>()
            && checked.run == self.checks_run
        {
            self.checked.insert(checked.connection.clone(), checked.checks.clone());
        }
        if let Some(hushed) = event.payload::<Hushed>()
            && let Some((run, hush)) = self.hushed.get_mut(&(hushed.group.clone(), hushed.connection.clone()))
            && *run == hushed.run
        {
            *hush = Hush::Done(hushed.silence.clone());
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
            // A refresh would drop the answers on the way.
            Message::Refresh if self.tab == Tab::Alerts && self.silencing() => {}
            Message::Refresh if self.tab == Tab::Alerts => self.ask_checks(shell),
            Message::Refresh => self.ask(shell),
            Message::Connections => shell.show_connections(),
            Message::Plan => {
                if let Some(connection) = self.connection.clone() {
                    shell.plan(connection, BLUEPRINT);
                }
            }
            Message::Fold => self.folded = !self.folded,
            Message::Tab(tab) => {
                self.tab = tab;
                if tab == Tab::Alerts {
                    if !self.silencing() {
                        self.ask_checks(shell);
                    }
                } else if self.current().is_none() && !self.waiting() {
                    self.ask(shell);
                } else if tab == Tab::Apps && !self.listing {
                    self.list(shell);
                } else if !self.recalled {
                    self.recall(shell);
                }
            }
            Message::Range(range) => {
                self.range = range;
                self.history_run += 1;
                self.recalled = false;
                self.history = None;
                self.recall(shell);
            }
            Message::Container(name) => self.container = Some(name),
            Message::Offer(group) => {
                self.offering = (self.offering.as_ref() != Some(&group)).then_some(group);
            }
            Message::Silence(group, length) => self.silence(shell, &group, length),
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
            if self.tab == Tab::Alerts && !self.silencing() {
                self.ask_checks(shell);
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests;
