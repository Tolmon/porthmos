pub mod agent;
pub mod audit;
pub mod button;
pub mod checkbox;
pub mod connection_form;
pub mod connections;
pub mod containers;
mod context_menu;
pub mod docker;
mod drag_overlay;
pub mod drawer;
pub mod dropdown;
pub mod environment;
pub mod file_list;
pub mod format;
mod header;
pub mod health;
pub mod history;
mod import_review;
mod import_source;
pub mod input;
pub mod keys;
pub mod lock;
pub mod logs;
mod modal;
pub mod palette;
mod path_bar;
pub mod ports;
pub mod preview;
pub mod rail;
pub mod scroll;
pub mod search;
pub mod server_header;
pub mod services;
pub mod settings;
pub mod side;
pub mod snippets;
pub mod status;
pub mod sync;
pub mod terminal_grid;
pub mod toolbar;
pub mod tools;
pub mod top_bar;
mod transfer_queue;

use porthmos_ui::SANS_SEMIBOLD;
use porthmos_ui::state::{self, State};
pub use porthmos_ui::text::body as label;
use porthmos_ui::text::small;
use porthmos_ui::{elevation, spacing};
pub use porthmos_ui::{radius, text_fit};

use iced::widget::text::Wrapping;
use iced::widget::{column, container, mouse_area, opaque, responsive, row, space, stack};
use iced::{Background, Color, Element, Length};
use porthmos_core::i18n;
use porthmos_core::i18n::label as tr;

use crate::app::{App, Message, PanelSide, Resize, offer_label};
use crate::geometry::{DRAWER_HANDLE, GAP, HAIRLINE, TOOLBAR_HEIGHT};
use crate::icons::Icon;
use crate::panel::Panel;
use crate::shortcuts::Action;
use crate::theme::Palette;
use crate::workspace::{HealthSection, Workspace};
use spacing::{LG, MD, SM, XS};

#[cfg(test)]
pub fn modal_overlay(app: &App) -> Option<Element<'_, Message>> {
    modal::overlay(app)
}

pub fn wrapped_label<'a>(content: impl Into<String>, color: Color) -> iced::widget::Text<'a> {
    // A word wider than its column (a path, a Greek compound) breaks instead of running out.
    label(content, color).wrapping(Wrapping::WordOrGlyph).width(Length::Fill)
}

pub fn bold_label<'a>(content: impl Into<String>, color: Color) -> iced::widget::Text<'a> {
    label(content, color).font(SANS_SEMIBOLD)
}

pub fn dot<'a, M: 'a>(glyph: &'static str, color: Color) -> Element<'a, M> {
    match glyph {
        "\u{25cf}" => porthmos_ui::status::status_mark(color, true),
        "\u{25cb}" => porthmos_ui::status::status_mark(color, false),
        other => label(other, color).into(),
    }
}

pub fn page_title<'a>(title: String, palette: &Palette) -> Element<'a, Message> {
    porthmos_ui::text::title(title, palette.fg_bright).wrapping(Wrapping::Word).into()
}

pub fn filled<'a>(color: Color) -> impl Fn(&iced::Theme) -> container::Style + 'a {
    move |_| container::Style { background: Some(Background::Color(color)), ..container::Style::default() }
}

pub fn floating<'a>(palette: &Palette) -> impl Fn(&iced::Theme) -> container::Style + 'a {
    let style = elevation::floating(elevation::Level::Elevated, radius::FLOATING, palette);
    move |_| style
}

pub const SCRIM_ALPHA: f32 = 0.6;

pub fn scrim_color(palette: &Palette) -> Color {
    palette.bg.scale_alpha(SCRIM_ALPHA)
}

pub fn scrim<'a>(palette: &Palette) -> container::Container<'a, Message> {
    container(space()).width(Length::Fill).height(Length::Fill).style(filled(scrim_color(palette)))
}

pub fn hairline_across<'a>(palette: &Palette) -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(Length::Fixed(1.0)).style(filled(palette.line)).into()
}

pub fn hairline_down<'a>(palette: &Palette) -> Element<'a, Message> {
    container(space()).width(Length::Fixed(1.0)).height(Length::Fill).style(filled(palette.line)).into()
}

pub fn blank(app: &App) -> Element<'_, Message> {
    container(space()).width(Length::Fill).height(Length::Fill).style(filled(app.palette().bg)).into()
}

pub fn panel_frame<'a>(palette: &Palette) -> impl Fn(&iced::Theme) -> container::Style + 'a {
    let border = iced::Border { color: palette.line, width: HAIRLINE, radius: 0.0.into() };
    let ground = palette.bg;
    move |_| container::Style { background: Some(Background::Color(ground)), border, ..container::Style::default() }
}

fn files(app: &App) -> Element<'_, Message> {
    let palette = app.palette();
    if let Some(side) = app.shown_side() {
        return column![toolbar::bar(app), hairline_across(palette), panel(app, side)].into();
    }
    let panels = row![
        container(panel(app, PanelSide::Local)).width(Length::FillPortion(1)).height(Length::Fill),
        hairline_down(palette),
        container(panel(app, PanelSide::Remote)).width(Length::FillPortion(1)).height(Length::Fill),
    ]
    .height(Length::Fill);
    column![toolbar::bar(app), hairline_across(palette), panels].into()
}

const RESOURCE_TITLE: f32 = 22.0;
const RESOURCE_ICON: f32 = 28.0;

/// Where the page sits: the menu entry it belongs to (a link when the page is below it) and, on a server, the server.
fn crumbs<'a>(app: &App, title: String) -> Element<'a, Message> {
    let palette = app.palette();
    let link = |text: String, action: Action| -> Element<'a, Message> {
        iced::widget::button(small(text, palette.accent))
            .padding(0)
            .style(button::flat(palette, palette.accent, false))
            .on_press(Message::ActionRequested(action))
            .into()
    };
    let plain = |text: String| -> Element<'a, Message> { small(text, palette.fg_dim).into() };
    let mut trail = match app.workspace() {
        Workspace::Audit => vec![link(rail::Rail::Transfers.title(), Action::ShowActivity)],
        workspace => match rail::Rail::of(workspace) {
            Some(rail::Rail::Servers) => vec![link(rail::Rail::Servers.title(), Action::ShowConnections)],
            _ => vec![plain(i18n::text("gui.rail.tools"))],
        },
    };
    if matches!(app.workspace(), Workspace::Health(_) | Workspace::Logs) {
        trail.extend(server_summary(app).map(plain));
    }
    trail.push(plain(title));
    let mut line = row![].spacing(SM);
    for (index, part) in trail.into_iter().enumerate() {
        if index > 0 {
            line = line.push(small("\u{203a}", palette.fg_dim));
        }
        line = line.push(part);
    }
    // A long last part goes on another line rather than past the edge.
    line.wrap().vertical_spacing(XS).into()
}

/// What stands above a page's body.
struct Head<'a> {
    icon: Icon,
    title: String,
    badge: Option<Element<'a, Message>>,
    summary: Option<String>,
    commands: Vec<Element<'a, Message>>,
}

impl<'a> Head<'a> {
    fn new(icon: Icon, title: String) -> Self {
        Self { icon, title, badge: None, summary: None, commands: Vec::new() }
    }
}

/// A page of the shell: breadcrumb, the resource's icon and name, its command bar, then the body.
fn page<'a>(app: &'a App, head: Head<'a>, body: Element<'a, Message>) -> Element<'a, Message> {
    let palette = app.palette();
    let Head { icon, title, badge, summary, commands } = head;
    let trail = crumbs(app, title.clone());
    let name = iced::widget::text(title).size(RESOURCE_TITLE).font(SANS_SEMIBOLD).color(palette.fg_bright);
    let mut top = row![name].spacing(MD).align_y(iced::Alignment::Center);
    if let Some(badge) = badge {
        top = top.push(badge);
    }
    let mut names = column![top];
    if let Some(summary) = summary {
        names = names.push(small(summary, palette.fg_dim).wrapping(Wrapping::None));
    }
    let mark = button::accent_icon(icon, palette.accent).width(RESOURCE_ICON).height(RESOURCE_ICON);
    let heading = row![mark, container(names).clip(true)].spacing(MD).align_y(iced::Alignment::Center);
    let head = column![trail, heading].spacing(SM);
    let mut page = column![container(head).padding([SM, LG]), hairline_across(palette)];
    if !commands.is_empty() {
        // A narrow page puts the rest on another line instead of squeezing the last buttons.
        let commands = iced::widget::Row::with_children(commands).spacing(SM).align_y(iced::Alignment::Center).wrap();
        let commands = container(commands).padding([SM, 0.0]).width(Length::Fill);
        // The empty box keeps the bar at least as high as a toolbar.
        let bar = row![space().height(TOOLBAR_HEIGHT), commands].align_y(iced::Alignment::Center);
        page = page.push(container(bar).padding([0.0, SM]).clip(true)).push(hairline_across(palette));
    }
    page.push(body).width(Length::Fill).height(Length::Fill).into()
}

/// A body with nothing to show.
pub fn empty_state<'a>(text: impl Into<String>, palette: &Palette) -> Element<'a, Message> {
    state::page(State::new(state::Kind::Empty, text), palette)
}

/// A body with nothing to show and the next step to take.
pub fn empty_state_with<'a, M: Clone + 'a>(
    text: impl Into<String>, action: impl Into<String>, press: M, palette: &Palette,
) -> Element<'a, M> {
    let next = state::Action::primary(action, Some(press));
    state::page(State::new(state::Kind::Empty, text).primary(next), palette)
}

/// A server page with no server to show.
pub fn connect_first<'a>(palette: &Palette) -> Element<'a, Message> {
    empty_state_with(tr("Connect to a server first"), tr("Show connections"), Message::ManagerToggled, palette)
}

/// A body that could not be loaded.
pub fn error_state<'a>(text: impl Into<String>, retry: Option<Message>, palette: &Palette) -> Element<'a, Message> {
    let mut failed = State::new(state::Kind::Error, text);
    if let Some(retry) = retry {
        failed = failed.primary(state::Action::primary(tr("Retry"), Some(retry)));
    }
    state::page(failed, palette)
}

pub fn server_summary(app: &App) -> Option<String> {
    let target = app.health_target()?;
    app.sessions().names().into_iter().find(|tab| tab.id == target).map(|tab| tab.name)
}

/// The mark beside a server page's name. It is painted in one colour, so it must be an outline.
fn health_icon(section: HealthSection) -> Icon {
    match section {
        HealthSection::Overview => Icon::Computer,
        HealthSection::Services => Icon::RailHealth,
        HealthSection::Ports => Icon::RailTunnels,
        HealthSection::Containers => Icon::Docker,
    }
}

fn health_page(app: &App, section: HealthSection) -> Element<'_, Message> {
    let (controls, body) = match section {
        HealthSection::Overview => (health::controls(app), health::view(app)),
        HealthSection::Services => (services::controls(app), services::view(app)),
        HealthSection::Ports => (ports::controls(app), ports::view(app)),
        HealthSection::Containers => (containers::controls(app), containers::view(app)),
    };
    let summary = match section {
        HealthSection::Overview => app.health().snapshot().and_then(server_header::overview_summary),
        HealthSection::Services => app.services().snapshot().and_then(server_header::services_summary),
        HealthSection::Ports => app.ports().snapshot().and_then(server_header::ports_summary),
        HealthSection::Containers => server_summary(app),
    };
    let icon = health_icon(section);
    let badge = server_header::chip(app);
    page(app, Head { badge, summary, commands: controls, ..Head::new(icon, section.title()) }, body)
}

fn workspace(app: &App) -> Element<'_, Message> {
    let palette = app.palette();
    let mut content = column![];
    let body = match app.workspace() {
        Workspace::Files => files(app),
        Workspace::Connections => connections::view(app),
        Workspace::Settings => settings::page(app).unwrap_or_else(|| blank(app)),
        Workspace::Search => search::page(app).unwrap_or_else(|| blank(app)),
        Workspace::Transfers => {
            let press = Some(Message::ActionRequested(Action::ShowAudit));
            let audit = button::command_button(Icon::Text, &side::page_title(Workspace::Audit), press, palette);
            let body = column![
                container(transfer_queue::view(app)).height(Length::Fill),
                hairline_across(app.palette()),
                history::page(app),
            ];
            let head = Head::new(Icon::Sync, side::page_title(Workspace::Transfers));
            page(app, Head { summary: app.transfer_summary(), commands: vec![audit], ..head }, body.into())
        }
        Workspace::Health(section) => health_page(app, section),
        Workspace::Logs => page(app, Head::new(Icon::Text, side::page_title(Workspace::Logs)), logs::view(app)),
        Workspace::Keys => {
            let head = Head::new(Icon::RailConnections, side::page_title(Workspace::Keys));
            page(app, Head { commands: keys::controls(app), ..head }, keys::view(app))
        }
        Workspace::Snippets => {
            let head = Head::new(Icon::Terminal, side::page_title(Workspace::Snippets));
            page(app, Head { commands: snippets::controls(app), ..head }, snippets::view(app))
        }
        Workspace::Terminals => {
            let head = Head::new(Icon::RemoteTerminal, side::page_title(Workspace::Terminals));
            page(app, head, drawer::view(app).unwrap_or_else(|| blank(app)))
        }
        Workspace::Audit => {
            let head = Head::new(Icon::Text, side::page_title(Workspace::Audit));
            page(app, Head { commands: audit::controls(app), ..head }, audit::view(app))
        }
        Workspace::Feature(id, _) => match app.features().page(id, app.palette(), app.frame().workspace.width) {
            Some(feature) => {
                let commands = feature.controls.into_iter().map(|control| control.map(Message::Feature)).collect();
                let head = Head::new(feature.icon, feature.title);
                page(app, Head { summary: feature.summary, commands, ..head }, feature.body.map(Message::Feature))
            }
            None => blank(app),
        },
    };
    content = content.push(container(body).width(Length::Fill).height(Length::Fill).clip(true));
    if app.workspace().shows_bottom_panel()
        && app.workspace() != Workspace::Terminals
        && let Some(drawer) = drawer::view(app)
    {
        let handle = mouse_area(container(hairline_across(palette)).height(DRAWER_HANDLE).center_y(DRAWER_HANDLE))
            .on_press(Message::ResizeStarted(Resize::Drawer))
            .interaction(iced::mouse::Interaction::ResizingVertically);
        content = content.push(handle).push(drawer);
    }
    container(content).padding(HAIRLINE).width(Length::Fill).height(Length::Fill).style(panel_frame(palette)).into()
}

pub fn root(app: &App) -> Element<'_, Message> {
    if app.locked() {
        return lock::screen(app);
    }
    let palette = app.palette();
    let frame = app.frame();
    let mut body = row![rail::menu(app, frame.menu)].height(Length::Fill);
    if frame.list > 0.0 {
        body = body.push(side::list_blade(app, frame.list));
    }
    if frame.resource > 0.0 {
        body = body.push(side::resource_blade(app, frame.resource));
    }
    body = body.push(container(workspace(app)).width(Length::Fill));
    if let Some(agent) = agent::panel(app) {
        let handle = mouse_area(space().width(Length::Fixed(GAP)).height(Length::Fill))
            .on_press(Message::ResizeStarted(Resize::Agent))
            .interaction(iced::mouse::Interaction::ResizingHorizontally);
        body = body.push(handle).push(agent);
    }
    let page = column![top_bar::bar(app), body, status::bar(app)];
    let page = container(page).width(Length::Fill).height(Length::Fill).style(filled(palette.window));
    let mut layers = stack![page];
    if let Some(list) = path_bar::candidates(app) {
        layers = layers.push(list);
    }
    if let Some(tool) = tools::overlay(app) {
        layers = layers.push(opaque(tool));
    }
    if app.more_open() {
        layers = layers.push(opaque(toolbar::more_menu(app)));
    }
    if let Some(menu) = context_menu::overlay(app) {
        layers = layers.push(opaque(menu));
    }
    if let Some(dialog) = connection_form::dialog(app) {
        layers = layers.push(opaque(dialog));
    }
    if let Some(dialog) = modal::overlay(app) {
        layers = layers.push(opaque(dialog));
    }
    if let Some(hint) = drag_overlay::hint(app) {
        layers = layers.push(hint);
    }
    mouse_area(layers).on_move(Message::PointerMoved).into()
}

fn panel(app: &App, side: PanelSide) -> Element<'_, Message> {
    let palette = app.palette();
    let hovered = app.drop_target().is_some_and(|hit| hit.side == side && hit.row.is_none());
    let bar = if hovered { palette.accent } else { palette.bg };
    let body = responsive(move |size| match panel_of(app, side) {
        Some(panel) => populated(app, side, panel, size),
        None => no_connection(app, side),
    });
    row![container(space()).width(Length::Fixed(2.0)).height(Length::Fill).style(filled(bar)), body].into()
}

fn panel_of(app: &App, side: PanelSide) -> Option<&Panel> {
    match side {
        PanelSide::Local => Some(&app.local().panel),
        PanelSide::Remote => app.right_panel(),
    }
}

fn populated<'a>(app: &'a App, side: PanelSide, panel: &'a Panel, size: iced::Size) -> Element<'a, Message> {
    let palette = app.palette();
    let shown = file_list::columns(size.width);
    column![
        path_bar::bar(app, side, panel, size.width),
        hairline_across(palette),
        header::columns(side, panel, shown, palette),
        hairline_across(palette),
        file_list::list(app, side, panel, shown, size),
        hairline_across(palette),
        status::panel_line(app, side, panel, file_list::line_cells(size.width)),
    ]
    .into()
}

fn no_connection<'a>(app: &App, side: PanelSide) -> Element<'a, Message> {
    let palette = app.palette();
    let mut content = column![label(tr("No connection"), palette.fg_dim)].spacing(MD).align_x(iced::Alignment::Center);
    let offered = side == PanelSide::Remote && !app.reopen_offer().is_empty();
    if offered {
        let offer = offer_label(app.reopen_offer());
        content =
            content.push(button::text_button(&offer, Some(Message::ReopenPressed), button::Look::Primary, palette));
    }
    content = content.push(saved_connections(app, offered));
    container(content).width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill).into()
}

pub fn quick_look(index: usize, offered: bool) -> button::Look {
    if index == 0 && !offered { button::Look::Primary } else { button::Look::Normal }
}

fn saved_connections<'a>(app: &App, offered: bool) -> Element<'a, Message> {
    let palette = app.palette();
    let names = app.quick_connections();
    if names.is_empty() {
        return column![
            label(tr("No saved connections yet"), palette.fg_dim),
            button::text_button(
                &tr("Add a connection"),
                Some(Message::ManagerAddPressed),
                button::Look::Primary,
                palette
            ),
        ]
        .spacing(SM)
        .align_x(iced::Alignment::Center)
        .into();
    }
    let mut list = column![label(tr("Connect to"), palette.fg_dim)].spacing(SM).align_x(iced::Alignment::Center);
    for (index, name) in names.into_iter().enumerate() {
        let press = Message::QuickConnectPressed(name.clone());
        list = list.push(button::text_button(&name, Some(press), quick_look(index, offered), palette));
    }
    let hidden = app.quick_connections_hidden();
    if hidden > 0 {
        let more = i18n::text_with("gui.connect.more", &[("count", &hidden.to_string())]);
        list = list.push(button::text_button(&more, Some(Message::ManagerToggled), button::Look::Normal, palette));
    }
    list.into()
}

#[cfg(test)]
mod tests;
