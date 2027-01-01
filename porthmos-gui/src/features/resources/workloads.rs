//! Systemd services and the apps the Porthmos Node deploys. Everything shown of them is the server's text.

use std::collections::HashMap;

use iced::Element;
use iced::widget::{Column, column};
use porthmos_feature_resources::{App, AppEntry, Apps, Owner, Service, ServiceRefusal, app_owner};
use porthmos_ui::spacing::{MD, SM};

use super::view::{entry, name, word, words};
use super::{Message, Resources};
use crate::features::node::apps::{failure, state};
use crate::theme::Palette;
use crate::view::text_fit::fit;
use crate::view::{bold_label, wrapped_label};

/// The most apps listed, and the widest an image may be.
const ROWS: usize = 200;
const IMAGE_CELLS: usize = 160;

pub(super) fn service(one: &Service) -> (String, String) {
    (name(&one.name), format!("{} \u{b7} {}", name(&one.active), name(&one.sub)))
}

/// The apps that are on the server, with who owns each. One that only a pending plan holds does not exist yet.
pub(super) fn deployed(entries: &[AppEntry]) -> Vec<(Owner, &App)> {
    let mut environments = HashMap::new();
    let mut found = Vec::new();
    for one in entries {
        match one {
            AppEntry::Project(project) => {
                environments.insert(project.project.as_str(), project.environment.as_str());
            }
            AppEntry::App(app) if app.state.is_some() => {
                let environment = environments.get(app.project.as_str()).copied();
                found.push((app_owner(&app.project, environment, &app.name), app));
            }
            AppEntry::App(_) => {}
        }
    }
    found
}

pub(super) fn refusal(refusal: ServiceRefusal) -> &'static str {
    match refusal {
        ServiceRefusal::NoSystemd => "no_systemd",
        ServiceRefusal::TooMany => "too_many_services",
        ServiceRefusal::Unreadable => "services_unreadable",
    }
}

fn services<'a>(found: &Result<Vec<Service>, ServiceRefusal>, palette: &Palette) -> Column<'a, Message> {
    let mut list = column![bold_label(word("services"), palette.fg_bright)].spacing(SM);
    match found {
        Err(reason) => list = list.push(wrapped_label(word(refusal(*reason)), palette.warn)),
        Ok(found) => {
            if found.is_empty() {
                list = list.push(wrapped_label(word("no_services"), palette.fg_dim));
            }
            for one in found {
                let (title, detail) = service(one);
                // A unit file does not say who wrote it.
                list = list.push(entry(&Owner::Unknown, title, detail, palette));
            }
        }
    }
    list.push(wrapped_label(word("services_scope"), palette.fg_dim))
}

fn apps<'a>(apps: &Apps, server: &str, palette: &Palette) -> Column<'a, Message> {
    let mut list = column![bold_label(word("node_apps"), palette.fg_bright)].spacing(SM);
    let Apps::Read { entries, truncated } = apps else {
        let why = failure(apps, &name(server)).unwrap_or_default();
        return list.push(wrapped_label(why, palette.fg_dim));
    };
    let found = deployed(entries);
    if found.is_empty() {
        list = list.push(wrapped_label(word("no_node_apps"), palette.fg_dim));
    }
    for (owner, app) in found.iter().take(ROWS) {
        let image = app.spec.as_ref().map(|spec| fit(&spec.image, IMAGE_CELLS));
        let detail = [Some(state(app, palette).0), image].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
        let title = format!("{} / {}", name(&app.project), name(&app.name));
        list = list.push(entry(owner, title, detail, palette));
    }
    if found.len() > ROWS {
        let (n, total) = (ROWS.to_string(), found.len().to_string());
        list = list.push(wrapped_label(words("rows_more", &[("n", &n), ("total", &total)]), palette.fg_dim));
    }
    if *truncated {
        list = list.push(wrapped_label(word("node_apps_truncated"), palette.warn));
    }
    list.push(wrapped_label(word("node_apps_scope"), palette.fg_dim))
}

/// Nothing before the server was asked.
pub(super) fn sections<'a>(resources: &Resources, palette: &Palette) -> Element<'a, Message> {
    let mut page = column![].spacing(MD);
    match resources.worked().map(|worked| &worked.found) {
        None if resources.waiting() => page = page.push(wrapped_label(word("workloads_loading"), palette.fg_dim)),
        None => {}
        Some(None) => page = page.push(wrapped_label(word("not_connected"), palette.err)),
        Some(Some(found)) => {
            let server = resources.connection.as_deref().unwrap_or_default();
            page = page.push(services(&found.services, palette));
            page = page.push(apps(&found.apps, server, palette));
        }
    }
    page.into()
}
