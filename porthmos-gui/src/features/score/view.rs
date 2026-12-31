//! The score page: the server, the score with what it covers, and each area with its findings and fix plans.

use iced::widget::{Column, column, container, pick_list, row, scrollable};
use iced::{Element, Length, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_feature_score::{
    Area, AreaReport, Finding, Job, Problem, Reason, Refusal, Report, Schedule, Severity, State, Tool,
};
use porthmos_ui::spacing::{LG, MD, SM, XS};

use super::{Message, Score};
use crate::theme::Palette;
use crate::view::button::{Look, text_button};
use crate::view::text_fit::fit;
use crate::view::{bold_label, empty_state_with, filled, label, scroll, wrapped_label};

/// The most certificate paths or algorithms listed under one finding, and the widest each may be.
const ITEMS: usize = 20;
const ITEM_CELLS: usize = 120;

fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.score.{key}"), values)
}

fn word(key: &str) -> String {
    words(key, &[])
}

pub fn headline(report: &Report) -> String {
    match report.score() {
        Some(score) => words("value", &[("score", &score.to_string())]),
        None => word("no_value"),
    }
}

pub fn summary(score: &Score) -> Option<String> {
    let report = score.current()?.result.as_ref().ok()?;
    let score = report.score()?.to_string();
    // The header must not show the number without saying how much it covers.
    Some(words("summary", &[("score", &score), ("n", &report.checked().to_string())]))
}

pub fn controls<'a>(score: &Score, palette: &Palette) -> Vec<Element<'a, Message>> {
    if score.connections.is_empty() {
        return Vec::new();
    }
    let refresh = (!score.waiting()).then_some(Message::Refresh);
    vec![text_button(&tr("Refresh"), refresh, Look::Primary, palette)]
}

fn refusal(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::NotConnected => "not_connected",
        Refusal::NotLinux => "not_linux",
        Refusal::Unreadable => "unreadable",
    }
}

fn area_key(area: Area) -> &'static str {
    match area {
        Area::Ports => "ports",
        Area::Ssh => "ssh",
        Area::Certificates => "certificates",
        Area::Backups => "backups",
    }
}

pub fn reason_key(reason: Reason) -> &'static str {
    match reason {
        Reason::Unreadable => "why_unreadable",
        Reason::Sockets => "why_sockets",
        Reason::SshNeedsRoot => "why_ssh_needs_root",
        Reason::NoOpenssl => "why_no_openssl",
        Reason::CertificatesUnreadable => "why_certificates_unreadable",
        Reason::NoCertificates => "why_no_certificates",
        Reason::BackupsNeedRoot => "why_backups_need_root",
        Reason::BackupsUnreadable => "why_backups_unreadable",
    }
}

/// Never "no problem" for an area that was not read in full.
pub fn verdict(area: &AreaReport) -> Vec<String> {
    let mut lines = match area.state {
        // A job found is not "no problem": nothing shows that it works.
        State::Checked if area.area == Area::Backups => Vec::new(),
        State::Checked if area.findings.is_empty() => vec![word("no_problem")],
        State::Checked => Vec::new(),
        State::Partial(reason) => vec![word("partial"), word(reason_key(reason))],
        State::Unknown(reason) => vec![word(reason_key(reason))],
    };
    if !area.jobs.is_empty() {
        lines.extend(area.jobs.iter().map(job));
        lines.push(word("jobs_unproven"));
    }
    lines
}

fn job(job: &Job) -> String {
    let tool = match job.tool {
        Tool::Restic => "restic",
        Tool::Borg => "borg",
        Tool::Borgmatic => "borgmatic",
        Tool::Resticprofile => "resticprofile",
        Tool::Autorestic => "autorestic",
        Tool::Emborg => "emborg",
    };
    let schedule = word(match job.schedule {
        Schedule::SystemTimer => "system_timer",
        Schedule::UserTimer => "user_timer",
        Schedule::SystemCron => "system_cron",
        Schedule::UserCron => "user_cron",
    });
    words("job", &[("tool", tool), ("schedule", &schedule)])
}

fn severity(severity: Severity) -> &'static str {
    match severity {
        Severity::Low => "low",
        Severity::Medium => "medium",
        Severity::High => "high",
        Severity::Critical => "critical",
    }
}

fn listed(head: String, items: &[String]) -> String {
    let mut text = head;
    for item in items.iter().take(ITEMS) {
        text.push('\n');
        text.push_str(&fit(item, ITEM_CELLS));
    }
    if items.len() > ITEMS {
        text.push('\n');
        text.push_str(&words("more", &[("n", &(items.len() - ITEMS).to_string())]));
    }
    text
}

fn problem(problem: &Problem) -> String {
    match problem {
        Problem::Port { port, service, udp } => {
            let protocol = if *udp { "udp" } else { "tcp" };
            words("port", &[("service", service), ("port", &port.to_string()), ("protocol", protocol)])
        }
        Problem::RootLogin => word("root_login"),
        Problem::PasswordLogin => word("password_login"),
        Problem::EmptyPasswords => word("empty_passwords"),
        Problem::KeyboardPassword => word("keyboard_password"),
        Problem::ManyAuthTries(tries) => words("auth_tries", &[("n", &tries.to_string())]),
        Problem::WeakAlgorithms(names) => words("weak_algorithms", &[("names", &fit(&names.join(", "), ITEM_CELLS))]),
        Problem::Expired(paths) => listed(word("expired"), paths),
        Problem::Expiring(paths) => listed(word("expiring"), paths),
        Problem::NoBackupJob => word("no_backup_job"),
    }
}

/// The line to put in sshd's configuration; `None` for a problem that is not one of sshd's.
pub fn setting(problem: &Problem) -> Option<String> {
    Some(match problem {
        Problem::RootLogin => "PermitRootLogin prohibit-password".into(),
        Problem::PasswordLogin => "PasswordAuthentication no\nKbdInteractiveAuthentication no".into(),
        Problem::EmptyPasswords => "PermitEmptyPasswords no".into(),
        Problem::KeyboardPassword => "KbdInteractiveAuthentication no".into(),
        Problem::ManyAuthTries(_) => "MaxAuthTries 6".into(),
        // A leading `-` takes names away from sshd's default list.
        Problem::WeakAlgorithms(_) => "Ciphers -*-cbc\nMACs -hmac-md5*\nKexAlgorithms -diffie-hellman-*-sha1".into(),
        Problem::Port { .. } | Problem::Expired(_) | Problem::Expiring(_) | Problem::NoBackupJob => return None,
    })
}

pub fn plan(problem: &Problem) -> String {
    match (problem, setting(problem)) {
        (_, Some(setting)) => words("plan_ssh", &[("setting", &setting)]),
        (Problem::Port { .. }, None) => word("plan_port"),
        (Problem::NoBackupJob, None) => word("plan_backups"),
        _ => word("plan_certificate"),
    }
}

fn finding<'a>(one: &Finding, palette: &Palette) -> Element<'a, Message> {
    let color = if one.severity >= Severity::High { palette.err } else { palette.warn };
    let values = [
        ("severity", word(severity(one.severity))),
        ("text", problem(&one.problem)),
        ("points", format!("\u{2212}{}", one.severity.points())),
    ];
    let values: Vec<(&str, &str)> = values.iter().map(|(key, value)| (*key, value.as_str())).collect();
    column![
        wrapped_label(format!("\u{25b2} {}", words("finding", &values)), color),
        label(word("fix"), palette.fg_dim),
        wrapped_label(plan(&one.problem), palette.fg),
    ]
    .spacing(XS)
    .into()
}

fn area<'a>(report: &AreaReport, palette: &Palette) -> Element<'a, Message> {
    let key = area_key(report.area);
    let mut part = column![bold_label(word(key), palette.fg_bright)].spacing(SM);
    for line in verdict(report) {
        part = part.push(wrapped_label(line, palette.fg));
    }
    for one in &report.findings {
        part = part.push(finding(one, palette));
    }
    match report.area {
        Area::Ssh if !report.findings.is_empty() => {
            part = part.push(wrapped_label(word("fresh_server"), palette.fg_dim));
        }
        Area::Certificates if report.read > 0 => {
            let read = words("certificates_read", &[("n", &report.read.to_string())]);
            part = part.push(wrapped_label(read, palette.fg_dim));
        }
        _ => {}
    }
    part = part.push(wrapped_label(word(&format!("{key}_scope")), palette.fg_dim));
    let rule = container(iced::widget::space()).width(Length::Fill).height(1.0).style(filled(palette.line));
    part.push(rule).into()
}

fn report<'a>(mut page: Column<'a, Message>, report: &Report, palette: &Palette) -> Column<'a, Message> {
    page = page.push(
        column![
            bold_label(headline(report), palette.fg_bright),
            wrapped_label(words("coverage", &[("n", &report.checked().to_string())]), palette.fg_dim),
        ]
        .spacing(XS),
    );
    for one in &report.areas {
        page = page.push(area(one, palette));
    }
    page
}

pub fn body<'a>(score: &'a Score, palette: &'a Palette) -> Element<'a, Message> {
    if score.connections.is_empty() {
        return empty_state_with(word("connect_first"), tr("Show connections"), Message::Connections, palette);
    }
    let servers = pick_list(score.connections.clone(), score.connection.clone(), Message::Connection)
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY);
    let mut page = column![
        wrapped_label(word("intro"), palette.fg),
        row![label(word("server"), palette.fg_dim), servers].spacing(SM).align_y(alignment::Vertical::Center),
    ]
    .spacing(MD);
    match score.current().map(|scored| &scored.result) {
        None if score.waiting() => page = page.push(wrapped_label(word("loading"), palette.fg_dim)),
        None => page = page.push(wrapped_label(word("not_checked_yet"), palette.fg_dim)),
        Some(Err(reason)) => page = page.push(wrapped_label(word(refusal(*reason)), palette.err)),
        Some(Ok(found)) => page = report(page, found, palette),
    }
    scrollable(container(page).padding(LG).width(Length::Fill))
        .style(scroll::style(palette))
        .height(Length::Fill)
        .into()
}
