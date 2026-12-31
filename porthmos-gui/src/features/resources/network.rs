//! Listening ports and certificates, with the little that can be said about who manages them.

use iced::Element;
use iced::widget::{Column, column};
use porthmos_core::i18n;
use porthmos_feature_resources::{
    Certificate, Expiry, InventoryRefusal, Listener, Owner, Part, State, certificate_owner,
};
use porthmos_ui::spacing::{MD, SM};

use super::view::{entry, name, word, words};
use super::{Message, Resources};
use crate::features::score::view::reason_key;
use crate::theme::Palette;
use crate::view::text_fit::fit;
use crate::view::{bold_label, wrapped_label};

/// The most rows of one kind, and the widest a path may be.
const ROWS: usize = 200;
const PATH_CELLS: usize = 160;

pub(super) fn port(one: &Listener) -> (String, String) {
    let protocol = if one.udp { "udp" } else { "tcp" };
    let program = match &one.program {
        Some(program) => words("program", &[("name", &name(program))]),
        None => word("no_program"),
    };
    (format!("{protocol} {}", one.port), format!("{} \u{b7} {program}", name(&one.address)))
}

pub(super) fn certificate(one: &Certificate) -> (String, String) {
    let expiry = word(match one.expiry {
        Expiry::Valid => "certificate_valid",
        Expiry::Soon => "certificate_soon",
        Expiry::Expired => "certificate_expired",
    });
    (fit(&one.path, PATH_CELLS), expiry)
}

/// What was not read, before the rows, so a short list is not taken for all of it.
pub(super) fn coverage(state: State) -> Vec<String> {
    let why = |reason| i18n::text(&format!("gui.score.{}", reason_key(reason)));
    match state {
        State::Checked => Vec::new(),
        State::Partial(reason) => vec![word("part_unread"), why(reason)],
        State::Unknown(reason) => vec![why(reason)],
    }
}

fn section<'a, T>(
    title: &str, part: &Part<T>, palette: &Palette, row: impl Fn(&T) -> Element<'a, Message>,
) -> Column<'a, Message> {
    let mut list = column![bold_label(word(title), palette.fg_bright)].spacing(SM);
    for line in coverage(part.state) {
        list = list.push(wrapped_label(line, palette.warn));
    }
    if part.items.is_empty() && part.state == State::Checked {
        list = list.push(wrapped_label(word(&format!("no_{title}")), palette.fg_dim));
    }
    for one in part.items.iter().take(ROWS) {
        list = list.push(row(one));
    }
    if part.items.len() > ROWS {
        let (n, total) = (ROWS.to_string(), part.items.len().to_string());
        list = list.push(wrapped_label(words("rows_more", &[("n", &n), ("total", &total)]), palette.fg_dim));
    }
    list.push(wrapped_label(word(&format!("{title}_scope")), palette.fg_dim))
}

pub(super) fn refusal(refusal: InventoryRefusal) -> &'static str {
    match refusal {
        InventoryRefusal::NotConnected => "not_connected",
        InventoryRefusal::NotLinux => "network_not_linux",
        InventoryRefusal::Unreadable => "network_unreadable",
    }
}

/// Nothing before the server was asked.
pub(super) fn sections<'a>(resources: &Resources, palette: &Palette) -> Element<'a, Message> {
    let mut page = column![].spacing(MD);
    match resources.inspected().map(|inspected| &inspected.result) {
        None if resources.waiting() => page = page.push(wrapped_label(word("network_loading"), palette.fg_dim)),
        None => {}
        Some(Err(reason)) => page = page.push(wrapped_label(word(refusal(*reason)), palette.err)),
        Some(Ok(found)) => {
            page = page.push(section("ports", &found.ports, palette, |one| {
                let (title, detail) = port(one);
                // Nothing on the server says who installed what listens here.
                entry(&Owner::Unknown, title, detail, palette)
            }));
            page = page.push(section("certificates", &found.certificates, palette, |one| {
                let (title, detail) = certificate(one);
                entry(&certificate_owner(&one.path), title, detail, palette)
            }));
        }
    }
    page.into()
}
