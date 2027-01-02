//! The resources page: the server, the manifest to compare with, the differences and the containers.

use iced::widget::text::Wrapping;
use iced::widget::{Column, column, container, pick_list, row, text_input};
use iced::{Element, Length, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::{AuditRecord, AuditStatus};
use porthmos_feature_resources::{
    Container, Difference, Owner, Refusal, compare, compare_certificates, compare_ports, compare_routes,
};
use porthmos_ui::spacing::{LG, MD, SM, XS};

use super::search::{Search, Server};
use super::{Message, Resources, SEARCH_INPUT, network, node, workloads};
use crate::features::labels;
use crate::theme::Palette;
use crate::view::audit;
use crate::view::button::{Look, text_button};
use crate::view::text_fit::fit;
use crate::view::{bold_label, empty_state_with, filled, label, scroll, wrapped_label};

const NAME_CELLS: usize = 60;
const IMAGE_CELLS: usize = 80;
/// The most changes listed, and the widest what one did may be.
const CHANGES: usize = 100;
const CHANGE_CELLS: usize = 200;
/// The most containers, and the most ports, listed for one server, so that none pushes the others out of sight.
const MATCHES: usize = 20;
/// How the owner and the container share a row.
const OWNER_PORTION: u16 = 2;
const WHAT_PORTION: u16 = 3;

pub(super) fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.resources.{key}"), values)
}

pub(super) fn word(key: &str) -> String {
    words(key, &[])
}

/// Server text as it is shown: one line, cut, with nothing that hides or reorders characters.
pub(super) fn name(text: &str) -> String {
    fit(text, NAME_CELLS)
}

pub fn summary(resources: &Resources) -> Option<String> {
    let found = resources.current()?.result.as_ref().ok()?;
    Some(words("count", &[("n", &found.len().to_string())]))
}

pub fn controls<'a>(resources: &Resources, palette: &Palette) -> Vec<Element<'a, Message>> {
    if resources.connections.is_empty() {
        return Vec::new();
    }
    let refresh = (!resources.waiting()).then_some(Message::Refresh);
    vec![
        text_button(&word("choose_manifest"), Some(Message::Browse), Look::Normal, palette),
        text_button(&tr("Refresh"), refresh, Look::Primary, palette),
    ]
}

/// The mark and the word of an owner; never colour alone.
pub fn owner(owner: &Owner) -> (&'static str, &'static str) {
    match owner {
        Owner::Porthmos(_) => ("\u{25cf}", "porthmos"),
        Owner::Discovered => ("\u{25cb}", "discovered"),
        Owner::Other => ("\u{25c6}", "other"),
        Owner::Unknown => ("\u{25b2}", "unknown"),
    }
}

fn refusal(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::NotConnected => "not_connected",
        Refusal::NoDocker => "no_docker",
        Refusal::NoAccess => "no_access",
        Refusal::TooMany => "too_many",
        Refusal::Unreadable => "unreadable",
    }
}

pub fn difference(difference: &Difference) -> String {
    match difference {
        Difference::Missing { app } => words("missing", &[("app", app)]),
        Difference::NameTaken { app } => words("name_taken", &[("app", app)]),
        Difference::Image { app, container, wanted, found } => words(
            "image",
            &[
                ("app", app),
                ("container", &name(container)),
                ("wanted", &fit(wanted, IMAGE_CELLS)),
                ("found", &fit(found, IMAGE_CELLS)),
            ],
        ),
        Difference::NotRunning { app, container, state } => {
            words("not_running", &[("app", app), ("container", &name(container)), ("state", &name(state))])
        }
        Difference::Extra { app, container } => words("extra", &[("app", app), ("container", &name(container))]),
        Difference::NotListening { app, port } => words("not_listening", &[("app", app), ("port", &port.to_string())]),
        Difference::RouteMissing { route } => words("route_missing", &[("route", route)]),
        Difference::RouteDiffers { route, wanted, found } => {
            words("route_differs", &[("route", route), ("wanted", wanted), ("found", &name(found))])
        }
        Difference::RouteExtra { route } => words("route_extra", &[("route", &name(route))]),
        Difference::CertificateMissing { route } => words("certificate_missing", &[("route", route)]),
        Difference::CertificateExpired { route } => words("certificate_expired_route", &[("route", route)]),
    }
}

fn ruled<'a>(body: Column<'a, Message>, palette: &Palette) -> Element<'a, Message> {
    let rule = container(iced::widget::space()).width(Length::Fill).height(1.0).style(filled(palette.line));
    body.push(rule).spacing(SM).into()
}

/// The owner on the left, what is owned on the right.
pub(super) fn entry<'a>(who: &Owner, title: String, detail: String, palette: &Palette) -> Element<'a, Message> {
    let (mark, key) = owner(who);
    let label = wrapped_label(format!("{mark} {}", word(key)), palette.fg);
    let mut left = column![label].width(Length::FillPortion(OWNER_PORTION));
    if let Owner::Porthmos(id) = who {
        left = left.push(wrapped_label(format!("{}/{}/{}", id.project, id.environment, id.name), palette.fg_dim));
    }
    // Names, images and paths are long words: break them anywhere rather than run off the page.
    let what = column![
        bold_label(title, palette.fg_bright).wrapping(Wrapping::WordOrGlyph).width(Length::Fill),
        wrapped_label(detail, palette.fg_dim).wrapping(Wrapping::WordOrGlyph),
    ]
    .spacing(XS)
    .width(Length::FillPortion(WHAT_PORTION));
    ruled(column![row![left, what].spacing(SM)], palette)
}

fn found<'a>(found: &Container, palette: &Palette) -> Element<'a, Message> {
    let image = format!("{} \u{b7} {}", fit(&found.image, IMAGE_CELLS), name(&found.state));
    entry(&found.owner, name(&found.name), image, palette)
}

/// The choice of environment and host, and what differs.
fn drift<'a>(resources: &'a Resources, found: &[Container], palette: &Palette) -> Element<'a, Message> {
    let mut page = column![bold_label(word("drift"), palette.fg_bright)].spacing(SM);
    if let Some(problem) = &resources.problem {
        page = page.push(wrapped_label(word("bad_manifest"), palette.err));
        page = page.push(wrapped_label(problem.clone(), palette.fg));
    }
    let Some(manifest) = &resources.manifest else {
        if resources.problem.is_none() {
            page = page.push(wrapped_label(word("no_manifest"), palette.fg_dim));
        }
        return page.into();
    };
    let environments: Vec<String> = manifest.environments.keys().cloned().collect();
    let pick = |offered: Vec<String>, chosen: &Option<String>, on: fn(String) -> Message| {
        pick_list(offered, chosen.clone(), on)
            .style(crate::view::dropdown::style(palette))
            .menu_style(crate::view::dropdown::menu_style(palette))
            .text_size(porthmos_ui::text::BODY)
    };
    let choice = |title: &str, list| {
        row![label(word(title), palette.fg_dim), list].spacing(SM).align_y(alignment::Vertical::Center)
    };
    let environment = choice("environment", pick(environments, &resources.environment, Message::Environment));
    let host = choice("host", pick(manifest.hosts.clone(), &resources.host, Message::Host));
    // A narrow page puts the second choice below instead of squeezing its list.
    page = page.push(row![environment, host].spacing(MD).wrap().vertical_spacing(SM));
    match resources.environment.as_deref().zip(resources.host.as_deref()) {
        None => page = page.push(wrapped_label(word("choose"), palette.fg_dim)),
        Some((environment, host)) => {
            let Some(mut differences) = compare(manifest, environment, host, found) else {
                return page.push(wrapped_label(word("choose"), palette.fg_dim)).into();
            };
            let mut skipped = Vec::new();
            let read = resources.inspected().and_then(|inspected| inspected.result.as_ref().ok());
            match read.and_then(|found| compare_ports(manifest, environment, host, &found.ports)) {
                Some(more) => differences.extend(more),
                None => skipped.push("ports_not_compared"),
            }
            match read.and_then(|found| compare_certificates(manifest, environment, host, &found.certificates)) {
                Some(more) => differences.extend(more),
                None => skipped.push("certificates_not_compared"),
            }
            let held = resources.routed().and_then(|routed| routed.found.as_ref()?.as_ref().ok());
            match held.and_then(|held| compare_routes(manifest, environment, host, held)) {
                Some(more) => differences.extend(more),
                None => skipped.push("routes_not_compared"),
            }
            if differences.is_empty() {
                page = page.push(wrapped_label(word("no_drift"), palette.fg));
            }
            for one in &differences {
                page = page.push(wrapped_label(format!("\u{25b2} {}", difference(one)), palette.warn));
            }
            for key in skipped {
                page = page.push(wrapped_label(word(key), palette.fg_dim));
            }
        }
    }
    page.push(wrapped_label(word("compared"), palette.fg_dim)).into()
}

fn change<'a>(record: &AuditRecord, palette: &Palette) -> Element<'a, Message> {
    let [when, who, _, action] = audit::columns(record);
    // A plan's approval is only kept when the log has no end for it.
    let (result, color) = if record.action == "plan.approve" {
        (i18n::text("gui.plans.no_result"), palette.warn)
    } else {
        (audit::outcome_text(record.outcome), audit::outcome_color(record.outcome, palette))
    };
    let head = row![
        bold_label(action, palette.fg_bright).wrapping(Wrapping::WordOrGlyph).width(Length::Fill),
        label(result, color),
    ]
    .spacing(SM);
    let did = fit(&audit::summary_text(record), CHANGE_CELLS);
    let body = column![
        head,
        wrapped_label(did, palette.fg).wrapping(Wrapping::WordOrGlyph),
        wrapped_label(format!("{when} \u{b7} {who}"), palette.fg_dim),
    ]
    .spacing(XS);
    ruled(column![body], palette)
}

/// What this computer's audit log says was changed on the chosen server.
fn changes<'a>(resources: &Resources, palette: &Palette) -> Element<'a, Message> {
    let history = &resources.history;
    let mut list =
        column![bold_label(word("history"), palette.fg_bright), wrapped_label(word("history_scope"), palette.fg_dim),]
            .spacing(SM);
    let Some(status) = &history.status else {
        return list.push(wrapped_label(word("history_loading"), palette.fg_dim)).into();
    };
    if !matches!(status, AuditStatus::Intact { .. }) {
        list = list.push(wrapped_label(audit::status_text(status), audit::status_color(status, palette)));
    }
    if history.locked {
        return list.push(wrapped_label(i18n::text("local_data.sealed_entry"), palette.warn)).into();
    }
    let server = resources.connection.as_deref().unwrap_or_default();
    let total = history.of(server).count();
    if total == 0 && *status != AuditStatus::Unavailable {
        list = list.push(wrapped_label(word("history_empty"), palette.fg_dim));
    }
    for record in history.of(server).take(CHANGES) {
        list = list.push(change(record, palette));
    }
    if total > CHANGES {
        let values = [("n", CHANGES.to_string()), ("total", total.to_string())];
        let values: Vec<(&str, &str)> = values.iter().map(|(key, value)| (*key, value.as_str())).collect();
        list = list.push(wrapped_label(words("history_more", &values), palette.fg_dim));
    }
    list.into()
}

fn search_bar<'a>(search: &Search, palette: &Palette) -> Element<'a, Message> {
    let input = text_input(&word("search_hint"), &search.query)
        .id(SEARCH_INPUT)
        .on_input(Message::Query)
        .on_submit(Message::Search)
        .style(crate::view::input::style(palette))
        .size(porthmos_ui::text::BODY)
        .font(iced::Font::DEFAULT);
    let go = search.ready().then_some(Message::Search);
    let mut bar = row![input, text_button(&word("search"), go, Look::Normal, palette)]
        .spacing(SM)
        .align_y(alignment::Vertical::Center);
    if search.shown() {
        bar = bar.push(text_button(&word("search_close"), Some(Message::CloseSearch), Look::Normal, palette));
    }
    bar.into()
}

/// How far the search is and how many servers could not be read.
pub fn progress(search: &Search) -> String {
    let done = search.servers.iter().filter(|server| server.done()).count();
    let failed = search.servers.iter().filter(|server| server.failed()).count();
    let (done, total) = (done.to_string(), search.servers.len().to_string());
    words("search_progress", &[("done", &done), ("total", &total), ("failed", &failed.to_string())])
}

fn results<'a>(search: &Search, palette: &Palette) -> Element<'a, Message> {
    let mut list =
        column![wrapped_label(progress(search), palette.fg), wrapped_label(word("search_scope"), palette.fg_dim),]
            .spacing(SM);
    for server in &search.servers {
        list = list.push(bold_label(name(&server.name), palette.fg_bright).wrapping(Wrapping::WordOrGlyph));
        list = matched(list, search, server, palette);
        list = matched_services(list, search, server, palette);
    }
    list.into()
}

/// What one server answered, containers first; a list that could not be read says so in its own line.
fn matched<'a>(
    mut list: Column<'a, Message>, search: &Search, server: &Server, palette: &Palette,
) -> Column<'a, Message> {
    if server.run.is_none() {
        return list.push(wrapped_label(word("search_queued"), palette.fg_dim));
    }
    let failure = |key| wrapped_label(format!("\u{25b2} {}", word(key)), palette.err);
    match &server.containers {
        None => list = list.push(wrapped_label(word("loading"), palette.fg_dim)),
        Some(Err(reason)) => list = list.push(failure(refusal(*reason))),
        Some(Ok(containers)) => {
            let matches = search.matches(containers);
            if matches.is_empty() {
                list = list.push(wrapped_label(word("search_none"), palette.fg_dim));
            }
            for one in matches.iter().take(MATCHES) {
                list = list.push(found(one, palette));
            }
            list = cut(list, matches.len(), palette);
        }
    }
    match &server.ports {
        None => list = list.push(wrapped_label(word("network_loading"), palette.fg_dim)),
        Some(Err(reason)) => list = list.push(failure(network::refusal(*reason))),
        Some(Ok(part)) => {
            for line in network::coverage(part.state) {
                list = list.push(wrapped_label(line, palette.warn));
            }
            let matches = search.listeners(&part.items);
            if matches.is_empty() {
                list = list.push(wrapped_label(word("search_no_ports"), palette.fg_dim));
            }
            for one in matches.iter().take(MATCHES) {
                let (title, detail) = network::port(one);
                list = list.push(entry(&Owner::Unknown, title, detail, palette));
            }
            list = cut(list, matches.len(), palette);
            if search.hidden_programs(&part.items) {
                list = list.push(wrapped_label(word("search_hidden"), palette.fg_dim));
            }
        }
    }
    list
}

fn matched_services<'a>(
    mut list: Column<'a, Message>, search: &Search, server: &Server, palette: &Palette,
) -> Column<'a, Message> {
    if server.run.is_none() {
        return list;
    }
    match &server.services {
        None => list = list.push(wrapped_label(word("search_services_loading"), palette.fg_dim)),
        Some(Err(reason)) => {
            let why = word(workloads::refusal(*reason));
            list = list.push(wrapped_label(format!("\u{25b2} {why}"), palette.err));
        }
        Some(Ok(services)) => {
            let matches = search.services(services);
            if matches.is_empty() {
                list = list.push(wrapped_label(word("search_no_services"), palette.fg_dim));
            }
            for one in matches.iter().take(MATCHES) {
                let (title, detail) = workloads::service(one);
                list = list.push(entry(&Owner::Unknown, title, detail, palette));
            }
            list = cut(list, matches.len(), palette);
        }
    }
    list
}

/// Says how many matches are not shown.
fn cut<'a>(list: Column<'a, Message>, total: usize, palette: &Palette) -> Column<'a, Message> {
    if total <= MATCHES {
        return list;
    }
    let (n, total) = (MATCHES.to_string(), total.to_string());
    list.push(wrapped_label(words("rows_more", &[("n", &n), ("total", &total)]), palette.fg_dim))
}

pub fn body<'a>(resources: &'a Resources, palette: &'a Palette) -> Element<'a, Message> {
    if resources.connections.is_empty() {
        return empty_state_with(word("connect_first"), tr("Show connections"), Message::Connections, palette);
    }
    let servers = pick_list(resources.connections.clone(), resources.connection.clone(), Message::Connection)
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY);
    let mut page = column![search_bar(&resources.search, palette)].spacing(MD);
    if !resources.labels.is_empty() {
        let all = Some((word("search_all"), Message::Scope(None)));
        let scope = resources.search.scope.as_ref();
        let pick = |id| Message::Scope(Some(id));
        page = page.push(labels::buttons(&resources.labels, all, scope, pick, palette));
    }
    if resources.search.shown() {
        return scroll_page(page.push(results(&resources.search, palette)), palette);
    }
    page = page.extend([
        wrapped_label(word("intro"), palette.fg).into(),
        row![label(word("server"), palette.fg_dim), servers].spacing(SM).align_y(alignment::Vertical::Center).into(),
    ]);
    match resources.current().map(|listing| &listing.result) {
        None if resources.waiting() => page = page.push(wrapped_label(word("loading"), palette.fg_dim)),
        None => page = page.push(wrapped_label(word("not_listed"), palette.fg_dim)),
        Some(Err(reason)) => page = page.push(wrapped_label(word(refusal(*reason)), palette.err)),
        // Differences are only worked out from a whole list.
        Some(Ok(containers)) => {
            page = page.push(drift(resources, containers, palette));
            let mut list = column![bold_label(word("containers"), palette.fg_bright)].spacing(SM);
            if containers.is_empty() {
                list = list.push(wrapped_label(word("empty"), palette.fg_dim));
            }
            // shortcut: every row is laid out (at most MAX_CONTAINERS); virtualise if a server makes it slow.
            for one in containers {
                list = list.push(found(one, palette));
            }
            page = page.push(list);
        }
    }
    page = page.push(workloads::sections(resources, palette));
    page = page.push(network::sections(resources, palette));
    page = page.push(node::sections(resources, palette));
    // The log is this computer's own: it is shown whether or not the server answered.
    page = page.push(changes(resources, palette));
    scroll_page(page, palette)
}

fn scroll_page<'a>(page: Column<'a, Message>, palette: &Palette) -> Element<'a, Message> {
    iced::widget::scrollable(container(page).padding(LG).width(Length::Fill))
        .style(scroll::style(palette))
        .height(Length::Fill)
        .into()
}
