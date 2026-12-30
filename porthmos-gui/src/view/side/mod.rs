//! The blades between the menu and the content: the list of servers (or of settings categories) and the pages of the
//! chosen server.

use iced::widget::{button as button_widget, column, container, row, scrollable, space, text};
use iced::{Alignment, Background, Element, Length};
use porthmos_core::ResourceKind;
use porthmos_core::i18n;
use porthmos_core::i18n::label as tr;
use porthmos_core::profiles::ConnectionSource;
use porthmos_ui::spacing::{LG, MD, SM, XS};
use porthmos_ui::{SANS, SANS_SEMIBOLD};

use super::button::ringed;
use super::rail::{MARK_WIDTH, Rail};
use super::{filled, hairline_across, label};
use crate::app::{App, Column as Focus, Message};
use crate::features::RailGroup;
use crate::shortcuts::Action;
use crate::theme::{Palette, mix};
use crate::workspace::{HealthSection, Workspace};

const ROW: f32 = 32.0;
const TITLE_SIZE: f32 = 18.0;
const HOVER: f32 = 0.07;

pub fn empty_text(saved: usize) -> Option<String> {
    (saved == 0).then(|| tr("No saved connections yet"))
}

pub fn docker_pages() -> [(String, ResourceKind); 4] {
    [
        (tr("Images"), ResourceKind::Images),
        (tr("Volumes"), ResourceKind::Volumes),
        (tr("Networks"), ResourceKind::Networks),
        (tr("Compose"), ResourceKind::Projects),
    ]
}

pub fn page_title(workspace: Workspace) -> String {
    i18n::text(match workspace {
        Workspace::Connections => "gui.rail.saved",
        Workspace::Keys => "gui.rail.keys",
        Workspace::Logs => "gui.rail.logs",
        Workspace::Snippets => "gui.rail.snippets",
        Workspace::Terminals => "gui.rail.terminals",
        Workspace::Transfers => "gui.rail.transfers",
        Workspace::Audit => "gui.rail.audit",
        Workspace::Files | Workspace::Health(_) | Workspace::Settings | Workspace::Search | Workspace::Feature(..) => {
            "gui.rail.files"
        }
    })
}

/// One row of a blade. The view draws these and the keyboard walks them.
pub struct Item {
    pub title: String,
    pub selected: bool,
    pub nested: bool,
    /// A small group title above the row.
    pub heading: Option<String>,
    /// Dim words at the right of the row.
    pub note: Option<String>,
    pub press: Message,
}

impl Item {
    pub fn new(title: String, selected: bool, press: Message) -> Item {
        Item { title, selected, nested: false, heading: None, note: None, press }
    }
}

fn entry(app: &App, view: Workspace, action: Action) -> Item {
    Item::new(page_title(view), app.workspace() == view, Message::ActionRequested(action))
}

fn features(app: &App, group: RailGroup) -> Vec<(u8, Item)> {
    let entries = app.features().rail_entries().into_iter().filter(|(_, rail)| rail.group == group);
    entries
        .map(|(id, rail)| {
            let selected = app.workspace() == Workspace::Feature(id, group);
            let press = Message::ActionRequested(Action::Feature(id, rail.action));
            (rail.priority, Item::new(rail.title, selected, press))
        })
        .collect()
}

fn sorted(mut entries: Vec<(u8, Item)>) -> Vec<Item> {
    entries.sort_by_key(|(priority, _)| *priority);
    entries.into_iter().map(|(_, entry)| entry).collect()
}

/// The pages of the server in the active tab.
fn server(app: &App) -> Vec<Item> {
    let mut entries = Vec::new();
    let kind = app.containers().docker.kind;
    let chosen = match app.workspace() {
        Workspace::Health(section) => Some(section),
        _ => None,
    };
    for section in HealthSection::ALL {
        let nested = chosen == Some(section) && section == HealthSection::Containers;
        let press = if nested { Message::DockerViewChosen(None) } else { Message::HealthSectionChosen(section) };
        let selected = chosen == Some(section) && !(nested && kind.is_some());
        entries.push(Item::new(section.title(), selected, press));
        if nested {
            for (title, resource) in docker_pages() {
                let press = Message::DockerViewChosen(Some(resource));
                entries.push(Item { nested: true, ..Item::new(title, kind == Some(resource), press) });
            }
        }
    }
    entries.push(entry(app, Workspace::Logs, Action::ShowLogs));
    entries.extend(sorted(features(app, RailGroup::Server)));
    entries
}

/// The pages that work over every server.
fn shared(app: &App) -> Vec<Item> {
    let mut entries = features(app, RailGroup::Connections);
    entries.push((20, entry(app, Workspace::Keys, Action::ShowKeys)));
    entries.extend(features(app, RailGroup::Activity));
    sorted(entries)
}

/// The list blade's rows under Servers: the connections page, the open sessions, then the other saved connections.
fn servers(app: &App) -> Vec<Item> {
    let all = Message::ActionRequested(Action::ShowConnections);
    let here = app.workspace() == Workspace::Connections;
    let mut entries = vec![Item::new(i18n::text("gui.rail.all_connections"), here, all)];
    let on_server = matches!(app.workspace(), Workspace::Health(_) | Workspace::Logs);
    let tabs = app.sessions().names();
    let tier = |name: &str| {
        let found = app.manager().entries().iter().find(|entry| entry.name == name).and_then(|entry| entry.tier());
        found.map(super::environment::chip_text)
    };
    let noted = |name: &str, state: Option<String>| {
        let words: Vec<String> = [tier(name), state].into_iter().flatten().collect();
        (!words.is_empty()).then(|| words.join(" \u{b7} "))
    };
    for (index, tab) in tabs.iter().enumerate() {
        let title = if tab.healthy { tab.name.clone() } else { format!("! {}", tab.name) };
        let state = if tab.healthy { tr("connected") } else { tr("connection lost") };
        entries.push(Item {
            note: noted(&tab.name, Some(state)),
            ..Item::new(title, on_server && tab.active, Message::ServerChosen(index))
        });
    }
    for profile in app.manager().entries() {
        let saved = matches!(profile.source, ConnectionSource::Profile | ConnectionSource::SshConfig);
        if saved && !tabs.iter().any(|tab| tab.name == profile.name) {
            let press = Message::QuickConnectPressed(profile.name.clone());
            entries.push(Item { note: noted(&profile.name, None), ..Item::new(profile.name.clone(), false, press) });
        }
    }
    entries
}

/// The rows of the list blade of the shown page; empty when the page has none.
pub fn items(app: &App) -> Vec<Item> {
    match Rail::of(app.workspace()) {
        Some(Rail::Servers) => servers(app),
        Some(Rail::Settings) => super::settings::items(app),
        _ => Vec::new(),
    }
}

/// The rows of the resource blade of the shown page; empty when the page has none.
pub fn resource_items(app: &App) -> Vec<Item> {
    if Rail::of(app.workspace()) != Some(Rail::Servers) {
        return Vec::new();
    }
    let mut shared = shared(app);
    if app.sessions().is_empty() {
        return shared;
    }
    if let Some(first) = shared.first_mut() {
        first.heading = Some(tr("All servers"));
    }
    let mut entries = server(app);
    entries.extend(shared);
    entries
}

pub fn row_face(palette: &Palette, selected: bool, status: button_widget::Status) -> button_widget::Style {
    let hovered = matches!(status, button_widget::Status::Hovered | button_widget::Status::Pressed);
    let fill = match (selected, hovered) {
        (true, _) => palette.row_focus,
        (false, true) => mix(palette.bg, palette.fg_bright, HOVER),
        (false, false) => iced::Color::TRANSPARENT,
    };
    button_widget::Style {
        background: Some(Background::Color(fill)),
        text_color: if selected { palette.fg_focus } else { palette.fg },
        ..button_widget::Style::default()
    }
}

fn blade_row<'a>(item: Item, palette: &Palette) -> Element<'a, Message> {
    let palette = *palette;
    let selected = item.selected;
    let bar = if selected { palette.accent } else { iced::Color::TRANSPARENT };
    let bar = container(space()).width(Length::Fixed(MARK_WIDTH)).height(Length::Fill).style(filled(bar));
    let title = text(item.title).size(porthmos_ui::text::BODY).font(SANS).wrapping(text::Wrapping::None);
    let mut line = row![container(title).width(Length::Fill).clip(true)].spacing(SM).align_y(Alignment::Center);
    if let Some(note) = item.note {
        line = line.push(label(note, palette.fg_dim));
    }
    let indent = if item.nested { LG + LG } else { MD };
    let body = container(line).center_y(Length::Fill).padding(iced::Padding {
        left: indent - MARK_WIDTH,
        right: MD,
        ..iced::Padding::ZERO
    });
    button_widget(row![bar, body])
        .padding(0)
        .width(Length::Fill)
        .height(Length::Fixed(ROW))
        .on_press(item.press)
        .style(move |_, status| row_face(&palette, selected, status))
        .into()
}

/// A blade: its title, the small grey type under it, then rows the keyboard walks.
fn blade<'a>(
    app: &'a App, title: String, subtitle: Option<String>, lead: Option<Element<'a, Message>>, items: Vec<Item>,
    focus: fn(usize) -> Focus, width: f32,
) -> Element<'a, Message> {
    let palette = app.palette();
    let mut head = column![text(title).size(TITLE_SIZE).font(SANS_SEMIBOLD).color(palette.fg_bright)];
    if let Some(subtitle) = subtitle {
        head = head.push(label(subtitle, palette.fg_dim));
    }
    let mut rows = column![];
    for (index, mut item) in items.into_iter().enumerate() {
        if let Some(heading) = item.heading.take() {
            rows = rows.push(container(label(heading, palette.fg_dim)).padding([SM, MD]));
        }
        rows = rows.push(ringed(blade_row(item, palette), app.column() == focus(index), palette));
    }
    let rows = scrollable(rows).style(super::scroll::style(palette)).height(Length::Fill);
    let mut content = column![container(head).padding([SM, MD]).clip(true)].spacing(XS);
    if let Some(lead) = lead {
        content = content.push(container(lead).padding([0.0, MD]));
    }
    let content = content.push(hairline_across(palette)).push(rows);
    let body = container(content).width(Length::Fill).height(Length::Fill).clip(true).style(filled(palette.bg));
    row![body, super::hairline_down(palette)].width(Length::Fixed(width)).into()
}

pub fn list_blade(app: &App, width: f32) -> Element<'_, Message> {
    let settings = Rail::of(app.workspace()) == Some(Rail::Settings);
    let title = if settings { Rail::Settings.title() } else { Rail::Servers.title() };
    let lead = if settings { super::settings::search_box(app) } else { None };
    blade(app, title, None, lead, items(app), Focus::List, width)
}

pub fn resource_blade(app: &App, width: f32) -> Element<'_, Message> {
    let name = super::server_summary(app);
    let subtitle = name.is_some().then(|| i18n::text("gui.rail.server"));
    let title = app.sessions().names().into_iter().find(|tab| tab.active).map(|tab| tab.name);
    let title = title.unwrap_or_else(|| tr("All servers"));
    blade(app, title, subtitle, None, resource_items(app), Focus::Resource, width)
}

#[cfg(test)]
mod tests;
