//! The apps the chosen server's Node deploys, read only. Everything shown of them is the server's text.

use iced::widget::{Column, column};
use iced::{Color, Element};
use porthmos_feature_node::{App, AppEntry, AppProject, AppSpec, Apps, Node};
use porthmos_ui::spacing::{MD, XS};

use super::view::{word, words};
use super::{Message, NodePage};
use crate::theme::Palette;
use crate::view::text_fit::fit;
use crate::view::{bold_label, wrapped_label};

/// Room for names, codes and states.
const CELLS: usize = 80;
/// Room for an image with its registry and digest, and for a list of names or ports.
const LONG_CELLS: usize = 240;

type Line = (String, Color);

/// Why there is nothing to list.
pub(crate) fn failure(apps: &Apps, server: &str) -> Option<String> {
    let say = |key: &str| words(key, &[("server", server)]);
    Some(match apps {
        Apps::Read { .. } => return None,
        Apps::NotOffered | Apps::Node(Node::TooOld { .. }) => say("apps_not_offered"),
        Apps::Node(Node::Absent) => say("absent"),
        Apps::Node(Node::Denied) => say("denied"),
        Apps::Node(Node::Unreachable) => say("unreachable"),
        Apps::Refused(code) | Apps::Node(Node::Refused(code)) => {
            words("refused", &[("server", server), ("code", &fit(code, CELLS))])
        }
        Apps::Node(_) | Apps::NoAnswer => say("silent"),
    })
}

/// One of `apps_state_*`; a state this app does not know is shown as the Node names it.
pub(crate) fn state(app: &App, palette: &Palette) -> (String, Color) {
    let (key, color) = match app.state.as_deref() {
        Some("pending") => ("apps_state_pending", palette.fg_dim),
        // The protocol has no state for a build: the Node says `pulling`, and shows such an app's image as `build …`.
        Some("pulling") if app.spec.as_ref().is_some_and(|spec| spec.image.starts_with("build ")) => {
            ("apps_state_building", palette.fg_dim)
        }
        Some("pulling") => ("apps_state_pulling", palette.fg_dim),
        Some("applied") => ("apps_state_applied", palette.ok),
        Some("failed") => ("apps_state_failed", palette.err),
        Some("removing") => ("apps_state_removing", palette.fg_dim),
        Some(other) => return (fit(other, CELLS), palette.fg_dim),
        None => ("apps_state_planned", palette.fg_dim),
    };
    (word(key), color)
}

fn spec(spec: &AppSpec, palette: &Palette, lines: &mut Vec<Line>) {
    let line = |key: &str, name: &str, value: String| (words(key, &[(name, &fit(&value, LONG_CELLS))]), palette.fg);
    lines.push(line("apps_image", "image", spec.image.clone()));
    if !spec.ports.is_empty() {
        // Published on the server's loopback only.
        let ports: Vec<_> =
            spec.ports.iter().map(|port| format!("127.0.0.1:{} → {}", port.host, port.container)).collect();
        lines.push(line("apps_ports", "ports", ports.join(", ")));
    }
    if !spec.env.is_empty() {
        lines.push(line("apps_env", "names", spec.env.join(", ")));
    }
}

pub(super) fn app_lines(app: &App, palette: &Palette) -> Vec<Line> {
    let mut lines = vec![state(app, palette)];
    if let Some(code) = &app.code {
        lines.push((words("apps_code", &[("code", &fit(code, CELLS))]), palette.err));
    }
    if let Some(approved) = &app.spec {
        spec(approved, palette, &mut lines);
    }
    if let Some(running) = &app.running {
        lines.push((words("apps_running", &[("state", &fit(running, CELLS))]), palette.fg));
    }
    if let Some(digest) = &app.digest {
        lines.push((words("apps_digest", &[("digest", &fit(digest, CELLS))]), palette.fg_muted));
    }
    if let Some(pending) = &app.pending {
        let key = match pending.change.as_str() {
            "added" => "apps_change_added",
            "removed" => "apps_change_removed",
            _ => "apps_change_changed",
        };
        lines.push((word(key), palette.accent));
        if let Some(planned) = &pending.spec {
            spec(planned, palette, &mut lines);
        }
    }
    lines
}

pub(super) fn project_lines(project: &AppProject, palette: &Palette) -> Vec<Line> {
    let mut lines = Vec::new();
    let code = |code: &Option<String>| fit(code.as_deref().unwrap_or_default(), LONG_CELLS);
    if let Some(id) = &project.plan {
        lines.push((words("apps_plan", &[("id", &fit(id, CELLS))]), palette.accent));
    }
    if project.error.is_some() {
        lines.push((words("apps_plan_error", &[("code", &code(&project.error))]), palette.err));
    }
    match project.approved.as_deref() {
        Some("applying") => lines.push((word("apps_approved_applying"), palette.fg_dim)),
        Some("applied") => lines.push((word("apps_approved_applied"), palette.fg)),
        Some("failed") => {
            let line = words("apps_approved_failed", &[("code", &code(&project.approved_error))]);
            lines.push((line, palette.err));
        }
        _ => {}
    }
    for what in &project.not_applied {
        lines.push((words("apps_not_applied", &[("what", &fit(what, LONG_CELLS))]), palette.fg_muted));
    }
    lines
}

fn block<'a>(title: String, color: Color, lines: Vec<Line>) -> Element<'a, Message> {
    let shown = column![bold_label(title, color)].spacing(XS);
    lines.into_iter().fold(shown, |shown, (line, color)| shown.push(wrapped_label(line, color))).into()
}

pub fn view<'a>(page: &NodePage, node: &Node, server: &str, palette: &Palette) -> Element<'a, Message> {
    let mut content: Column<'a, Message> =
        column![wrapped_label(words("apps_intro", &[("server", server)]), palette.fg)].spacing(MD);
    let note = |key: &str| words(key, &[("server", server)]);
    let (entries, truncated) = match page.apps() {
        _ if !matches!(node, Node::Ready { .. }) => {
            return content.push(wrapped_label(note("apps_unavailable"), palette.fg_dim)).into();
        }
        None => return content.push(wrapped_label(word("loading"), palette.fg_dim)).into(),
        Some(None) => return content.push(wrapped_label(word("not_connected"), palette.err)).into(),
        Some(Some(Apps::Read { entries, truncated })) => (entries, *truncated),
        Some(Some(apps)) => {
            let why = failure(apps, server).unwrap_or_default();
            return content.push(wrapped_label(why, palette.err)).into();
        }
    };
    if entries.is_empty() {
        content = content.push(wrapped_label(note("apps_none"), palette.fg_dim));
    }
    for entry in entries {
        content = content.push(match entry {
            AppEntry::Project(project) => {
                let title = format!("{} · {}", fit(&project.project, CELLS), fit(&project.environment, CELLS));
                block(title, palette.fg_bright, project_lines(project, palette))
            }
            AppEntry::App(app) => {
                let title = format!("{} / {}", fit(&app.project, CELLS), fit(&app.name, CELLS));
                block(title, palette.fg, app_lines(app, palette))
            }
        });
    }
    if truncated {
        content = content.push(wrapped_label(word("apps_truncated"), palette.err));
    }
    content.into()
}

#[cfg(test)]
mod tests;
