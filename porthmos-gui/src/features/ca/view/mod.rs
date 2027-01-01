//! The certificate authority's page and dialog bodies.

use std::time::SystemTime;

use iced::widget::{column, pick_list, row, scrollable, text, text_input};
use iced::{Element, Length, alignment};
use porthmos_core::i18n::label as tr;
use porthmos_core::{Passphrase, i18n};
use porthmos_feature_ca::{CaState, IssuedCertificate, Revocation};
use porthmos_ui::SANS;
use porthmos_ui::spacing::{LG, MD, SM};

use super::Message;
use super::form::{Change, Draft, Kind};
use crate::theme::Palette;
use crate::view::button::{Look, compact_button, text_button};
use crate::view::{label, scroll, wrapped_label};

const LABEL_WIDTH: f32 = 140.0;

/// How long the certificate still works, `None` once it has expired.
pub fn time_left(certificate: &IssuedCertificate, now: SystemTime) -> Option<String> {
    let seconds = certificate.expires.duration_since(now).ok()?.as_secs();
    Some(i18n::text_with(
        "gui.ca.time_left",
        &[("hours", &(seconds / 3600).to_string()), ("minutes", &(seconds % 3600 / 60).to_string())],
    ))
}

pub fn controls<'a>(state: &CaState, palette: &Palette) -> Vec<Element<'a, Message>> {
    let button = |title: String, kind: Kind, look: Look| {
        let press = (!state.busy).then_some(Message::Open(kind));
        text_button(&title, press, look, palette)
    };
    if state.public_key.is_none() {
        // The empty page's own button is the one Primary.
        return vec![button(tr("Create certificate authority\u{2026}"), Kind::Create, Look::Normal)];
    }
    vec![
        button(tr("Issue certificate\u{2026}"), Kind::Issue, Look::Primary),
        button(tr("Trust on a server\u{2026}"), Kind::Trust, Look::Normal),
        button(tr("Revoke\u{2026}"), Kind::Revoke, Look::Normal),
    ]
}

fn line<'a>(name: String, body: Element<'a, Message>, palette: &Palette) -> Element<'a, Message> {
    row![wrapped_label(name, palette.fg_dim).width(Length::Fixed(LABEL_WIDTH)), body]
        .spacing(SM)
        .align_y(alignment::Vertical::Center)
        .into()
}

fn copyable<'a>(name: String, value: &str, palette: &Palette) -> Element<'a, Message> {
    let body = row![
        // Keys are long words: break them anywhere rather than run under the button.
        wrapped_label(value.to_string(), palette.fg).wrapping(text::Wrapping::WordOrGlyph),
        compact_button(&tr("Copy"), Some(Message::Copy(value.to_string())), palette),
    ]
    .spacing(SM)
    .align_y(alignment::Vertical::Center);
    line(name, body.into(), palette)
}

pub fn body<'a>(state: &CaState, palette: &Palette) -> Element<'a, Message> {
    let mut page = column![].spacing(MD).padding(LG);
    if state.busy {
        page = page.push(label(i18n::text("gui.ca.working"), palette.accent));
    }
    if let Some(problem) = &state.problem {
        page = page.push(wrapped_label(printable(problem), palette.err));
    }
    let Some(public_key) = &state.public_key else {
        let title = tr("Create certificate authority\u{2026}");
        let create = text_button(&title, (!state.busy).then_some(Message::Open(Kind::Create)), Look::Primary, palette);
        let page = page.push(wrapped_label(i18n::text("gui.ca.none"), palette.fg_dim)).push(create);
        return scrollable(page).style(scroll::style(palette)).into();
    };
    page = page.push(copyable(tr("CA public key"), public_key.trim(), palette));
    if !state.revoked.is_empty() {
        let names = state.revoked.join(", ");
        page = page.push(line(tr("Revoked"), wrapped_label(names, palette.fg).into(), palette));
    }
    if let Some(revocation) = &state.revocation {
        page = page.push(revoked_on(revocation, palette));
    }
    if let Some(handed) = &state.handed {
        let note = i18n::text_with("gui.ca.handed", &[("user", &handed.user)]);
        page = page.push(wrapped_label(note, palette.fg_dim)).push(copyable(
            tr("Their certificate"),
            &handed.certificate,
            palette,
        ));
    }
    page = match &state.certificate {
        Some(certificate) => {
            let (left, color) = match time_left(certificate, SystemTime::now()) {
                Some(left) => (left, palette.fg),
                None => (i18n::text("gui.ca.expired"), palette.err),
            };
            let what = i18n::text_with(
                "gui.ca.certificate",
                &[("serial", &certificate.serial.to_string()), ("roles", &certificate.roles.join(", "))],
            );
            page.push(line(tr("Certificate"), wrapped_label(format!("{what} \u{b7} {left}"), color).into(), palette))
                .push(wrapped_label(i18n::text("gui.ca.how_to_use"), palette.fg_dim))
                .push(copyable(tr("Identity file"), &state.identity_file, palette))
                .push(copyable(tr("Certificate file"), &state.certificate_file, palette))
                .push(text_button(
                    &tr("Use for connection\u{2026}"),
                    (!state.busy).then_some(Message::Open(Kind::Use)),
                    Look::Normal,
                    palette,
                ))
        }
        None => page.push(wrapped_label(i18n::text("gui.ca.no_certificate"), palette.fg_dim)),
    };
    scrollable(page).style(scroll::style(palette)).width(Length::Fill).into()
}

/// Every server a revocation was sent to, each with whether it arrived.
fn revoked_on<'a>(revocation: &Revocation, palette: &Palette) -> Element<'a, Message> {
    let title = i18n::text_with("gui.ca.revocation", &[("name", &revocation.who)]);
    let mut list = column![wrapped_label(title, palette.fg_bright)].spacing(SM);
    if revocation.servers.is_empty() {
        list = list.push(wrapped_label(i18n::text("gui.ca.no_servers"), palette.err));
    }
    for server in &revocation.servers {
        let (mark, said, color) = match &server.problem {
            None => ("\u{2713}", i18n::text("gui.ca.reached"), palette.ok),
            Some(why) => ("!", i18n::text_with("gui.ca.not_reached", &[("why", &printable(why))]), palette.err),
        };
        let text = format!("{mark} {} \u{b7} {said}", server.server);
        list = list.push(wrapped_label(text, color));
        for done in &server.done {
            list = list.push(wrapped_label(printable(done), palette.fg_dim));
        }
        if let Some(why) = &server.unfinished {
            let text = i18n::text_with("gui.ca.unfinished", &[("why", &printable(why))]);
            list = list.push(wrapped_label(text, palette.err));
        }
    }
    list.push(wrapped_label(i18n::text("gui.ca.revocation_note"), palette.fg_dim)).into()
}

/// The server's words: control characters must not reach the screen.
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || *c == '\n').collect()
}

fn input<'a>(value: &str, change: fn(String) -> Change, palette: &Palette) -> text_input::TextInput<'a, Message> {
    text_input("", value)
        .style(crate::view::input::style(palette))
        .on_input(move |typed| Message::Draft(change(typed)))
        .on_submit(Message::Submit)
        .size(porthmos_ui::text::BODY)
        .font(SANS)
}

fn secret<'a>(
    value: &Passphrase, change: fn(String) -> Change, palette: &Palette,
) -> text_input::TextInput<'a, Message> {
    input(value.as_str(), change, palette).secure(true)
}

pub fn dialog<'a>(draft: &Draft, palette: &Palette) -> Element<'a, Message> {
    let mut form = column![].spacing(SM);
    let passphrase = secret(&draft.passphrase, |typed| Change::Passphrase(Passphrase::new(typed)), palette)
        .id(crate::app::App::dialog_input_id());
    let connections = || {
        pick_list(draft.connections.clone(), Some(draft.connection.clone()), |chosen| {
            Message::Draft(Change::Connection(chosen))
        })
        .text_size(porthmos_ui::text::BODY)
        .padding([SM, SM])
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .width(Length::Fill)
    };
    match draft.kind {
        Kind::Use => {
            form = form.push(line(tr("Connection"), connections().into(), palette));
        }
        Kind::Create => {
            form = form.push(wrapped_label(i18n::text("gui.ca.create_note"), palette.fg)).push(line(
                tr("Passphrase"),
                passphrase.into(),
                palette,
            ));
            let again = secret(&draft.again, |typed| Change::Again(Passphrase::new(typed)), palette);
            form = form.push(line(tr("Passphrase again"), again.into(), palette));
        }
        Kind::Issue => {
            let public_key = input(&draft.public_key, Change::PublicKey, palette);
            form = form
                .push(wrapped_label(i18n::text("gui.ca.issue_note"), palette.fg))
                .push(line(tr("Public key"), public_key.into(), palette))
                .push(line(tr("User"), input(&draft.user, Change::User, palette).into(), palette))
                .push(line(tr("Device"), input(&draft.device, Change::Device, palette).into(), palette))
                .push(line(tr("Passphrase"), passphrase.into(), palette))
                .push(line(tr("Roles"), input(&draft.roles, Change::Roles, palette).into(), palette))
                .push(line(tr("Hours"), input(&draft.hours, Change::Hours, palette).into(), palette));
        }
        Kind::Revoke => {
            let servers = match draft.servers.as_slice() {
                [] => i18n::text("gui.ca.no_servers"),
                servers => i18n::text_with("gui.ca.revoke_to", &[("servers", &servers.join(", "))]),
            };
            form = form
                .push(wrapped_label(i18n::text("gui.ca.revoke_note"), palette.fg))
                .push(wrapped_label(servers, palette.fg))
                .push(line(tr("User"), input(&draft.user, Change::User, palette).into(), palette))
                .push(line(tr("Device"), input(&draft.device, Change::Device, palette).into(), palette))
                .push(line(tr("Passphrase"), passphrase.into(), palette));
        }
        Kind::Trust => {
            let recovery = input(&draft.recovery_key, Change::RecoveryKey, palette);
            form = form
                .push(wrapped_label(i18n::text("gui.ca.trust_note"), palette.fg))
                .push(line(tr("Connection"), connections().into(), palette))
                .push(line(tr("Account"), input(&draft.account, Change::Account, palette).into(), palette))
                .push(line(tr("Users"), input(&draft.users, Change::Users, palette).into(), palette))
                .push(line(tr("Recovery public key"), recovery.into(), palette))
                .push(line(tr("Passphrase"), passphrase.into(), palette));
        }
    }
    if let Some(error) = &draft.error {
        form = form.push(wrapped_label(error.clone(), palette.err));
    }
    form.into()
}

#[cfg(test)]
mod tests;
