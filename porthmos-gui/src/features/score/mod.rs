//! The desktop half of the security score: choose a server, ask for a check, show what was found and how to fix it.
//! Nothing here changes a server.

use iced::Task;
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::{Command, Envelope};
use porthmos_feature_score::{ID as SCORE_ID, ScoreCommand, Scored};

use super::{FeatureAction, FeatureId, FeatureView, Page, RailEntry, RailGroup, Shell};
use crate::icons::Icon;
use crate::theme::Palette;

pub mod view;

const SHOW: &str = "show_score";

#[derive(Debug, Clone)]
pub enum Message {
    Connection(String),
    Refresh,
    /// Go and connect to a server.
    Connections,
}

#[derive(Default)]
pub struct Score {
    pub(crate) connections: Vec<String>,
    pub(crate) connection: Option<String>,
    /// The server the latest request was for.
    asked: Option<String>,
    run: u64,
    /// The answer to it; `None` while it is on the way.
    answer: Option<Scored>,
}

impl Score {
    /// Keeps the choice of server valid: the open ones, starting from the active tab.
    fn read(&mut self, shell: &Shell<'_, ()>) {
        self.connections = shell.open.clone();
        if self.connection.as_ref().is_none_or(|name| !self.connections.contains(name)) {
            self.connection = shell.active.clone().or_else(|| self.connections.first().cloned());
        }
    }

    fn check(&mut self, shell: &mut Shell<'_, ()>) {
        let Some(connection) = self.connection.clone() else {
            return;
        };
        self.run += 1;
        self.answer = None;
        self.asked = Some(connection.clone());
        let command = ScoreCommand::Check { run: self.run, connection };
        shell.send(Command::Feature(Envelope::new(SCORE_ID, command)));
    }

    /// The answer for the chosen server, never one left over from another.
    pub(crate) fn current(&self) -> Option<&Scored> {
        self.answer.as_ref().filter(|_| self.asked == self.connection)
    }

    pub(crate) fn waiting(&self) -> bool {
        self.answer.is_none() && self.asked.is_some() && self.asked == self.connection
    }
}

impl FeatureView for Score {
    type Message = Message;
    type Modal = ();

    const ID: FeatureId = SCORE_ID;

    fn event(&mut self, shell: &mut Shell<'_, ()>, event: &Envelope) -> Task<Message> {
        self.read(shell);
        if let Some(scored) = event.payload::<Scored>()
            && scored.run == self.run
        {
            self.answer = Some(scored.clone());
        }
        Task::none()
    }

    fn update(&mut self, shell: &mut Shell<'_, ()>, message: Message) -> Task<Message> {
        self.read(shell);
        match message {
            Message::Connection(name) => {
                self.connection = Some(name);
                self.check(shell);
            }
            Message::Refresh => self.check(shell),
            Message::Connections => shell.show_connections(),
        }
        Task::none()
    }

    fn rail_entry(&self) -> Option<RailEntry> {
        let title = i18n::text("gui.score.title");
        Some(RailEntry { group: RailGroup::Server, priority: 36, title, action: SHOW })
    }

    fn page<'a>(&'a self, palette: &'a Palette, _width: f32) -> Option<Page<'a, Message>> {
        Some(Page {
            icon: Icon::RailScore,
            title: i18n::text("gui.score.title"),
            summary: view::summary(self),
            controls: view::controls(self, palette),
            body: view::body(self, palette),
        })
    }

    fn actions() -> &'static [FeatureAction] {
        &[FeatureAction { name: SHOW, title: || tr("Show security score") }]
    }

    fn run_action(&mut self, shell: &mut Shell<'_, ()>, name: &'static str) -> Task<Message> {
        if name == SHOW {
            self.read(shell);
            shell.show(SCORE_ID);
            self.check(shell);
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests;
