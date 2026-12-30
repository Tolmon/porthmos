//! Keyboard movement across the columns of the window: menu, list and content.

use iced::Task;
use iced::keyboard::{self, key::Named};

use super::{App, Message, PanelSide};
use crate::shortcuts::{self, Action, KeyPress};
use crate::view::rail::Rail;
use crate::view::side;
use crate::workspace::Workspace;

/// The column the keyboard is in, with the row it is on. The content keeps its own cursors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Menu(usize),
    List(usize),
    Content,
}

impl App {
    pub fn column(&self) -> Column {
        self.column
    }

    /// The keys the menu and list columns take for themselves; `None` leaves the press to the page.
    pub(in crate::app) fn column_key(&mut self, press: &KeyPress) -> Option<Task<Message>> {
        if self.filtering.is_some() {
            return None;
        }
        let (key, modifiers) = shortcuts::effective(press);
        let action = self.shortcuts.action_for(&key, modifiers);
        match action {
            Some(Action::ColumnLeft | Action::ColumnRight) => return Some(self.perform(action?)),
            Some(Action::SwitchPanel) => self.column = Column::Content,
            _ => {}
        }
        let (row, rows) = match self.column {
            Column::Menu(row) => (row, Rail::ALL.len()),
            Column::List(row) => (row, side::items(self).len()),
            Column::Content => return None,
        };
        if press.key == keyboard::Key::Named(Named::Escape) {
            return Some(self.column_back(press));
        }
        let last = rows.saturating_sub(1);
        let row = match action? {
            Action::MoveUp => row.saturating_sub(1),
            Action::MoveDown => (row + 1).min(last),
            Action::PageUp | Action::Home => 0,
            Action::PageDown | Action::End => last,
            Action::Open => return Some(self.open_column_row()),
            _ => return None,
        };
        self.column = match self.column {
            Column::Menu(_) => Column::Menu(row),
            _ => Column::List(row),
        };
        Some(Task::none())
    }

    fn menu_column(&self) -> Column {
        let shown = Rail::of(self.workspace);
        Column::Menu(Rail::ALL.iter().position(|rail| Some(*rail) == shown).unwrap_or(0))
    }

    fn list_column(&self) -> Option<Column> {
        let items = side::items(self);
        let shown = self.frame().side > 0.0 && !items.is_empty();
        shown.then(|| Column::List(items.iter().position(|item| item.selected).unwrap_or(0)))
    }

    pub(in crate::app) fn column_left(&mut self) {
        let two_panels = self.workspace.shows_files() && self.shown_side().is_none();
        self.column = match self.column {
            Column::Content if two_panels && self.active == PanelSide::Remote => {
                self.active = PanelSide::Local;
                Column::Content
            }
            Column::Content => self.list_column().unwrap_or_else(|| self.menu_column()),
            Column::List(_) | Column::Menu(_) => self.menu_column(),
        };
    }

    pub(in crate::app) fn column_right(&mut self) {
        self.column = match self.column {
            Column::Menu(_) => self.list_column().unwrap_or(Column::Content),
            Column::List(_) => Column::Content,
            Column::Content => {
                if self.workspace.shows_files() && self.shown_side().is_none() && !self.sessions.is_empty() {
                    self.active = PanelSide::Remote;
                }
                Column::Content
            }
        };
    }

    fn open_column_row(&mut self) -> Task<Message> {
        match self.column {
            Column::Menu(row) => {
                let rail = Rail::ALL[row];
                let task =
                    if Rail::of(self.workspace) == Some(rail) { Task::none() } else { self.perform(rail.action()) };
                self.column = self.list_column().unwrap_or(Column::Content);
                task
            }
            Column::List(row) => {
                self.column = Column::Content;
                // Pressing the shown page again would toggle some of them closed.
                match side::items(self).into_iter().nth(row).filter(|item| !item.selected) {
                    Some(item) => self.handle(item.press),
                    None => Task::none(),
                }
            }
            Column::Content => Task::none(),
        }
    }

    /// Escape in the content goes back a column, unless it still has a filter to clear.
    pub(in crate::app) fn escape_leaves_content(&self) -> bool {
        let filtered = || self.panel_of(self.active).is_some_and(|panel| panel.filter().is_some());
        self.filtering.is_none() && !(self.workspace.shows_files() && filtered())
    }

    pub(in crate::app) fn column_back(&mut self, press: &KeyPress) -> Task<Message> {
        match self.column {
            Column::Content => self.column = self.list_column().unwrap_or_else(|| self.menu_column()),
            Column::List(_) => self.column = self.menu_column(),
            // Past the menu, Escape leaves the page as it always has.
            Column::Menu(_) if self.workspace == Workspace::Settings => return self.settings_key(press),
            Column::Menu(_) => self.set_workspace(Workspace::Files),
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests;
