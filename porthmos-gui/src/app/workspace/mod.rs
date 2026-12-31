use crate::history_view::HistoryState;
use iced::Task;
use porthmos_core::Command;

use super::{App, Message, PanelSide};
use crate::geometry::{Blades, Frame, agent_needs, frame};
use crate::view::rail::Rail;
use crate::workspace::{HealthSection, Workspace};

impl App {
    pub fn workspace(&self) -> Workspace {
        self.workspace
    }

    pub fn frame(&self) -> Frame {
        frame(self.window_size, self.blades(), self.agent_open(), self.wanted_agent_width)
    }

    pub(in crate::app) fn agent_fits(&self) -> Result<(), f32> {
        let with_agent = frame(self.window_size, self.blades(), true, self.wanted_agent_width);
        if with_agent.agent > 0.0 { Ok(()) } else { Err(agent_needs(with_agent.side())) }
    }

    /// Settings lists its categories; a server page has the server list and the pages of the server. A tool page has
    /// the whole width.
    fn blades(&self) -> Blades {
        match Rail::of(self.workspace) {
            // The connections page is its own list.
            _ if self.workspace == Workspace::Connections => Blades { list: false, resource: true },
            Some(Rail::Settings) => Blades { list: true, resource: false },
            Some(Rail::Servers) => Blades { list: true, resource: true },
            _ => Blades::default(),
        }
    }

    /// A server chosen in the list blade: its pages take over, staying on the same one where it follows the server.
    pub(in crate::app) fn server_chosen(&mut self, index: usize) {
        if !self.modals.is_empty() || self.closing {
            return;
        }
        self.sessions.set_active(index);
        self.active = PanelSide::Remote;
        if !matches!(self.workspace, Workspace::Health(_) | Workspace::Logs) {
            self.show_health_section(HealthSection::Overview);
        }
    }

    pub(in crate::app) fn show_activity(&mut self) {
        self.show_view(Workspace::Transfers);
        self.queue.reopened();
        self.history.get_or_insert_with(|| HistoryState::new(Vec::new()));
        self.history_scroll = 0.0;
        self.core.send(Command::ListHistory);
    }

    pub fn set_workspace(&mut self, next: Workspace) {
        if self.workspace == next {
            return;
        }
        self.dismiss_inline_editors();
        self.cancel_drag();
        match self.workspace {
            Workspace::Settings => self.leave_settings(),
            Workspace::Search => self.drop_search(),
            _ => {}
        }
        self.workspace = next;
        self.column = super::columns::Column::Content;
    }

    pub(in crate::app) fn show_view(&mut self, next: Workspace) {
        self.set_workspace(next);
        self.drawer.focused = false;
        self.history_focused = false;
    }

    pub(in crate::app) fn show_health_section(&mut self, section: HealthSection) {
        self.show_view(Workspace::Health(section));
    }

    pub(in crate::app) fn keep_bottom_panel_on_screen(&mut self) {
        if !self.workspace.shows_bottom_panel() {
            self.set_workspace(Workspace::Files);
        }
    }

    pub(in crate::app) fn rail_chosen(&mut self, rail: Rail) -> Task<Message> {
        let shown = Rail::of(self.workspace) == Some(rail) && self.workspace != Workspace::Audit;
        if !self.modals.is_empty() || self.closing || shown {
            return Task::none();
        }
        match rail.action(!self.sessions.is_empty()) {
            Some(action) => self.perform(action),
            None => self.handle(Message::ManagerAddPressed),
        }
    }
}

#[cfg(test)]
mod tests;
