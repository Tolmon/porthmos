use iced::widget::{column, container, row, scrollable, space, tooltip};
use iced::{Alignment, Color, Element, Length, alignment};
use porthmos_core::i18n;
use porthmos_core::i18n::label as tr;
use porthmos_feature_tunnels::{TunnelInfo, TunnelStatus};
use porthmos_ui::size;
use porthmos_ui::table::{column_header, table_row};

use super::Message;
use super::state::{TunnelsState, rate_text, row_path_text, total_text, via_text};
use crate::icons::Icon;
use crate::theme::Palette;
use crate::view::button::{command_button, compact_button, hinted, hinted_if, icon_button};
use crate::view::file_list::CELL_WIDTH;
use crate::view::text_fit::fit;
use crate::view::{bold_label, dot, label, scroll, wrapped_label};
use porthmos_ui::spacing::{MD, SM, XS};

const STATE_WIDTH: f32 = 104.0;
const NAME_WIDTH: f32 = 120.0;
const CONNECTION_WIDTH: f32 = 128.0;
const TYPE_WIDTH: f32 = 48.0;
const ACTIONS_WIDTH: f32 = 176.0;
const ACTION_ICON: f32 = 14.0;
const NAME_CELLS: usize = 18;
const CONNECTION_CELLS: usize = 20;
const MIN_PATH_CELLS: usize = 8;
/// Below this width the connection joins the route and the type column goes.
const COLUMNS_FROM: f32 = 760.0;
const STATE_CELLS: usize = 12;
const TRAFFIC_WIDTH: f32 = 230.0;
const TRAFFIC_FROM: f32 = 1200.0;

pub fn start_enabled(status: &TunnelStatus) -> bool {
    matches!(status, TunnelStatus::Stopped | TunnelStatus::Lost | TunnelStatus::Failed(_))
}

pub fn stoppable(status: &TunnelStatus) -> bool {
    matches!(status, TunnelStatus::Running { .. } | TunnelStatus::Starting)
}

pub fn status_glyph(status: &TunnelStatus) -> &'static str {
    match status {
        TunnelStatus::Running { .. } => "●",
        TunnelStatus::Starting => "◐",
        TunnelStatus::Failed(_) => "!",
        TunnelStatus::Stopped | TunnelStatus::Offline | TunnelStatus::Lost => "○",
    }
}

pub fn status_color(status: &TunnelStatus, palette: &Palette) -> Color {
    match status {
        TunnelStatus::Running { .. } => palette.ok,
        TunnelStatus::Starting => palette.paused,
        TunnelStatus::Failed(_) => palette.err,
        TunnelStatus::Stopped | TunnelStatus::Offline | TunnelStatus::Lost => palette.fg_dim,
    }
}

pub fn status_text(status: &TunnelStatus) -> String {
    match status {
        TunnelStatus::Stopped => tr("stopped"),
        TunnelStatus::Offline => tr("offline"),
        TunnelStatus::Starting => tr("Starting\u{2026}"),
        TunnelStatus::Running { .. } => tr("running"),
        TunnelStatus::Failed(message) => message.to_string(),
        TunnelStatus::Lost => tr("connection lost"),
    }
}

pub fn counts_text(info: &TunnelInfo) -> String {
    i18n::text_with(
        "gui.tunnels.counts",
        &[
            ("connections", &info.stats.connections.to_string()),
            ("errors", &info.stats.errors.to_string()),
            ("refused", &info.stats.refused.to_string()),
        ],
    )
}

pub fn traffic_text(up: u64, down: u64, info: &TunnelInfo) -> String {
    i18n::text_with(
        "gui.tunnels.traffic",
        &[
            ("up", &rate_text(up)),
            ("down", &rate_text(down)),
            ("total_up", &total_text(info.stats.bytes_up)),
            ("total_down", &total_text(info.stats.bytes_down)),
        ],
    )
}

fn actions<'a>(info: &TunnelInfo, palette: &Palette) -> Element<'a, Message> {
    let key = info.spec.key();
    let toggle = if stoppable(&info.status) {
        compact_button(&tr("Stop"), Some(Message::Stop(key.clone())), palette)
    } else {
        let press = start_enabled(&info.status).then(|| Message::Start(key.clone()));
        compact_button(&tr("Start"), press, palette)
    };
    let running = matches!(info.status, TunnelStatus::Running { .. });
    let action = |icon: Icon, hint: String, press: Option<Message>| {
        let button = icon_button(icon, ACTION_ICON, size::CONTROL_SMALL, false, press, palette);
        hinted(button, hint, tooltip::Position::Top, palette)
    };
    let restart = action(Icon::Refresh, tr("Restart"), running.then(|| Message::Restart(key.clone())));
    let edit = action(Icon::Rename, tr("Edit"), Some(Message::FormRequested(Some(key.clone()))));
    let delete = action(Icon::Delete, tr("Delete"), Some(Message::DeleteRequested(key)));
    row![toggle, restart, edit, delete].spacing(XS).align_y(Alignment::Center).into()
}

pub fn shows_traffic(width: f32) -> bool {
    width >= TRAFFIC_FROM
}

pub fn shows_columns(width: f32) -> bool {
    width >= COLUMNS_FROM
}

/// How many characters of the route fit beside the fixed columns of a list this wide.
pub fn path_cells(width: f32) -> usize {
    let mut fixed = STATE_WIDTH + NAME_WIDTH + ACTIONS_WIDTH + 2.0 * MD + 2.0 * MD;
    if shows_columns(width) {
        fixed += CONNECTION_WIDTH + TYPE_WIDTH + 2.0 * SM;
    }
    if shows_traffic(width) {
        fixed += TRAFFIC_WIDTH + SM;
    }
    (((width - fixed) / CELL_WIDTH).max(0.0) as usize).max(MIN_PATH_CELLS)
}

pub fn connection_text(connection: &str, hops: &[String]) -> String {
    if hops.is_empty() { connection.to_string() } else { via_text(connection, hops) }
}

fn cell<'a>(content: impl Into<Element<'a, Message>>, width: impl Into<Length>) -> Element<'a, Message> {
    container(content).width(width).clip(true).into()
}

fn split<'a>(
    cells: iced::widget::Row<'a, Message>, traffic: Option<Element<'a, Message>>, actions: Element<'a, Message>,
) -> iced::widget::Row<'a, Message> {
    let mut line = row![container(cells.spacing(SM).align_y(Alignment::Center)).width(Length::Fill).clip(true)]
        .spacing(SM)
        .align_y(Alignment::Center);
    if let Some(traffic) = traffic {
        line = line.push(container(traffic).width(TRAFFIC_WIDTH).align_x(alignment::Horizontal::Right).clip(true));
    }
    line.push(cell(actions, ACTIONS_WIDTH))
}

fn head<'a>(width: f32, palette: &Palette) -> Element<'a, Message> {
    let title = |text: String| label(text, palette.fg_dim);
    let mut cells = row![cell(title(tr("Status")), STATE_WIDTH), cell(title(tr("Name")), NAME_WIDTH)];
    if shows_columns(width) {
        cells = cells.push(cell(title(tr("Connection")), CONNECTION_WIDTH)).push(cell(title(tr("Type")), TYPE_WIDTH));
    }
    let cells = cells.push(cell(title(tr("Route")), Length::Fill));
    let traffic = shows_traffic(width).then(|| title(tr("Traffic")).into());
    column_header(split(cells, traffic, space().into()), palette)
}

fn tunnel_row<'a>(
    tunnels: &'a TunnelsState, info: &'a TunnelInfo, width: f32, palette: &Palette,
) -> Element<'a, Message> {
    let key = info.spec.key();
    let (up, down) = tunnels.rate(&key);
    let flow = traffic_text(up, down, info);
    let state = status_text(&info.status);
    let state_color = if matches!(info.status, TunnelStatus::Failed(_)) { palette.err } else { palette.fg_muted };
    let status = row![
        dot(status_glyph(&info.status), status_color(&info.status, palette)),
        label(fit(&state, STATE_CELLS), state_color),
    ]
    .spacing(SM)
    .align_y(Alignment::Center);
    let status = hinted(
        cell(status, STATE_WIDTH),
        format!("{state}\n{}\n{flow}", counts_text(info)),
        tooltip::Position::Top,
        palette,
    );
    let hops = tunnels.jumps.get(&info.spec.connection).map_or(&[][..], Vec::as_slice);
    let full = connection_text(&info.spec.connection, hops);
    let short = fit(&full, CONNECTION_CELLS);
    let hint = (short != full).then(|| full.clone());
    let mut cells = row![status, cell(bold_label(fit(&info.spec.name, NAME_CELLS), palette.fg_bright), NAME_WIDTH)];
    let mut route = row_path_text(info);
    if shows_columns(width) {
        let connection = cell(label(short, palette.fg_dim), CONNECTION_WIDTH);
        cells = cells
            .push(hinted_if(connection, hint, tooltip::Position::Top, palette))
            .push(cell(label(info.spec.kind.label(), palette.fg_muted), TYPE_WIDTH));
    } else {
        route = format!("{full} \u{b7} {route}");
    }
    let shown = fit(&route, path_cells(width));
    let route_hint = (shown != route).then_some(route);
    let route = cell(label(shown, palette.fg), Length::Fill);
    let cells = cells.push(hinted_if(route, route_hint, tooltip::Position::Top, palette));
    let traffic = shows_traffic(width).then(|| label(flow, palette.fg_muted).into());
    table_row(split(cells, traffic, actions(info, palette)), false, palette).into()
}

pub fn summary(state: &TunnelsState) -> Option<String> {
    let total = state.rows.len();
    let running = state.running_count().to_string();
    (total > 0).then(|| i18n::text_with("gui.tunnels.summary", &[("running", &running), ("total", &total.to_string())]))
}

pub fn controls<'a>(palette: &Palette) -> Vec<Element<'a, Message>> {
    let press = Some(Message::FormRequested(None));
    vec![command_button(Icon::Add, &tr("New tunnel\u{2026}"), press, palette)]
}

pub fn view<'a>(state: &'a TunnelsState, width: f32, palette: &Palette) -> Element<'a, Message> {
    let rows = &state.rows;
    let body: Element<Message> = if rows.is_empty() {
        container(wrapped_label(i18n::text("gui.tunnels.empty"), palette.fg_dim).center())
            .padding([0.0, MD])
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
    } else {
        let mut list = column![];
        for info in rows {
            list = list.push(tunnel_row(state, info, width, palette));
        }
        let list = scrollable(container(list).padding([0.0, MD]))
            .style(scroll::style(palette))
            .width(Length::Fill)
            .height(Length::Fill);
        column![head(width, palette), list].into()
    };
    body
}

#[cfg(test)]
mod tests;
