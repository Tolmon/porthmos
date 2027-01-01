use chrono::Local;
use iced::widget::{column, container, pick_list, row, scrollable, tooltip};
use iced::{Alignment, Color, Element, Length};
use porthmos_core::i18n;
use porthmos_core::i18n::label as tr;
use porthmos_core::{AuditActor, AuditOutcome, AuditRecord, AuditStatus};
use porthmos_ui::table::{column_header, table_row};

use super::button::{Look, hinted_if, text_button};
use super::text_fit::fit;
use super::{bold_label, hairline_across, label, wrapped_label};
use crate::app::{App, AuditSide, Message, audit_field as field};
use crate::theme::Palette;
use crate::view::spacing::{MD, SM, XS};

const ACTION_CELLS: usize = 40;
const TIME_WIDTH: f32 = 130.0;
const ACTOR_WIDTH: f32 = 70.0;
const CONNECTION_WIDTH: f32 = 180.0;
const CONNECTION_CELLS: usize = 24;
const ACTOR_FILTER_WIDTH: f32 = 120.0;
/// Wide enough for "any result" in Greek on one line.
const RESULT_FILTER_WIDTH: f32 = 200.0;
const SUMMARY_CELLS: usize = 100;
const OUTCOME_WIDTH: f32 = 96.0;
const DETAIL_INDENT: f32 = TIME_WIDTH + ACTOR_WIDTH + CONNECTION_WIDTH + 3.0 * SM;
const FILTER_WIDTH: f32 = 220.0;
/// Below this workspace width a row's parts stand under each other, so none is cut.
const COLUMNS_FROM: f32 = 720.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter(pub Option<String>);

impl std::fmt::Display for Filter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(name) => formatter.write_str(&fit(name, 28)),
            None => formatter.write_str(&i18n::text("gui.audit.all_connections")),
        }
    }
}

pub fn status_text(status: &AuditStatus) -> String {
    match status {
        AuditStatus::Intact { records } => i18n::plural("gui.audit.intact", *records as usize),
        AuditStatus::Recovered { faults, .. } => {
            let lines = faults.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
            i18n::text_with("gui.audit.recovered", &[("lines", &lines)])
        }
        AuditStatus::Broken { at_line, .. } => i18n::text_with("gui.audit.broken", &[("line", &at_line.to_string())]),
        AuditStatus::Unavailable => i18n::text("gui.audit.unavailable"),
    }
}

pub fn status_color(status: &AuditStatus, palette: &Palette) -> Color {
    match status {
        AuditStatus::Intact { .. } => palette.fg_muted,
        _ => palette.err,
    }
}

/// The action in words. One this version does not know keeps its id.
pub fn action_name(action: &str) -> String {
    i18n::text_or(&format!("gui.audit.action.{}", action.replace('.', "_")), action)
}

/// The values of `a=1 b=two words c=3`, when the summary has exactly these keys in this order.
fn values<'a, const N: usize>(summary: &'a str, keys: [&str; N]) -> Option<[&'a str; N]> {
    let mut found = [""; N];
    let mut rest = summary.strip_prefix(keys.first()?)?.strip_prefix('=')?;
    for (index, value) in found.iter_mut().enumerate() {
        match keys.get(index + 1) {
            Some(next) => (*value, rest) = rest.split_once(&format!(" {next}="))?,
            None => *value = rest,
        }
    }
    Some(found)
}

/// The summary in words where Porthmos wrote it as ids and `key=value`; commands and paths stay as they are.
pub fn summary_text(record: &AuditRecord) -> String {
    let summary = field(record, "summary");
    let action = record.action.as_str();
    let words = |key: &str, values: &[(&str, &str)]| i18n::text_with(&format!("gui.audit.summary.{key}"), values);
    let said = match action {
        "plan.approve" | "plan.apply" | "plan.health" | "plan.revert" => {
            values(summary, ["plan", "version", "blueprint"])
                .map(|[_, version, blueprint]| words("plan", &[("blueprint", blueprint), ("version", version)]))
        }
        "hetzner.create" => {
            values(summary, ["name", "type", "location", "image", "request"]).map(|[name, kind, location, image, _]| {
                words("server", &[("name", name), ("type", kind), ("location", location), ("image", image)])
            })
        }
        "hetzner.delete" => {
            values(summary, ["server", "name"]).map(|[id, name]| words("deleted_server", &[("name", name), ("id", id)]))
        }
        "ssh_ca.trust" => values(summary, ["account", "roles"])
            .map(|[account, roles]| words("trust", &[("account", account), ("roles", &roles.replace(',', ", "))])),
        "model_turn" => values(summary, ["provider", "model", "messages", "tools", "in", "out", "cached"])
            .map(|[provider, model, messages, tools, input, output, cached]| {
                let turn = [("provider", provider), ("model", model), ("messages", messages), ("tools", tools)];
                let used = [("input", input), ("output", output), ("cached", cached)];
                format!("{} \u{b7} {}", words("turn", &turn), words("tokens", &used))
            })
            .or_else(|| {
                values(summary, ["provider", "model", "messages", "tools"]).map(|[provider, model, messages, tools]| {
                    let turn = [("provider", provider), ("model", model), ("messages", messages), ("tools", tools)];
                    words("turn", &turn)
                })
            }),
        "result_review" => values(summary, ["tool", "bytes"])
            .map(|[tool, bytes]| words("review", &[("tool", &action_name(tool)), ("bytes", bytes)])),
        // The agent's calls start with the tool's id, which the Action column already names.
        _ if matches!(record.actor, AuditActor::Agent(_)) => summary
            .strip_prefix(action)
            .and_then(|rest| rest.strip_prefix(' '))
            .map(|rest| rest.strip_prefix("command: ").unwrap_or(rest).to_string()),
        _ => None,
    };
    said.unwrap_or_else(|| summary.to_string())
}

pub fn outcome_text(outcome: AuditOutcome) -> String {
    i18n::text(match outcome {
        AuditOutcome::Ok => "gui.audit.outcome.ok",
        AuditOutcome::Failed => "gui.audit.outcome.failed",
        AuditOutcome::Denied => "gui.audit.outcome.denied",
        AuditOutcome::Cancelled => "gui.audit.outcome.cancelled",
        AuditOutcome::Approved => "gui.audit.outcome.approved",
        AuditOutcome::Declined => "gui.audit.outcome.declined",
        AuditOutcome::Requested => "gui.audit.outcome.requested",
        _ => return "\u{2014}".to_string(),
    })
}

pub fn outcome_color(outcome: AuditOutcome, palette: &Palette) -> Color {
    match outcome {
        AuditOutcome::Ok => palette.ok,
        AuditOutcome::Failed | AuditOutcome::Denied => palette.err,
        _ => palette.fg_muted,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ResultFilter(Option<AuditOutcome>);

impl std::fmt::Display for ResultFilter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0.map_or_else(|| tr("Any result"), outcome_text))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Actor(Option<AuditSide>);

impl std::fmt::Display for Actor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&match self.0 {
            Some(AuditSide::You) => tr("You"),
            Some(AuditSide::Agent) => tr("Agent"),
            None => tr("Everyone"),
        })
    }
}

pub fn columns(record: &AuditRecord) -> [String; 4] {
    let when = record.time.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string();
    let who = match &record.actor {
        AuditActor::User => tr("You"),
        AuditActor::Agent(_) => tr("Agent"),
        // The log's own markers.
        _ => "Porthmos".to_string(),
    };
    let place = [field(record, "connection"), field(record, "environment")];
    let mut parts = place.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>();
    parts.dedup();
    let place = parts.join(" \u{b7} ");
    [when, who, place, action_name(&record.action)]
}

fn cell<'a>(text: String, width: Length, color: Color) -> Element<'a, Message> {
    let shown = label(text, color).wrapping(iced::widget::text::Wrapping::None);
    container(shown).width(width).clip(true).into()
}

fn head<'a>(palette: &Palette) -> Element<'a, Message> {
    let dim = palette.fg_dim;
    let titles = row![
        cell(tr("Time"), Length::Fixed(TIME_WIDTH), dim),
        cell(tr("Who"), Length::Fixed(ACTOR_WIDTH), dim),
        cell(tr("Connection"), Length::Fixed(CONNECTION_WIDTH), dim),
        cell(tr("Action"), Length::Fill, dim),
        cell(tr("Result"), Length::Fixed(OUTCOME_WIDTH), dim),
    ]
    .spacing(SM);
    column_header(titles, palette)
}

fn wrapped<'a>(content: impl Into<String>, color: Color) -> Element<'a, Message> {
    wrapped_label(content, color).wrapping(iced::widget::text::Wrapping::WordOrGlyph).into()
}

fn entry<'a>(record: &AuditRecord, narrow: bool, palette: &Palette) -> Element<'a, Message> {
    let [when, who, place, action] = columns(record);
    let full = summary_text(record);
    let short = fit(&full, SUMMARY_CELLS);
    let hint = (short != full).then_some(full);
    let summary = hinted_if(wrapped(short, palette.fg_dim), hint, tooltip::Position::Bottom, palette);
    let action = fit(&action, ACTION_CELLS);
    let result = outcome_text(record.outcome);
    let color = outcome_color(record.outcome, palette);
    if narrow {
        let first = row![container(wrapped(action, palette.fg_bright)).width(Length::Fill), label(result, color)];
        let parts = [when, who, fit(&place, SUMMARY_CELLS)];
        let about = parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
        let lines = column![first.spacing(SM), wrapped(about, palette.fg_muted), summary].spacing(XS);
        return container(lines).padding([XS, SM]).width(Length::Fill).into();
    }
    let line = row![
        cell(when, Length::Fixed(TIME_WIDTH), palette.fg_muted),
        cell(who, Length::Fixed(ACTOR_WIDTH), palette.fg),
        cell(fit(&place, CONNECTION_CELLS), Length::Fixed(CONNECTION_WIDTH), palette.fg),
        cell(action, Length::Fill, palette.fg_bright),
        cell(result, Length::Fixed(OUTCOME_WIDTH), color),
    ]
    .spacing(SM)
    .align_y(Alignment::Center);
    let indent = iced::Padding { left: DETAIL_INDENT + SM, bottom: XS, ..iced::Padding::ZERO };
    column![table_row(line, false, palette), container(summary).padding(indent).width(Length::Fill)].into()
}

pub fn controls(app: &App) -> Vec<Element<'_, Message>> {
    let palette = app.palette();
    let state = app.audit();
    let mut choices = vec![Filter(None)];
    choices.extend(state.connections().into_iter().map(|name| Filter(Some(name))));
    let filter = pick_list(choices, Some(Filter(state.connection.clone())), |chosen: Filter| {
        Message::AuditConnectionChosen(chosen.0)
    })
    .text_size(13.0)
    .width(Length::Fixed(FILTER_WIDTH))
    .style(crate::view::dropdown::style(palette))
    .menu_style(crate::view::dropdown::menu_style(palette));
    let actors = [None, Some(AuditSide::You), Some(AuditSide::Agent)].map(Actor);
    let actor = pick_list(actors, Some(Actor(state.actor)), |chosen: Actor| Message::AuditActorChosen(chosen.0))
        .text_size(13.0)
        .width(Length::Fixed(ACTOR_FILTER_WIDTH))
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette));
    let outcomes = [
        None,
        Some(AuditOutcome::Ok),
        Some(AuditOutcome::Failed),
        Some(AuditOutcome::Denied),
        Some(AuditOutcome::Declined),
        Some(AuditOutcome::Cancelled),
    ]
    .map(ResultFilter);
    let outcome = pick_list(outcomes, Some(ResultFilter(state.outcome)), |chosen: ResultFilter| {
        Message::AuditOutcomeChosen(chosen.0)
    })
    .text_size(13.0)
    .width(Length::Fixed(RESULT_FILTER_WIDTH))
    .style(crate::view::dropdown::style(palette))
    .menu_style(crate::view::dropdown::menu_style(palette));
    let copy = (state.shown().next().is_some()).then_some(Message::AuditCopyPressed);
    let refresh = (!state.loading).then_some(Message::AuditRefreshPressed);
    vec![
        filter.into(),
        actor.into(),
        outcome.into(),
        text_button(
            &if state.every_step { tr("Group steps") } else { tr("Show every step") },
            Some(Message::AuditFoldToggled),
            Look::Normal,
            palette,
        ),
        text_button(&tr("Copy"), copy, Look::Normal, palette),
        text_button(&tr("Refresh"), refresh, Look::Normal, palette),
    ]
}

pub fn view(app: &App) -> Element<'_, Message> {
    let palette = app.palette();
    let state = app.audit();
    let narrow = app.frame().workspace.width < COLUMNS_FROM;
    let mut list = column![].padding([0.0, MD]).width(Length::Fill);
    if state.records.is_empty() && state.loading {
        list = list.push(container(bold_label(tr("Loading\u{2026}"), palette.fg_dim)).padding(MD));
    }
    for record in state.shown() {
        list = list.push(entry(record, narrow, palette));
    }
    let list: Element<Message> = if state.records.is_empty() && !state.loading {
        super::empty_state(i18n::text("gui.audit.empty"), palette)
    } else {
        scrollable(list).height(Length::Fill).style(crate::view::scroll::style(palette)).into()
    };
    let titles = (!narrow && !state.records.is_empty()).then(|| head(palette));
    let list = column![].push(titles).push(list);
    match &state.status {
        Some(status) => {
            let note = wrapped_label(status_text(status), status_color(status, palette));
            column![container(note).padding(MD), hairline_across(palette), list].into()
        }
        None => list.into(),
    }
}

#[cfg(test)]
mod tests;
