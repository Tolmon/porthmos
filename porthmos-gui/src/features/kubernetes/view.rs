//! The Kubernetes page: the server, then the cluster as namespaces, workloads and events, or one pod's logs.
//! Every name, message and log line comes from the cluster and is shown as untrusted text.

use iced::widget::{Column, column, container, pick_list, row, scrollable};
use iced::{Element, Length, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_feature_kubernetes::{Cluster, Event, Namespace, Overview, Refusal, Risk, Workload};
use porthmos_ui::spacing::{LG, MD, SM, XS};

use super::{Kubernetes, Message, Tab};
use crate::theme::Palette;
use crate::view::button::{Look, text_button};
use crate::view::text_fit::{fit, multiline};
use crate::view::{bold_label, empty_state_with, filled, scroll, wrapped_label};

/// The most rows of one list, and the most log lines, that are drawn.
const ROWS: usize = 500;
const LOG_LINES: usize = 2000;
/// The widest a name, a message and a log line may be.
const NAME_CELLS: usize = 160;
const TEXT_CELLS: usize = 600;

fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.kube.{key}"), values)
}

fn word(key: &str) -> String {
    words(key, &[])
}

fn overview(page: &Kubernetes) -> Option<&Overview> {
    match page.current()? {
        Ok(Cluster::Loaded(overview)) => Some(overview),
        _ => None,
    }
}

pub fn summary(page: &Kubernetes) -> Option<String> {
    let overview = overview(page)?;
    Some(fit(&format!("{} · {}", overview.context, overview.server), NAME_CELLS))
}

pub fn controls<'a>(page: &Kubernetes, palette: &Palette) -> Vec<Element<'a, Message>> {
    if page.connections.is_empty() {
        return Vec::new();
    }
    let refresh = (!page.waiting()).then_some(Message::Refresh);
    vec![text_button(&tr("Refresh"), refresh, Look::Normal, palette)]
}

pub fn refusal(refusal: &Refusal) -> String {
    match refusal {
        Refusal::NotConnected => word("not_connected"),
        Refusal::NoKubectl => word("no_kubectl"),
        Refusal::BadKubeconfig => word("bad_kubeconfig"),
        Refusal::Locked => word("locked"),
        Refusal::TooLarge => word("too_large"),
        Refusal::Unreadable => word("unreadable"),
        Refusal::Failed(why) => words("failed", &[("why", &fit(why, TEXT_CELLS))]),
    }
}

/// A line for each thing the owner is asked to allow.
pub fn risk(risk: &Risk) -> String {
    match risk {
        Risk::Runs(command) => words("runs", &[("command", &fit(command, TEXT_CELLS))]),
        Risk::Reads(file) => words("reads", &[("file", &fit(file, TEXT_CELLS))]),
    }
}

pub fn forget<'a>(connection: &str, palette: &Palette) -> Element<'a, Message> {
    wrapped_label(words("forget_question", &[("server", &fit(connection, NAME_CELLS))]), palette.fg).into()
}

/// The kubeconfig buttons, on their own rows so a narrow window keeps them.
fn kubeconfig_buttons<'a>(kept: bool, palette: &Palette) -> Element<'a, Message> {
    let title = if kept { "Replace kubeconfig…" } else { "Add kubeconfig…" };
    let look = if kept { Look::Normal } else { Look::Primary };
    let mut buttons = row![text_button(&tr(title), Some(Message::Choose), look, palette)].spacing(SM);
    if kept {
        buttons = buttons.push(text_button(&tr("Forget kubeconfig…"), Some(Message::Forget), Look::Normal, palette));
    }
    buttons.wrap().into()
}

fn rule<'a>(palette: &Palette) -> Element<'a, Message> {
    container(iced::widget::space()).width(Length::Fill).height(1.0).style(filled(palette.line)).into()
}

fn workload<'a>(one: &Workload, palette: &Palette) -> Element<'a, Message> {
    let name = fit(&format!("{} · {}/{}", one.kind, one.namespace, one.name), NAME_CELLS);
    let mut state = fit(&one.state, NAME_CELLS);
    if one.restarts > 0 {
        state = format!("{state} · {}", words("restarts", &[("n", &one.restarts.to_string())]));
    }
    let text = column![wrapped_label(name, palette.fg_bright), wrapped_label(state, palette.fg_dim)]
        .spacing(XS)
        .width(Length::Fill);
    let mut line = row![text].spacing(SM).align_y(alignment::Vertical::Center);
    if one.kind == "Pod" {
        let logs = Message::Logs(one.namespace.clone(), one.name.clone());
        line = line.push(text_button(&tr("Logs"), Some(logs), Look::Normal, palette));
    }
    line.into()
}

fn event<'a>(one: &Event, palette: &Palette) -> Element<'a, Message> {
    let head = fit(&format!("{} · {} · {}", one.reason, one.object, one.namespace), NAME_CELLS);
    // Not by colour alone.
    let (head, color) =
        if one.warning { (format!("\u{25b2} {head}"), palette.warn) } else { (head, palette.fg_bright) };
    let when = format!("{} · ×{}", fit(&one.time, NAME_CELLS), one.count);
    column![
        wrapped_label(head, color),
        wrapped_label(fit(&one.message, TEXT_CELLS), palette.fg),
        wrapped_label(when, palette.fg_dim),
    ]
    .spacing(XS)
    .into()
}

fn namespace<'a>(one: &Namespace, chosen: bool, palette: &Palette) -> Element<'a, Message> {
    let look = if chosen { Look::Chosen } else { Look::Normal };
    let press = Message::Namespace(Some(one.name.clone()));
    row![
        text_button(&fit(&one.name, NAME_CELLS), Some(press), look, palette),
        wrapped_label(fit(&one.status, NAME_CELLS), palette.fg_dim),
    ]
    .spacing(SM)
    .align_y(alignment::Vertical::Center)
    .into()
}

/// One list: its rows, or why it can't be read, or that it is empty.
fn listed<'a, T>(
    mut page: Column<'a, Message>, list: &Result<Vec<T>, Refusal>, empty: &str, palette: &Palette,
    draw: impl Fn(&T) -> Element<'a, Message>,
) -> Column<'a, Message> {
    let items = match list {
        Err(why) => return page.push(wrapped_label(refusal(why), palette.err)),
        Ok(items) if items.is_empty() => return page.push(wrapped_label(word(empty), palette.fg_dim)),
        Ok(items) => items,
    };
    for item in items.iter().take(ROWS) {
        page = page.push(draw(item)).push(rule(palette));
    }
    if items.len() > ROWS {
        let more = (items.len() - ROWS).to_string();
        page = page.push(wrapped_label(words("more", &[("n", &more)]), palette.fg_dim));
    }
    page
}

fn cluster<'a>(
    mut page: Column<'a, Message>, state: &Kubernetes, found: &Overview, palette: &Palette,
) -> Column<'a, Message> {
    if !found.saved {
        page = page.push(wrapped_label(word("not_saved"), palette.warn));
    }
    for complaint in &found.partial {
        page = page.push(wrapped_label(words("partial", &[("why", &fit(complaint, TEXT_CELLS))]), palette.warn));
    }
    let tab = |tab: Tab, title: &str| {
        let look = if state.tab == tab { Look::Chosen } else { Look::Normal };
        text_button(&tr(title), Some(Message::Tab(tab)), look, palette)
    };
    page = page.push(
        row![tab(Tab::Namespaces, "Namespaces"), tab(Tab::Workloads, "Workloads"), tab(Tab::Events, "Events")]
            .spacing(XS)
            .wrap(),
    );
    let scope = match &found.namespace {
        Some(name) => words("in_namespace", &[("name", &fit(name, NAME_CELLS))]),
        None => word("all_namespaces"),
    };
    page = page.push(wrapped_label(scope, palette.fg_dim));
    match state.tab {
        Tab::Namespaces => {
            let look = if found.namespace.is_none() { Look::Chosen } else { Look::Normal };
            page = page.push(text_button(&tr("All namespaces"), Some(Message::Namespace(None)), look, palette));
            listed(page, &found.namespaces, "no_namespaces", palette, |one| {
                namespace(one, found.namespace.as_ref() == Some(&one.name), palette)
            })
        }
        Tab::Workloads => listed(page, &found.workloads, "no_workloads", palette, |one| workload(one, palette)),
        Tab::Events => listed(page, &found.events, "no_events", palette, |one| event(one, palette)),
    }
}

fn logs<'a>(mut page: Column<'a, Message>, state: &Kubernetes, palette: &Palette) -> Column<'a, Message> {
    let Some(logs) = state.logs() else {
        return page;
    };
    let pod = fit(&format!("{}/{}", logs.namespace, logs.pod), NAME_CELLS);
    page = page
        .push(text_button(&tr("Back"), Some(Message::Back), Look::Normal, palette))
        .push(bold_label(pod, palette.fg_bright));
    match &logs.lines {
        None => page.push(wrapped_label(word("loading"), palette.fg_dim)),
        Some(Err(why)) => page.push(wrapped_label(refusal(why), palette.err)),
        Some(Ok(lines)) if lines.is_empty() => page.push(wrapped_label(word("no_logs"), palette.fg_dim)),
        Some(Ok(lines)) => {
            // The newest are at the end.
            let shown: Vec<String> =
                lines.iter().skip(lines.len().saturating_sub(LOG_LINES)).map(|line| fit(line, TEXT_CELLS)).collect();
            page.push(
                iced::widget::text(multiline(&shown.join("\n")))
                    .size(porthmos_ui::text::BODY)
                    .font(porthmos_ui::code_mono())
                    .color(palette.fg),
            )
        }
    }
}

pub fn body<'a>(state: &'a Kubernetes, palette: &'a Palette) -> Element<'a, Message> {
    if state.connections.is_empty() {
        return empty_state_with(word("connect_first"), tr("Show connections"), Message::Connections, palette);
    }
    let servers = pick_list(state.connections.clone(), state.connection.clone(), Message::Connection)
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY);
    let mut page = column![
        row![wrapped_label(word("server"), palette.fg_dim).width(Length::Shrink), servers]
            .spacing(SM)
            .align_y(alignment::Vertical::Center),
    ]
    .spacing(MD);
    if state.logs().is_some() {
        page = logs(page, state, palette);
    } else {
        match state.current() {
            None if state.waiting() => page = page.push(wrapped_label(word("loading"), palette.fg_dim)),
            None => page = page.push(wrapped_label(word("not_loaded"), palette.fg_dim)),
            Some(Ok(Cluster::Missing)) => {
                page = page.push(wrapped_label(word("intro"), palette.fg)).push(kubeconfig_buttons(false, palette));
            }
            Some(Ok(Cluster::Consent(risks))) => {
                page = page.push(wrapped_label(word("consent"), palette.warn));
                for one in risks {
                    page = page.push(wrapped_label(risk(one), palette.fg_bright));
                }
                page = page
                    .push(text_button(&tr("Allow and load"), Some(Message::Allow), Look::Normal, palette))
                    .push(kubeconfig_buttons(true, palette));
            }
            Some(Ok(Cluster::Loaded(found))) => {
                page = cluster(page.push(kubeconfig_buttons(true, palette)), state, found, palette);
            }
            Some(Err(why)) => {
                page = page.push(wrapped_label(refusal(why), palette.err));
                if *why != Refusal::NotConnected {
                    page = page.push(kubeconfig_buttons(false, palette));
                }
            }
        }
    }
    scrollable(container(page).padding(LG).width(Length::Fill))
        .style(scroll::style(palette))
        .height(Length::Fill)
        .into()
}
