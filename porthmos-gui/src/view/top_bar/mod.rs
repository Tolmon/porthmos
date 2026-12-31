//! The dark bar across the top: the product name, the search that opens the command palette, terminal and settings.

use iced::widget::{button as button_widget, container, row, space, tooltip};
use iced::{Alignment, Background, Border, Element, Length};
use porthmos_core::i18n;
use porthmos_core::i18n::label as tr;
use porthmos_ui::spacing::{MD, SM};

use super::button::{accent_icon, hinted, with_keys};
use super::{bold_label, filled, label, radius};
use crate::app::{App, Message};
use crate::geometry::HEADER_HEIGHT;
use crate::icons::Icon;
use crate::shortcuts::Action;
use crate::theme::{Palette, chrome};

const SEARCH_WIDTH: f32 = 600.0;
const SEARCH_HEIGHT: f32 = 28.0;
const BUTTON_SIZE: f32 = 32.0;
const NAME_WIDTH: f32 = 140.0;

fn icon<'a>(mark: Icon, hint: String, press: Message, palette: &Palette) -> Element<'a, Message> {
    let button = button_widget(container(accent_icon(mark, palette.accent)).center(Length::Fill))
        .padding(0)
        .width(Length::Fixed(BUTTON_SIZE))
        .height(Length::Fixed(BUTTON_SIZE))
        .on_press(press)
        .style(super::button::flat(palette, palette.fg, true));
    hinted(button.into(), hint, tooltip::Position::Bottom, palette)
}

pub fn bar(app: &App) -> Element<'_, Message> {
    let palette = chrome(app.palette());
    let keys = app.shortcuts().label_for(Action::Palette).unwrap_or_default();
    let words = row![
        accent_icon(Icon::Search, palette.fg_dim),
        label(i18n::text("gui.shell.search"), palette.fg_dim),
        space().width(Length::Fill),
        label(keys, palette.fg_dim),
    ]
    .spacing(SM)
    .align_y(Alignment::Center);
    let fill = palette.row_focus_inactive;
    let edge = palette.line;
    let search = button_widget(container(words).center_y(Length::Fill))
        .padding([0.0, MD])
        .width(Length::Fill)
        .height(Length::Fixed(SEARCH_HEIGHT))
        .on_press(Message::ActionRequested(Action::Palette))
        .style(move |_, _| button_widget::Style {
            background: Some(Background::Color(fill)),
            border: Border { color: edge, width: 1.0, radius: radius::CONTROL.into() },
            ..button_widget::Style::default()
        });
    let terminal = icon(
        Icon::Terminal,
        with_keys(app.shortcuts(), tr("Show or hide the bottom panel"), Action::TerminalToggle),
        Message::BottomToggled,
        &palette,
    );
    let settings = icon(
        Icon::RailSettings,
        with_keys(app.shortcuts(), tr("Settings"), Action::Settings),
        Message::ActionRequested(Action::Settings),
        &palette,
    );
    let name = container(bold_label("Porthmos", palette.fg_bright)).width(Length::Fixed(NAME_WIDTH));
    let line =
        row![name, container(container(search).max_width(SEARCH_WIDTH)).center_x(Length::Fill), terminal, settings,]
            .spacing(SM)
            .align_y(Alignment::Center);
    container(line)
        .padding([0.0, MD])
        .width(Length::Fill)
        .height(Length::Fixed(HEADER_HEIGHT))
        .center_y(HEADER_HEIGHT)
        .style(filled(palette.window))
        .into()
}
