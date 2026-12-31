//! The alerts of all connected servers: failing checks of one group name are one alert. Everything shown of a check
//! is the server's text.

use std::collections::BTreeMap;

use chrono::{DateTime, Local, TimeZone};
use iced::Element;
use iced::widget::{Column, column, row};
use porthmos_core::i18n;
use porthmos_feature_node::{Check, CheckState, Checks, Failure, Length, Node};
use porthmos_ui::spacing::{MD, SM, XS};

use super::view::{VERSION_CELLS, word, words};
use super::{Hush, Message, NodePage};
use crate::theme::Palette;
use crate::view::button::{Look, text_button};
use crate::view::text_fit::fit;
use crate::view::{bold_label, wrapped_label};

const NAME_CELLS: usize = 40;
const WHY_CELLS: usize = 120;

#[derive(Debug, PartialEq, Eq)]
pub struct Alert<'a> {
    pub group: &'a str,
    /// The servers on which it fails, in the order of the tabs, each with its failing checks.
    pub servers: Vec<(&'a str, Vec<&'a Check>)>,
}

/// One alert for each group with a failing check anywhere, by group name.
pub fn alerts(page: &NodePage) -> Vec<Alert<'_>> {
    let mut groups = BTreeMap::<&str, Vec<(&str, Vec<&Check>)>>::new();
    for server in &page.connections {
        let Some(Some(Checks::Read(report))) = page.checked(server) else { continue };
        for check in report.checks.iter().filter(|check| check.state == CheckState::Failing) {
            let servers = groups.entry(&check.group).or_default();
            match servers.last_mut() {
                Some((last, checks)) if *last == server.as_str() => checks.push(check),
                _ => servers.push((server, vec![check])),
            }
        }
    }
    groups.into_iter().map(|(group, servers)| Alert { group, servers }).collect()
}

/// Why the alerts of `server` are not all known; `None` when they are, or it is still being asked.
pub fn gap(page: &NodePage, server: &str) -> Option<String> {
    let name = fit(server, NAME_CELLS);
    let say = |key: &str| words(key, &[("server", &name)]);
    Some(match page.checked(server) {
        None if page.checks_asked.iter().any(|asked| asked == server) => return None,
        None => say("alerts_not_asked"),
        Some(None) => say("alerts_not_connected"),
        Some(Some(checks)) => match checks {
            Checks::Read(report) if !report.truncated => return None,
            Checks::Read(_) => say("alerts_truncated"),
            Checks::NotYet => say("alerts_not_yet"),
            Checks::NotOffered => say("alerts_not_offered"),
            Checks::Node(Node::Absent) => say("absent"),
            Checks::Node(Node::Denied) => say("denied"),
            Checks::Node(Node::Unreachable) => say("unreachable"),
            Checks::Refused(code) | Checks::Node(Node::Refused(code)) => {
                words("refused", &[("server", &name), ("code", &fit(code, VERSION_CELLS))])
            }
            Checks::Node(Node::TooOld { .. }) => say("alerts_not_offered"),
            Checks::Node(_) | Checks::NoAnswer => say("silent"),
        },
    })
}

fn stamp<Tz: TimeZone>(millis: u64, zone: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let time = DateTime::from_timestamp_millis(i64::try_from(millis).ok()?)?;
    Some(time.with_timezone(zone).format("%Y-%m-%d %H:%M").to_string())
}

/// What became of a silence on `server`, and whether it is confirmed for every check asked.
pub(crate) fn outcome<Tz: TimeZone>(server: &str, hush: &Hush, zone: &Tz) -> (String, bool)
where
    Tz::Offset: std::fmt::Display,
{
    let name = fit(server, NAME_CELLS);
    let say = |key: &str| words(key, &[("server", &name)]);
    let silence = match hush {
        Hush::Waiting => return (say("hush_waiting"), false),
        Hush::Longer => return (say("hush_longer"), true),
        Hush::Done(None) => return (say("hush_not_connected"), false),
        Hush::Done(Some(silence)) => silence,
    };
    let reason = match &silence.failure {
        None => {
            let until = stamp(silence.until, zone).unwrap_or_default();
            return (words("hush_done", &[("server", &name), ("until", &until)]), true);
        }
        // Nothing came back: the Node may have done it.
        Some(Failure::NoAnswer | Failure::Node(Node::Unreachable | Node::Silent)) => word("hush_why_no_answer"),
        Some(Failure::NotOffered) => word("hush_why_old"),
        Some(Failure::Node(Node::Absent)) => word("hush_why_absent"),
        Some(Failure::Node(Node::Denied)) => word("hush_why_denied"),
        Some(Failure::Node(Node::TooOld { .. } | Node::TooNew { .. } | Node::Ready { .. })) => word("hush_why_version"),
        Some(Failure::Refused(code) | Failure::Node(Node::Refused(code))) => {
            words("hush_why_refused", &[("code", &fit(code, VERSION_CELLS))])
        }
    };
    let values = [("applied", silence.applied.to_string()), ("total", silence.total.to_string())];
    let values = [("server", name.as_str()), ("applied", &values[0].1), ("total", &values[1].1), ("reason", &reason)];
    (words("hush_failed", &values), false)
}

/// `silenced_until` when it is still ahead of `now`, as local time.
pub fn silenced<Tz: TimeZone>(check: &Check, now: u64, zone: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let until = check.silenced_until.filter(|&until| until > now)?;
    stamp(until, zone)
}

fn length_key(length: Length) -> &'static str {
    match length {
        Length::Hour => "range_hour",
        Length::Day => "range_day",
        Length::Week => "range_week",
    }
}

/// The button that offers to silence, the lengths once it is pressed, and what became of it on each server.
fn silencing<'a>(page: &NodePage, group: &str, palette: &Palette) -> Element<'a, Message> {
    let idle = !page.silencing() && page.checking() == 0;
    let offered = page.offering.as_deref() == Some(group);
    let look = if offered { Look::Chosen } else { Look::Normal };
    let press = idle.then(|| Message::Offer(group.into()));
    let mut buttons = row![text_button(&word("silence"), press, look, palette)].spacing(SM);
    if offered {
        for length in Length::ALL {
            let press = idle.then(|| Message::Silence(group.into(), length));
            buttons = buttons.push(text_button(&word(length_key(length)), press, Look::Normal, palette));
        }
    }
    let mut shown = column![buttons.wrap()].spacing(XS);
    let mut tried = false;
    for server in &page.connections {
        let Some((_, hush)) = page.hushed.get(&(group.to_string(), server.clone())) else { continue };
        tried = true;
        let (line, done) = outcome(server, hush, &Local);
        let color = match hush {
            Hush::Waiting => palette.fg_dim,
            _ if done => palette.ok,
            _ => palette.err,
        };
        shown = shown.push(wrapped_label(line, color));
    }
    // A server that was not read may fail too, and nothing was sent to it.
    if tried {
        for server in page.connections.iter().filter(|server| gap(page, server).is_some()) {
            let line = words("hush_unread", &[("server", &fit(server, NAME_CELLS))]);
            shown = shown.push(wrapped_label(line, palette.err));
        }
    }
    shown.into()
}

fn alert<'a>(page: &NodePage, alert: &Alert<'_>, now: u64, palette: &Palette) -> Element<'a, Message> {
    let count = [("failing", alert.servers.len().to_string()), ("all", page.connections.len().to_string())];
    let count = words("alert_count", &[("failing", &count[0].1), ("all", &count[1].1)]);
    let mut shown =
        column![bold_label(fit(alert.group, NAME_CELLS), palette.fg_bright), wrapped_label(count, palette.err)]
            .spacing(XS);
    for (server, checks) in &alert.servers {
        for check in checks {
            let why = check.why.as_deref().unwrap_or_default();
            let mut line = format!("{} · {}", fit(server, NAME_CELLS), fit(&check.name, NAME_CELLS));
            if !why.is_empty() {
                line = format!("{line}: {}", fit(why, WHY_CELLS));
            }
            if let Some(until) = silenced(check, now, &Local) {
                line = format!("{line} · {}", words("alert_silenced", &[("until", &until)]));
            }
            shown = shown.push(wrapped_label(line, palette.fg));
        }
    }
    shown.push(silencing(page, alert.group, palette)).into()
}

pub fn view<'a>(page: &NodePage, palette: &Palette) -> Element<'a, Message> {
    let mut content: Column<'a, Message> = column![wrapped_label(word("alerts_intro"), palette.fg)].spacing(MD);
    let waiting = page.checking();
    if waiting > 0 {
        content = content.push(wrapped_label(i18n::plural("gui.node.alerts_waiting", waiting), palette.fg_dim));
    }
    let gaps: Vec<String> = page.connections.iter().filter_map(|server| gap(page, server)).collect();
    let complete = gaps.is_empty() && waiting == 0;
    if !gaps.is_empty() {
        let mut list = column![bold_label(word("alerts_gaps"), palette.fg_bright)].spacing(XS);
        for gap in gaps {
            list = list.push(wrapped_label(gap, palette.err));
        }
        content = content.push(list);
    }
    let found = alerts(page);
    if found.is_empty() && waiting == 0 {
        // Never an all-clear while a server is unread.
        let key = if complete { "alerts_none" } else { "alerts_none_read" };
        content = content.push(wrapped_label(word(key), palette.fg_dim));
    }
    let now = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or_default();
    for one in &found {
        content = content.push(alert(page, one, now, palette));
    }
    content.into()
}

#[cfg(test)]
mod tests;
