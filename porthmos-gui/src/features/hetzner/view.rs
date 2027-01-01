//! The Hetzner Cloud page: the token, the order form, what became of the last order or delete, and the project's servers.
//! Every name, description and message comes from the API and is shown as untrusted text.

use iced::widget::{Column, column, container, pick_list, row, scrollable, text_input};
use iced::{Element, Length};
use porthmos_core::i18n::{self, label as tr};
use porthmos_feature_hetzner::{Deletion, Price, Quote, Refusal, Server, ServerList, valid_name};
use porthmos_ui::spacing::{LG, MD, SM, XS};

use super::{Hetzner, Message, Outcome, Removal, Typed};
use crate::theme::Palette;
use crate::view::button::{Look, text_button};
use crate::view::text_fit::fit;
use crate::view::{bold_label, scroll, wrapped_label};

const NAME_CELLS: usize = 80;
const TEXT_CELLS: usize = 400;
const FORM_WIDTH: f32 = 440.0;

fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.hetzner.{key}"), values)
}

fn word(key: &str) -> String {
    words(key, &[])
}

/// One entry of a pick list: what it stands for, and what it says.
#[derive(Debug, Clone, PartialEq)]
struct Choice<T> {
    value: T,
    label: String,
}

impl<T> std::fmt::Display for Choice<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

pub fn refusal(refusal: &Refusal) -> String {
    match refusal {
        Refusal::BadToken => word("bad_token"),
        Refusal::Locked => word("locked"),
        Refusal::Unsaved => word("unsaved"),
        Refusal::BadKey => word("bad_key"),
        Refusal::Unavailable => word("unavailable"),
        Refusal::StaleQuote => word("stale_quote"),
        Refusal::Protected => word("protected"),
        Refusal::Changed => word("changed"),
        Refusal::Unsettled => word("unsettled"),
        Refusal::Unreachable => word("unreachable"),
        Refusal::Unreadable => word("unreadable"),
        Refusal::Api(why) => words("api", &[("why", &fit(why, TEXT_CELLS))]),
    }
}

/// The API writes amounts with up to ten decimals; two are kept at least.
pub(crate) fn amount(text: &str) -> String {
    let Some((whole, decimals)) = text.split_once('.') else {
        return fit(text, NAME_CELLS);
    };
    let decimals = decimals.trim_end_matches('0');
    fit(&format!("{whole}.{decimals:0<2}"), NAME_CELLS)
}

fn price(key: &str, price: &Price, currency: &str) -> String {
    let currency = fit(currency, NAME_CELLS);
    words(key, &[("monthly", &amount(&price.monthly)), ("hourly", &amount(&price.hourly)), ("currency", &currency)])
}

pub fn controls<'a>(page: &Hetzner, palette: &Palette) -> Vec<Element<'a, Message>> {
    let refresh = (!page.loading).then_some(Message::Refresh);
    vec![text_button(&tr("Refresh"), refresh, Look::Normal, palette)]
}

pub fn review<'a>(page: &Hetzner, quote: &Quote, palette: &Palette) -> Element<'a, Message> {
    let order = &quote.order;
    let location = page
        .catalog()
        .and_then(|catalog| catalog.locations.iter().find(|one| one.name == order.location))
        .map_or_else(|| order.location.clone(), |one| format!("{} · {}, {}", one.name, one.city, one.country));
    let key = order.key.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let line = |key: &str, value: &str| wrapped_label(words(key, &[("v", &fit(value, NAME_CELLS))]), palette.fg);
    column![
        line("name_is", &order.name),
        line("type_is", &order.server_type),
        line("location_is", &location),
        line("image_is", &order.image),
        line("key_is", &key),
        bold_label(price("server_price", &quote.server, &quote.currency), palette.fg_bright),
        bold_label(price("ipv4_price", &quote.ipv4, &quote.currency), palette.fg_bright),
        wrapped_label(word("costs"), palette.warn),
    ]
    .spacing(XS)
    .into()
}

pub fn forget<'a>(palette: &Palette) -> Element<'a, Message> {
    wrapped_label(word("forget_question"), palette.fg).into()
}

/// What a delete destroys, what stays and what keeps costing money, then the name to type.
pub fn deletion<'a>(page: &Hetzner, deletion: &Deletion, palette: &Palette) -> Element<'a, Message> {
    let name = fit(&deletion.name, NAME_CELLS);
    let count = |number: usize| number.to_string();
    let mut lines = vec![(words("delete_what", &[("name", &name), ("id", &deletion.id.to_string())]), palette.err)];
    if deletion.backups > 0 || deletion.backups_on {
        lines.push((words("delete_backups", &[("count", &count(deletion.backups))]), palette.err));
    }
    lines.push((word("delete_snapshots"), palette.fg));
    for address in [&deletion.ipv4, &deletion.ipv6].into_iter().flatten() {
        let key = if address.kept { "delete_ip_kept" } else { "delete_ip_lost" };
        lines.push((words(key, &[("ip", &fit(&address.ip, NAME_CELLS))]), palette.fg));
    }
    if deletion.volumes > 0 {
        lines.push((words("delete_volumes", &[("count", &count(deletion.volumes))]), palette.warn));
    }
    if deletion.floating_ips > 0 {
        lines.push((words("delete_floating", &[("count", &count(deletion.floating_ips))]), palette.warn));
    }
    let address = deletion.ipv4.as_ref().map(|address| address.ip.as_str());
    if let Some(saved) = page.hosts.iter().find(|(host, _)| Some(host.as_str()) == address) {
        lines.push((words("delete_connection", &[("name", &fit(&saved.1, NAME_CELLS))]), palette.fg));
    }
    let mut all = column![].spacing(XS);
    for (line, color) in lines {
        all = all.push(wrapped_label(line, color));
    }
    all = all.push(wrapped_label(words("delete_type", &[("name", &name)]), palette.fg_bright));
    let field = input(&page.confirm, "", palette).id(crate::app::App::dialog_input_id()).on_input(Message::Confirm);
    all = all.push(field);
    if !page.confirm.is_empty() && page.confirm != deletion.name {
        all = all.push(wrapped_label(word("delete_mismatch"), palette.err));
    }
    all.into()
}

fn removal<'a>(removal: &Removal, palette: &Palette) -> Element<'a, Message> {
    let said = |key: &str, name: &str| words(key, &[("name", &fit(name, NAME_CELLS))]);
    match removal {
        Removal::Deleting { name, .. } => wrapped_label(said("deleting", name), palette.fg_dim).into(),
        Removal::Unknown { pending, checking } => {
            let key = if pending.token_changed { "delete_unknown_token" } else { "delete_unknown" };
            let check = (!checking && !pending.token_changed).then_some(Message::CheckDelete);
            let done = (!checking).then_some(Message::DeleteDone);
            column![
                wrapped_label(said(key, &pending.name), palette.warn),
                row![
                    text_button(&tr("Check again"), check, Look::Primary, palette),
                    text_button(&tr("Stop tracking"), done, Look::Normal, palette),
                ]
                .spacing(SM)
                .wrap(),
            ]
            .spacing(SM)
            .into()
        }
        Removal::Deleted { name } => wrapped_label(said("deleted", name), palette.ok).into(),
    }
}

fn picker<'a, T: Clone + PartialEq + 'a>(
    title: &str, choices: Vec<Choice<T>>, chosen: Option<&T>, message: fn(T) -> Message, palette: &Palette,
) -> Element<'a, Message> {
    let selected = choices.iter().find(|choice| Some(&choice.value) == chosen).cloned();
    let list = pick_list(choices, selected, move |choice: Choice<T>| message(choice.value))
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY)
        .width(Length::Fill);
    column![wrapped_label(tr(title), palette.fg_dim), list].spacing(XS).into()
}

fn input<'a>(value: &str, placeholder: &str, palette: &Palette) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .style(crate::view::input::style(palette))
        .size(porthmos_ui::text::BODY)
        .font(porthmos_ui::SANS)
}

fn token_form<'a>(page: &Hetzner, palette: &Palette) -> Element<'a, Message> {
    let ready = porthmos_feature_hetzner::Token::new(page.token.text()).is_some() && !page.loading;
    column![
        wrapped_label(word("intro"), palette.fg),
        input(page.token.text(), &word("token"), palette)
            .secure(true)
            .on_input(|typed| Message::Token(Typed::new(typed)))
            .on_submit(Message::SaveToken),
        text_button(&tr("Save token"), ready.then_some(Message::SaveToken), Look::Primary, palette),
    ]
    .spacing(SM)
    .into()
}

fn order_form<'a>(page: &Hetzner, palette: &Palette) -> Element<'a, Message> {
    let Some(catalog) = page.catalog() else {
        return column![].into();
    };
    let choices = &page.choices;
    let locations = catalog
        .locations
        .iter()
        .map(|one| Choice {
            value: one.name.clone(),
            label: fit(&format!("{} · {}, {}", one.name, one.city, one.country), NAME_CELLS),
        })
        .collect();
    let types: Vec<_> = catalog
        .server_types
        .iter()
        .filter(|one| choices.location.as_ref().is_some_and(|location| one.locations.contains(location)))
        .map(|one| Choice {
            value: one.name.clone(),
            label: fit(
                &words(
                    "type_line",
                    &[
                        ("name", &one.name),
                        ("cores", &one.cores.to_string()),
                        ("memory", &one.memory_gb),
                        ("disk", &one.disk_gb.to_string()),
                        ("arch", &one.architecture),
                    ],
                ),
                NAME_CELLS,
            ),
        })
        .collect();
    let architecture = catalog
        .server_types
        .iter()
        .find(|one| Some(&one.name) == choices.server_type.as_ref())
        .map(|one| one.architecture.as_str());
    let images = catalog
        .images
        .iter()
        .filter(|image| Some(image.architecture.as_str()) == architecture)
        .map(|image| Choice { value: image.name.clone(), label: fit(&image.description, NAME_CELLS) })
        .collect();
    let keys = page
        .keys()
        .iter()
        .map(|key| Choice { value: key.path.clone(), label: fit(&key.to_string(), NAME_CELLS) })
        .collect();
    let name = choices.name.trim();
    let mut form = column![
        wrapped_label(tr("Server name"), palette.fg_dim),
        input(&choices.name, "web-1", palette).on_input(Message::Name).on_submit(Message::Review),
    ]
    .spacing(XS);
    if !name.is_empty() && !valid_name(name) {
        form = form.push(wrapped_label(word("bad_name"), palette.err));
    }
    let mut form = column![
        form,
        picker("Location", locations, choices.location.as_ref(), Message::Location, palette),
        picker("Server type", types, choices.server_type.as_ref(), Message::Type, palette),
        picker("Image", images, choices.image.as_ref(), Message::Image, palette),
        picker("SSH public key", keys, choices.key.as_ref(), Message::Key, palette),
    ]
    .spacing(MD);
    if page.keys().is_empty() {
        form = form.push(wrapped_label(word("no_keys"), palette.warn));
    }
    let ready = page.order().is_some() && !page.quoting;
    form = form.push(text_button(&tr("Review…"), ready.then_some(Message::Review), Look::Primary, palette));
    if page.quoting {
        form = form.push(wrapped_label(word("pricing"), palette.fg_dim));
    }
    form.into()
}

fn result<'a>(page: &Hetzner, outcome: &Outcome, palette: &Palette) -> Element<'a, Message> {
    let button = |title: &str, message, look| text_button(&tr(title), Some(message), look, palette);
    match outcome {
        Outcome::Creating => wrapped_label(word("creating"), palette.fg_dim).into(),
        Outcome::Unknown { pending, checking } => {
            let name = fit(&pending.name, NAME_CELLS);
            let check = (!checking).then_some(Message::Check);
            let done = (!checking).then_some(Message::Done);
            column![
                wrapped_label(words("unknown", &[("name", &name)]), palette.warn),
                row![
                    text_button(&tr("Check again"), check, Look::Primary, palette),
                    text_button(&tr("Back to the form"), done, Look::Normal, palette),
                ]
                .spacing(SM)
                .wrap(),
            ]
            .spacing(SM)
            .into()
        }
        Outcome::Made { server, saved_as, boot } => {
            let saved_as = fit(saved_as, NAME_CELLS);
            let line =
                |key: &str, value: &str| wrapped_label(words(key, &[("v", &fit(value, NAME_CELLS))]), palette.fg);
            let mut card = column![
                bold_label(words("created", &[("name", &fit(&server.name, NAME_CELLS))]), palette.fg_bright),
                line("address_is", &server.ipv4),
                line("type_is", &server.server_type),
                line("location_is", &server.location),
                line("status_is", &server.status),
            ]
            .spacing(XS);
            card = match boot {
                None => card.push(wrapped_label(word("starting"), palette.fg_dim)),
                Some(Ok(())) => card.push(wrapped_label(word("started"), palette.ok)),
                Some(Err(why)) => card.push(wrapped_label(refusal(why), palette.err)),
            };
            let saved = page.saved.iter().any(|name| fit(name, NAME_CELLS) == saved_as);
            let key = if saved { "saved_as" } else { "saving_as" };
            card = card.push(wrapped_label(words(key, &[("name", &saved_as)]), palette.fg));
            let open = page.open.iter().any(|name| fit(name, NAME_CELLS) == saved_as);
            let next = if open {
                button("Install Porthmos Node", Message::InstallNode, Look::Primary)
            } else {
                card = card.push(wrapped_label(words("connect_first", &[("name", &saved_as)]), palette.fg_dim));
                button("Show connections", Message::Connections, Look::Primary)
            };
            card.push(row![next, button("Create another", Message::Done, Look::Normal)].spacing(SM).wrap())
                .spacing(SM)
                .into()
        }
    }
}

fn listed<'a>(page: &Hetzner, server: &Server, palette: &Palette) -> Element<'a, Message> {
    let field = |value: &str| if value.is_empty() { "—".to_string() } else { fit(value, NAME_CELLS) };
    let line = words(
        "server_line",
        &[
            ("type", &field(&server.server_type)),
            ("location", &field(&server.location)),
            ("address", &field(&server.ipv4)),
            ("status", &field(&server.status)),
        ],
    );
    let mut card =
        column![bold_label(field(&server.name), palette.fg_bright), wrapped_label(line, palette.fg)].spacing(XS);
    let delete = (page.planning.is_none() && !page.deleting() && !page.busy()).then_some(Message::Delete(server.id));
    let delete = text_button(&tr("Delete server…"), delete, Look::Normal, palette);
    if let Some(name) = page.saved_for(server) {
        card = card.push(wrapped_label(words("saved_as", &[("name", &fit(name, NAME_CELLS))]), palette.fg_dim));
    } else if super::address(server).is_some() {
        let free = !page.saving.contains(&server.ipv4);
        let press = free.then_some(Message::Save(server.id));
        let save = text_button(&tr("Save as connection"), press, Look::Normal, palette);
        return with_delete(page, server, card.push(row![save, delete].spacing(SM).wrap()), palette);
    }
    with_delete(page, server, card.push(delete), palette)
}

/// What is happening to this server's delete, under its buttons.
fn with_delete<'a>(
    page: &Hetzner, server: &Server, mut card: Column<'a, Message>, palette: &Palette,
) -> Element<'a, Message> {
    if page.planning == Some(server.id) {
        card = card.push(wrapped_label(word("reading"), palette.fg_dim));
    }
    if let Some((_, why)) = page.kept.as_ref().filter(|kept| kept.0 == server.id) {
        card = card.push(wrapped_label(refusal(why), palette.err));
    }
    card.into()
}

fn servers<'a>(page: &Hetzner, list: &ServerList, palette: &Palette) -> Element<'a, Message> {
    let mut all = column![bold_label(word("servers"), palette.fg_bright)].spacing(MD);
    if list.servers.is_empty() {
        all = all.push(wrapped_label(word("no_servers"), palette.fg_dim));
    } else {
        all = all.push(wrapped_label(word("save_hint"), palette.fg_dim));
    }
    for server in &list.servers {
        all = all.push(listed(page, server, palette));
    }
    if list.more {
        let shown = list.servers.len().to_string();
        all = all.push(wrapped_label(words("more_servers", &[("count", &shown)]), palette.warn));
    }
    all.into()
}

pub fn body<'a>(state: &'a Hetzner, palette: &'a Palette) -> Element<'a, Message> {
    let mut page = column![].spacing(MD).max_width(FORM_WIDTH);
    if let Some(refused) = &state.refused {
        page = page.push(wrapped_label(refusal(refused), palette.err));
    }
    if let Some(outcome) = &state.result {
        page = page.push(result(state, outcome, palette));
    }
    if let Some(last) = &state.removal {
        page = page.push(removal(last, palette));
    }
    match &state.setup {
        None if state.loading => page = page.push(wrapped_label(word("loading"), palette.fg_dim)),
        None => page = page.push(wrapped_label(word("not_loaded"), palette.fg_dim)),
        Some(setup) => {
            if let Some(Err(why)) = &setup.catalog {
                page = page.push(wrapped_label(refusal(why), palette.err));
            }
            match setup.token {
                None => page = page.push(token_form(state, palette)),
                Some(saved) => {
                    if !saved {
                        page = page.push(wrapped_label(word("not_saved"), palette.warn));
                    }
                    if state.loading {
                        page = page.push(wrapped_label(word("loading"), palette.fg_dim));
                    } else if state.result.is_none() {
                        page = page.push(order_form(state, palette));
                    }
                    match &setup.servers {
                        Some(Ok(list)) if !state.loading => page = page.push(servers(state, list, palette)),
                        // The same reason is not said twice.
                        Some(Err(why)) if !matches!(&setup.catalog, Some(Err(said)) if said == why) => {
                            page = page.push(wrapped_label(refusal(why), palette.err));
                        }
                        _ => {}
                    }
                    let forget = (!state.busy() && !matches!(state.removal, Some(Removal::Deleting { .. })))
                        .then_some(Message::ForgetToken);
                    page = page.push(text_button(&tr("Forget token…"), forget, Look::Normal, palette));
                }
            }
        }
    }
    scrollable(container(page).padding(LG).width(Length::Fill))
        .style(scroll::style(palette))
        .height(Length::Fill)
        .into()
}
