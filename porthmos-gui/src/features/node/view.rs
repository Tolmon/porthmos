//! The Node page: the server, a banner that says what is wrong and offers the fix, whether the server can run
//! virtual machines, and what the Node can do. A second tab holds the server's history, a third the alerts of all
//! connected servers, a fourth the apps the server's Node deploys.

use iced::widget::{Column, column, container, pick_list, row, scrollable, tooltip};
use iced::{Element, Length, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_feature_node::{Host, Node, Part};
use porthmos_ui::spacing::{LG, MD, SM, XS};
use porthmos_ui::state::{self, Action, Collapse, Kind, State};

use super::{Message, NodePage, Tab, alerts, apps, history};
use crate::theme::Palette;
use crate::view::button::{Look, hinted, text_button};
use crate::view::text_fit::fit;
use crate::view::{bold_label, empty_state_with, label, scroll, wrapped_label};

pub(super) const VERSION_CELLS: usize = 40;
const NAME_WIDTH: f32 = 260.0;

pub(super) fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.node.{key}"), values)
}

pub(super) fn word(key: &str) -> String {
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
        Node::Ready { version, missing, .. } => {
            let names: Vec<String> = missing.iter().map(|part| word(part_key(*part))).collect();
            let values = [("server", server), ("version", &short(version)), ("features", &names.join(", "))];
            (Kind::Warning, words("old", &values), word("old_fix"), Some(Fix::Update))
        }
        Node::TooOld { version } => (Kind::Warning, with("too_old", version), word("old_fix"), Some(Fix::Update)),
        Node::TooNew { version } => (Kind::Info, with("too_new", version), word("too_new_fix"), None),
        Node::Absent => (Kind::Info, server_only("absent"), server_only("absent_fix"), Some(Fix::Install)),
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

/// Whether the server can run virtual machines, with the reasons as keys of `gui.node`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict<'a> {
    Capable {
        nested: Option<bool>,
    },
    NotCapable(Vec<&'static str>),
    /// `code` is the Node's refusal, when that is the reason.
    Unknown {
        why: &'static str,
        code: &'a str,
    },
}

/// Capable only on a report that says so: whatever is missing or unread is never a yes.
pub fn verdict(node: &Node) -> Verdict<'_> {
    let unknown = |why| Verdict::Unknown { why, code: "" };
    let Node::Ready { host, .. } = node else {
        return unknown("vm_no_node");
    };
    let found = match host {
        Host::Reported(found) => found,
        Host::NotOffered => return unknown("vm_not_offered"),
        Host::NotYet => return unknown("vm_not_yet"),
        Host::NotRead => return unknown("vm_not_read"),
        Host::Refused(code) => return Verdict::Unknown { why: "vm_refused", code },
        Host::NoAnswer => return unknown("vm_no_answer"),
    };
    let mut why = Vec::new();
    // Without the CPU's support KVM cannot load, so only the cause is named. `None`: KVM alone tells.
    if found.cpu == Some(false) {
        why.push("vm_no_cpu");
    } else if !found.kvm {
        why.push("vm_no_kvm");
    }
    if !found.libvirt {
        why.push("vm_no_libvirt");
    }
    if why.is_empty() { Verdict::Capable { nested: found.nested } } else { Verdict::NotCapable(why) }
}

fn machines<'a>(node: &Node, server: &str, palette: &Palette) -> Element<'a, Message> {
    let (title, color, reasons, code) = match verdict(node) {
        Verdict::Capable { nested } => {
            let nested = match nested {
                Some(true) => "vm_nested_on",
                Some(false) => "vm_nested_off",
                None => "vm_nested_unknown",
            };
            ("vm_capable", palette.ok, vec!["vm_ready", nested], "")
        }
        Verdict::NotCapable(why) => ("vm_not_capable", palette.err, why, ""),
        Verdict::Unknown { why, code } => ("vm_unknown", palette.fg_dim, vec![why], code),
    };
    let code = fit(code, VERSION_CELLS);
    let mut shown = column![bold_label(word("vm"), palette.fg_bright), label(word(title), color)].spacing(XS);
    for key in reasons {
        shown = shown.push(wrapped_label(words(key, &[("server", server), ("code", &code)]), palette.fg));
    }
    shown.into()
}

pub fn summary(page: &NodePage) -> Option<String> {
    if page.tab == Tab::Alerts {
        return None;
    }
    match page.current()?? {
        Node::Ready { version, .. } => Some(words("version", &[("version", &short(version))])),
        _ => None,
    }
}

pub fn controls<'a>(page: &NodePage, palette: &Palette) -> Vec<Element<'a, Message>> {
    if page.connections.is_empty() {
        return Vec::new();
    }
    let busy = if page.tab == Tab::Alerts { page.checking() > 0 || page.silencing() } else { page.waiting() };
    let refresh = (!busy).then_some(Message::Refresh);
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
    let collapse = (kind == Kind::Warning).then(|| Collapse {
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

fn tabs<'a>(chosen: Tab, palette: &Palette) -> Element<'a, Message> {
    let button = |tab, key| {
        let look = if tab == chosen { Look::Chosen } else { Look::Normal };
        text_button(&word(key), Some(Message::Tab(tab)), look, palette)
    };
    row![
        button(Tab::Overview, "overview"),
        button(Tab::History, "history"),
        button(Tab::Alerts, "alerts"),
        button(Tab::Apps, "apps")
    ]
    .spacing(SM)
    .wrap()
    .into()
}

pub fn body<'a>(page: &'a NodePage, palette: &'a Palette) -> Element<'a, Message> {
    let Some(server) = page.connection.as_deref() else {
        return empty_state_with(word("connect_first"), tr("Show connections"), Message::Connections, palette);
    };
    if page.tab == Tab::Alerts {
        let content = column![tabs(page.tab, palette), alerts::view(page, palette)].spacing(MD);
        let page = container(content).padding(LG).width(Length::Fill);
        return scrollable(page).style(scroll::style(palette)).height(Length::Fill).into();
    }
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
    // Always there, so that the alerts are reachable while this server does not answer.
    content = content.push(tabs(page.tab, palette));
    let mut top = None;
    match page.current() {
        None if page.waiting() => content = content.push(wrapped_label(word("loading"), palette.fg_dim)),
        None => content = content.push(wrapped_label(word("not_asked_yet"), palette.fg_dim)),
        Some(None) => content = content.push(wrapped_label(word("not_connected"), palette.err)),
        Some(Some(node)) => {
            top = banner(page, node, &server, palette);
            match page.tab {
                Tab::Overview => {
                    content = content.push(machines(node, &server, palette));
                    content = parts(content, node, &server, palette);
                }
                Tab::History if availability(node, Part::Metrics) == Availability::Available => {
                    content = content.push(history::view(page, &server, palette));
                }
                Tab::History => {
                    let why = words("history_needs", &[("server", &server)]);
                    content = content.push(wrapped_label(why, palette.fg_dim));
                }
                Tab::Apps => content = content.push(apps::view(page, node, &server, palette)),
                // Returned above: it is not about this server.
                Tab::Alerts => {}
            }
        }
    }
    // Inside the scrollable: there the banner is as tall as its text, not half of the page.
    let page = column![].push(top).push(container(content).padding(LG).width(Length::Fill));
    scrollable(page).style(scroll::style(palette)).height(Length::Fill).into()
}
