//! The routes the server's Porthmos Node holds and what it announced that it changed. Both are the server's text.

use chrono::Local;
use iced::Element;
use iced::widget::text::Wrapping;
use iced::widget::{Column, column};
use porthmos_feature_resources::{Apps, Event, HeldRoute, Owner, app_owner};
use porthmos_ui::spacing::{MD, SM, XS};

use super::view::{entry, name, word, words};
use super::{Message, Resources};
use crate::features::node::apps::failure;
use crate::theme::Palette;
use crate::view::text_fit::fit;
use crate::view::{bold_label, format, wrapped_label};

/// The most rows of one kind, and the widest what a change was about may be.
const ROWS: usize = 100;
const ABOUT_CELLS: usize = 200;
/// The announcements that tell of a change; the rest are checks, reads and the like.
const CHANGES: [&str; 3] = ["deploy.", "reconcile.", "proxy."];

/// GitOps names the item that holds a route `<project>/<environment>`.
pub(super) fn owner(route: &HeldRoute) -> Owner {
    match route.item.split_once('/') {
        Some((project, environment)) => app_owner(project, Some(environment), &route.app),
        None => Owner::Unknown,
    }
}

/// Newest first.
pub(super) fn changes(events: &[Event]) -> Vec<&Event> {
    events.iter().rev().filter(|event| CHANGES.iter().any(|kind| event.kind.starts_with(kind))).collect()
}

fn why(failed: &Apps, server: &str, not_offered: &str) -> String {
    match failed {
        Apps::NotOffered => words(not_offered, &[("server", server)]),
        failed => failure(failed, server).unwrap_or_default(),
    }
}

fn more<'a>(list: Column<'a, Message>, total: usize, palette: &Palette) -> Column<'a, Message> {
    if total <= ROWS {
        return list;
    }
    let (n, total) = (ROWS.to_string(), total.to_string());
    list.push(wrapped_label(words("rows_more", &[("n", &n), ("total", &total)]), palette.fg_dim))
}

fn routes<'a>(resources: &Resources, server: &str, palette: &Palette) -> Column<'a, Message> {
    let mut list = column![bold_label(word("routes"), palette.fg_bright)].spacing(SM);
    match resources.routed().map(|routed| &routed.found) {
        None => return list.push(wrapped_label(word("routes_loading"), palette.fg_dim)),
        Some(None) => return list.push(wrapped_label(word("not_connected"), palette.err)),
        Some(Some(Err(failed))) => {
            return list.push(wrapped_label(why(failed, server, "routes_not_offered"), palette.fg_dim));
        }
        Some(Some(Ok(held))) => {
            if !held.complete {
                list = list.push(wrapped_label(word("routes_partial"), palette.warn));
            } else if held.routes.is_empty() {
                list = list.push(wrapped_label(word("no_routes"), palette.fg_dim));
            }
            for one in held.routes.iter().take(ROWS) {
                let detail = format!("{}:{}", name(&one.app), one.port);
                list = list.push(entry(&owner(one), name(&one.host), detail, palette));
            }
            list = more(list, held.routes.len(), palette);
        }
    }
    list.push(wrapped_label(word("routes_scope"), palette.fg_dim))
}

fn announced<'a>(resources: &Resources, server: &str, palette: &Palette) -> Column<'a, Message> {
    let mut list = column![bold_label(word("node_changes"), palette.fg_bright)].spacing(SM);
    match resources.told().map(|told| &told.found) {
        None => return list.push(wrapped_label(word("node_changes_loading"), palette.fg_dim)),
        Some(None) => return list.push(wrapped_label(word("not_connected"), palette.err)),
        Some(Some(Err(failed))) => {
            return list.push(wrapped_label(why(failed, server, "node_changes_not_offered"), palette.fg_dim));
        }
        Some(Some(Ok(told))) => {
            if !told.complete {
                list = list.push(wrapped_label(word("node_changes_partial"), palette.warn));
            }
            let found = changes(&told.events);
            if found.is_empty() {
                list = list.push(wrapped_label(word("no_node_changes"), palette.fg_dim));
            }
            for one in found.iter().take(ROWS) {
                let when = format::modified(Some(one.at / 1000), &Local);
                let row = column![
                    bold_label(name(&one.kind), palette.fg_bright).wrapping(Wrapping::WordOrGlyph),
                    wrapped_label(fit(&one.about, ABOUT_CELLS), palette.fg).wrapping(Wrapping::WordOrGlyph),
                    wrapped_label(when, palette.fg_dim),
                ];
                list = list.push(row.spacing(XS));
            }
            list = more(list, found.len(), palette);
        }
    }
    list.push(wrapped_label(word("node_changes_scope"), palette.fg_dim))
}

/// Nothing before the server was asked.
pub(super) fn sections<'a>(resources: &Resources, palette: &Palette) -> Element<'a, Message> {
    let mut page = column![].spacing(MD);
    if resources.asked_here() {
        let server = name(resources.connection.as_deref().unwrap_or_default());
        page = page.push(routes(resources, &server, palette));
        page = page.push(announced(resources, &server, palette));
    }
    page.into()
}
