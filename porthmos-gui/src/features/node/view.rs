//! The Node page: the server, a banner that says what is wrong and offers the fix, and what the Node can do.

use iced::widget::{Column, column, container, pick_list, row, scrollable, tooltip};
use iced::{Element, Length, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_feature_node::{Node, Part};
use porthmos_ui::spacing::{LG, MD, SM};
use porthmos_ui::state::{self, Action, Collapse, Kind, State};

use super::{Message, NodePage};
use crate::theme::Palette;
use crate::view::button::{Look, hinted, text_button};
use crate::view::text_fit::fit;
use crate::view::{empty_state_with, label, scroll, wrapped_label};

const VERSION_CELLS: usize = 40;
const NAME_WIDTH: f32 = 260.0;

fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.node.{key}"), values)
}

fn word(key: &str) -> String {
    words(key, &[])
}

/// The Node's version as it names it, without the product's name, cut to fit.
fn short(version: &str) -> String {
    fit(version.strip_prefix("porthmos-node ").unwrap_or(version), VERSION_CELLS)
}

pub fn part_key(part: Part) -> &'static str {
    match part {
        Part::Discovery => "discovery",
        Part::Metrics => "metrics",
        Part::Checks => "checks",
        Part::Logs => "logs",
        Part::Control => "control",
        Part::Write => "write",
        Part::Events => "events",
        Part::Secrets => "secrets",
    }
}

/// What the banner offers to do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    Install,
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    /// Greyed: there is no Node, or it is too old.
    NotInstalled,
    NeedsUpdate,
    /// Greyed: nothing could be asked.
    Unknown,
}

/// `None` for a Node that has all this desktop needs.
pub fn banner_of(node: &Node, server: &str) -> Option<(Kind, String, String, Option<Fix>)> {
    let with = |key: &str, version: &str| words(key, &[("server", server), ("version", &short(version))]);
    let server_only = |key: &str| words(key, &[("server", server)]);
    Some(match node {
        Node::Ready { missing, .. } if missing.is_empty() => return None,
        Node::Ready { version, missing } => {
            let names: Vec<String> = missing.iter().map(|part| word(part_key(*part))).collect();
            let values = [("server", server), ("version", &short(version)), ("features", &names.join(", "))];
            (Kind::OldNode, words("old", &values), word("old_fix"), Some(Fix::Update))
        }
        Node::TooOld { version } => (Kind::OldNode, with("too_old", version), word("old_fix"), Some(Fix::Update)),
        Node::TooNew { version } => (Kind::Info, with("too_new", version), word("too_new_fix"), None),
        Node::Absent => (Kind::NoNode, server_only("absent"), server_only("absent_fix"), Some(Fix::Install)),
        Node::Denied => (Kind::Error, server_only("denied"), word("denied_fix"), None),
        Node::Refused(code) => {
            let refused = words("refused", &[("server", server), ("code", &fit(code, VERSION_CELLS))]);
            (Kind::Error, refused, word("denied_fix"), None)
        }
        Node::Silent => (Kind::Error, server_only("silent"), word("silent_fix"), Some(Fix::Update)),
        Node::Unreachable => (Kind::Unreachable, server_only("unreachable"), word("unreachable_fix"), None),
    })
}

pub fn availability(node: &Node, part: Part) -> Availability {
    match node {
        Node::Ready { missing, .. } if !missing.contains(&part) => Availability::Available,
        Node::Ready { .. } | Node::TooOld { .. } => Availability::NeedsUpdate,
        Node::Absent => Availability::NotInstalled,
        _ => Availability::Unknown,
    }
}

pub fn summary(page: &NodePage) -> Option<String> {
    match page.current()?? {
        Node::Ready { version, .. } => Some(words("version", &[("version", &short(version))])),
        _ => None,
    }
}

pub fn controls<'a>(page: &NodePage, palette: &Palette) -> Vec<Element<'a, Message>> {
    if page.connections.is_empty() {
        return Vec::new();
    }
    let refresh = (!page.waiting()).then_some(Message::Refresh);
    vec![text_button(&tr("Refresh"), refresh, Look::Normal, palette)]
}

fn banner<'a>(page: &NodePage, node: &Node, server: &str, palette: &Palette) -> Option<Element<'a, Message>> {
    let (kind, title, line, fix) = banner_of(node, server)?;
    let mut shown = State::new(kind, title).line(line);
    if let Some(fix) = fix {
        let text = match fix {
            Fix::Install => tr("Install Porthmos Node"),
            Fix::Update => tr("Update Node"),
        };
        shown = shown.primary(Action::primary(text, Some(Message::Plan)));
    }
    // An old Node still works, so its banner can be folded away; it cannot be dismissed.
    let collapse = (kind == Kind::OldNode).then(|| Collapse {
        open: !page.folded,
        label: if page.folded { tr("Show") } else { tr("Hide") },
        press: Message::Fold,
    });
    Some(state::banner(shown, collapse, palette))
}

fn part_row<'a>(node: &Node, part: Part, server: &str, palette: &Palette) -> Element<'a, Message> {
    let (status, hint, color) = match availability(node, part) {
        Availability::Available => ("available", None, palette.fg),
        Availability::NotInstalled => ("not_installed", Some("not_installed_hint"), palette.fg_dim),
        Availability::NeedsUpdate => ("needs_update", Some("needs_update_hint"), palette.fg_dim),
        Availability::Unknown => ("unknown", Some("unknown_hint"), palette.fg_dim),
    };
    let line: Element<'a, Message> =
        row![label(word(part_key(part)), color).width(Length::Fixed(NAME_WIDTH)), label(word(status), color),]
            .spacing(SM)
            .into();
    match hint {
        Some(key) => hinted(line, words(key, &[("server", server)]), tooltip::Position::Bottom, palette),
        None => line,
    }
}

fn parts<'a>(mut list: Column<'a, Message>, node: &Node, server: &str, palette: &Palette) -> Column<'a, Message> {
    for part in Part::ALL {
        list = list.push(part_row(node, part, server, palette));
    }
    list
}

pub fn body<'a>(page: &'a NodePage, palette: &'a Palette) -> Element<'a, Message> {
    let Some(server) = page.connection.as_deref() else {
        return empty_state_with(word("connect_first"), tr("Show connections"), Message::Connections, palette);
    };
    let server = fit(server, VERSION_CELLS);
    let servers = pick_list(page.connections.clone(), page.connection.clone(), Message::Connection)
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY);
    let mut content = column![
        wrapped_label(word("intro"), palette.fg),
        row![label(word("server"), palette.fg_dim), servers].spacing(SM).align_y(alignment::Vertical::Center),
    ]
    .spacing(MD);
    let mut top = None;
    match page.current() {
        None if page.waiting() => content = content.push(wrapped_label(word("loading"), palette.fg_dim)),
        None => content = content.push(wrapped_label(word("not_asked_yet"), palette.fg_dim)),
        Some(None) => content = content.push(wrapped_label(word("not_connected"), palette.err)),
        Some(Some(node)) => {
            top = banner(page, node, &server, palette);
            content = parts(content, node, &server, palette);
        }
    }
    // Inside the scrollable: there the banner is as tall as its text, not half of the page.
    let page = column![].push(top).push(container(content).padding(LG).width(Length::Fill));
    scrollable(page).style(scroll::style(palette)).height(Length::Fill).into()
}
