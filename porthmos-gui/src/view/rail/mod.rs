//! The main menu: the dark column of named places at the left of the window.

use iced::widget::{button as button_widget, column, container, row, scrollable, space, tooltip};
use iced::{Alignment, Background, Element, Length};
use porthmos_core::i18n;
use porthmos_ui::SANS;
use porthmos_ui::spacing::{MD, XS};

use super::button::{accent_icon, hinted_if, ringed, with_keys};
use super::{filled, label};
use crate::app::{App, Column, Message};
use crate::geometry::{HAIRLINE, MENU_WIDTH};
use crate::icons::Icon;
use crate::shortcuts::Action;
use crate::theme::{Palette, chrome};
use crate::workspace::Workspace;

pub const ITEM_HEIGHT: f32 = 36.0;
pub const MARK_WIDTH: f32 = 3.0;
const ICON_GAP: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rail {
    New,
    Servers,
    Files,
    Transfers,
    Terminals,
    Snippets,
    Settings,
}

impl Rail {
    pub const ALL: [Rail; 7] =
        [Rail::New, Rail::Servers, Rail::Files, Rail::Transfers, Rail::Terminals, Rail::Snippets, Rail::Settings];

    /// The menu entry a page belongs to. Pages opened from a server belong to Servers.
    pub fn of(workspace: Workspace) -> Option<Rail> {
        Some(match workspace {
            Workspace::Files => Rail::Files,
            Workspace::Connections
            | Workspace::Keys
            | Workspace::Health(_)
            | Workspace::Logs
            | Workspace::Feature(..) => Rail::Servers,
            Workspace::Snippets => Rail::Snippets,
            Workspace::Terminals => Rail::Terminals,
            Workspace::Transfers | Workspace::Audit => Rail::Transfers,
            Workspace::Settings => Rail::Settings,
            Workspace::Search => return None,
        })
    }

    /// The action that opens the entry; `None` for New, which only opens a form.
    pub fn action(self, connected: bool) -> Option<Action> {
        Some(match self {
            Rail::New => return None,
            Rail::Servers if connected => Action::ShowHealth,
            Rail::Servers => Action::ShowConnections,
            Rail::Files => Action::ShowFiles,
            Rail::Transfers => Action::ShowActivity,
            Rail::Terminals => Action::ShowTerminals,
            Rail::Snippets => Action::ShowSnippets,
            Rail::Settings => Action::Settings,
        })
    }

    pub fn title(self) -> String {
        i18n::text(match self {
            Rail::New => "gui.rail.new",
            Rail::Servers => "gui.rail.servers",
            Rail::Files => "gui.rail.files",
            Rail::Transfers => "gui.rail.transfers",
            Rail::Terminals => "gui.rail.terminals",
            Rail::Snippets => "gui.rail.snippets",
            Rail::Settings => "gui.rail.settings",
        })
    }

    fn icon(self) -> Icon {
        match self {
            Rail::New => Icon::Add,
            Rail::Servers => Icon::Computer,
            Rail::Files => Icon::RailFiles,
            Rail::Transfers => Icon::Sync,
            Rail::Terminals => Icon::RemoteTerminal,
            Rail::Snippets => Icon::Terminal,
            Rail::Settings => Icon::RailSettings,
        }
    }
}

pub fn item_face(chrome: &Palette, selected: bool, status: button_widget::Status) -> button_widget::Style {
    let hovered = matches!(status, button_widget::Status::Hovered | button_widget::Status::Pressed);
    let fill = match (selected, hovered) {
        (true, _) => chrome.row_focus,
        (false, true) => chrome.row_focus_inactive,
        (false, false) => iced::Color::TRANSPARENT,
    };
    button_widget::Style {
        background: Some(Background::Color(fill)),
        text_color: chrome.fg,
        ..button_widget::Style::default()
    }
}

fn item<'a>(app: &'a App, rail: Rail, words: bool) -> Element<'a, Message> {
    let palette = chrome(app.palette());
    let selected = Rail::of(app.workspace()) == Some(rail);
    let tint = if rail == Rail::New { palette.ok } else { palette.accent };
    let mut line = row![accent_icon(rail.icon(), tint)].spacing(ICON_GAP).align_y(Alignment::Center);
    if words {
        line = line.push(iced::widget::text(rail.title()).size(porthmos_ui::text::BODY).font(SANS));
    }
    let bar = if selected { palette.accent } else { iced::Color::TRANSPARENT };
    let bar = container(space()).width(Length::Fixed(MARK_WIDTH)).height(Length::Fill).style(filled(bar));
    let body = container(line).center_y(Length::Fill);
    let body = if words { body } else { body.center_x(Length::Fill) };
    let lead = if words { MD - MARK_WIDTH } else { 0.0 };
    let face = row![bar, space().width(Length::Fixed(lead)), body];
    let button = button_widget(face)
        .padding(0)
        .width(Length::Fill)
        .height(Length::Fixed(ITEM_HEIGHT))
        .on_press(Message::RailChosen(rail))
        .style(move |_, status| item_face(&palette, selected, status));
    let hint = match rail.action(!app.sessions().is_empty()) {
        Some(action) => with_keys(app.shortcuts(), rail.title(), action),
        None => rail.title(),
    };
    let hinted = hinted_if(button.into(), (!words).then_some(hint), tooltip::Position::Right, &palette);
    let focused = matches!(app.column(), Column::Menu(index) if Rail::ALL[index] == rail);
    ringed(hinted, focused, &palette)
}

pub fn menu(app: &App, width: f32) -> Element<'_, Message> {
    let palette = chrome(app.palette());
    let words = width >= MENU_WIDTH;
    let divider = || container(space()).width(Length::Fill).height(Length::Fixed(HAIRLINE)).style(filled(palette.line));
    let mut items = column![item(app, Rail::New, words), divider(), item(app, Rail::Servers, words)].spacing(XS);
    items = items.push(divider());
    if words {
        items = items.push(container(label(i18n::text("gui.rail.tools"), palette.fg_dim)).padding([XS, MD]));
    }
    for rail in [Rail::Files, Rail::Transfers, Rail::Terminals, Rail::Snippets] {
        items = items.push(item(app, rail, words));
    }
    items = items.push(divider()).push(item(app, Rail::Settings, words));
    let items = scrollable(items)
        .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::hidden()))
        .height(Length::Fill);
    container(items)
        .padding([XS, 0.0])
        .width(Length::Fixed(width))
        .height(Length::Fill)
        .style(filled(palette.window))
        .into()
}

#[cfg(test)]
mod tests;
