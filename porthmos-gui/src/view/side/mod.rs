use iced::widget::{Column, column, container, scrollable, space};
use iced::{Element, Length};
use porthmos_core::ResourceKind;
use porthmos_core::i18n;
use porthmos_core::i18n::label as tr;

use super::button::{nav_item, nested_nav_item, ringed};
use super::rail::Rail;
use super::spacing::{MD, SM, XS};
use super::{bold_label, filled};
use crate::app::{App, Column as Focus, Message};
use crate::shortcuts::Action;
use crate::theme::Palette;
use crate::workspace::{HealthSection, Workspace};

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

fn heading<'a>(rail: Rail, palette: &Palette) -> Column<'a, Message> {
    column![container(bold_label(rail.title(), palette.fg_muted)).padding([SM, MD])].spacing(XS)
}

pub fn page_title(workspace: Workspace) -> String {
    i18n::text(match workspace {
        Workspace::Connections => "gui.rail.saved",
        Workspace::Keys => "gui.rail.keys",
        Workspace::Logs => "gui.rail.logs",
        Workspace::Snippets => "gui.rail.snippets",
        Workspace::Transfers => "gui.rail.transfers",
        Workspace::Audit => "gui.rail.audit",
        Workspace::Files | Workspace::Health(_) | Workspace::Settings | Workspace::Search | Workspace::Feature(..) => {
            "gui.rail.files"
        }
    })
}

/// One row of the list column. The view draws these and the keyboard walks them.
pub struct Item {
    pub title: String,
    pub selected: bool,
    pub nested: bool,
    pub press: Message,
}

fn entry(app: &App, view: Workspace, action: Action) -> Item {
    let press = Message::ActionRequested(action);
    Item { title: page_title(view), selected: app.workspace() == view, nested: false, press }
}

/// The built-in entries of a group with the plugged-in features' entries among them, ordered by priority.
fn with_features(app: &App, group: crate::features::RailGroup, mut entries: Vec<(u8, Item)>) -> Vec<Item> {
    for (id, rail) in app.features().rail_entries().into_iter().filter(|(_, rail)| rail.group == group) {
        let selected = app.workspace() == Workspace::Feature(id, group);
        let press = Message::ActionRequested(Action::Feature(id, rail.action));
        entries.push((rail.priority, Item { title: rail.title, selected, nested: false, press }));
    }
    entries.sort_by_key(|(priority, _)| *priority);
    entries.into_iter().map(|(_, entry)| entry).collect()
}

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
        entries.push(Item { title: section.title(), selected, nested: false, press });
        if nested {
            for (title, resource) in docker_pages() {
                let press = Message::DockerViewChosen(Some(resource));
                entries.push(Item { title, selected: kind == Some(resource), nested: true, press });
            }
        }
    }
    entries.push(entry(app, Workspace::Logs, Action::ShowLogs));
    entries.push(entry(app, Workspace::Snippets, Action::ShowSnippets));
    entries.extend(with_features(app, crate::features::RailGroup::Server, Vec::new()));
    entries
}

/// The rows of the list column of the shown page; empty when the page has none.
pub fn items(app: &App) -> Vec<Item> {
    match Rail::of(app.workspace()) {
        Some(Rail::Connections) => {
            let own = vec![
                (0, entry(app, Workspace::Connections, Action::ShowConnections)),
                (20, entry(app, Workspace::Keys, Action::ShowKeys)),
            ];
            with_features(app, crate::features::RailGroup::Connections, own)
        }
        Some(Rail::Server) => server(app),
        Some(Rail::Activity) => {
            let own = vec![
                (0, entry(app, Workspace::Transfers, Action::ShowActivity)),
                (10, entry(app, Workspace::Audit, Action::ShowAudit)),
            ];
            with_features(app, crate::features::RailGroup::Activity, own)
        }
        Some(Rail::Settings) => super::settings::items(app),
        _ => Vec::new(),
    }
}

pub fn panel(app: &App, width: f32) -> Element<'_, Message> {
    let palette = app.palette();
    let content: Element<'_, Message> = match Rail::of(app.workspace()) {
        Some(rail @ (Rail::Connections | Rail::Server | Rail::Activity)) => {
            let mut entries = heading(rail, palette);
            for (index, item) in items(app).into_iter().enumerate() {
                let row = if item.nested {
                    nested_nav_item(&item.title, item.selected, item.press, palette)
                } else {
                    nav_item(&item.title, item.selected, item.press, palette)
                };
                entries = entries.push(ringed(row, app.column() == Focus::List(index), palette));
            }
            scrollable(container(entries).padding(SM)).style(super::scroll::style(palette)).into()
        }
        _ => super::settings::side(app).unwrap_or_else(|| space().into()),
    };
    container(content).width(Length::Fixed(width)).height(Length::Fill).clip(true).style(filled(palette.window)).into()
}

#[cfg(test)]
mod tests;
