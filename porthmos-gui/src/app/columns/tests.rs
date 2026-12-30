use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};

use crate::shortcuts::KeyPress;
use crate::testing::Harness;
use crate::view::rail::Rail;
use crate::workspace::Workspace;

use super::super::*;
use super::Column;

fn press(harness: &mut Harness, key: Key) {
    let window = harness.main_id();
    let press = KeyPress { key: key.clone(), modified_key: key, modifiers: Modifiers::empty(), text: None };
    harness.press(Message::WindowKey(window, press));
}

fn named(harness: &mut Harness, key: Named) {
    press(harness, Key::Named(key));
}

fn menu_row(rail: Rail) -> Column {
    Column::Menu(Rail::ALL.iter().position(|shown| *shown == rail).unwrap())
}

#[test]
fn left_and_right_walk_the_columns() {
    let mut harness = Harness::new();
    harness.resize(iced::Size::new(1280.0, 800.0));
    harness.app.set_workspace(Workspace::Keys);

    named(&mut harness, Named::ArrowLeft);
    assert!(matches!(harness.app.column(), Column::Resource(_)), "{:?}", harness.app.column());
    named(&mut harness, Named::ArrowLeft);
    assert!(matches!(harness.app.column(), Column::List(_)));
    named(&mut harness, Named::ArrowLeft);
    assert_eq!(harness.app.column(), menu_row(Rail::Servers));
    named(&mut harness, Named::ArrowRight);
    named(&mut harness, Named::ArrowRight);
    named(&mut harness, Named::ArrowRight);
    assert_eq!(harness.app.column(), Column::Content);
}

#[test]
fn a_closed_list_blade_is_skipped() {
    let mut harness = Harness::new();
    harness.resize(iced::Size::new(1100.0, 700.0));
    harness.app.set_workspace(Workspace::Keys);

    named(&mut harness, Named::ArrowLeft);
    named(&mut harness, Named::ArrowLeft);

    assert_eq!(harness.app.column(), menu_row(Rail::Servers));
}

#[test]
fn enter_opens_the_row_and_moves_right() {
    let mut harness = Harness::new();
    named(&mut harness, Named::ArrowLeft);
    assert_eq!(harness.app.column(), menu_row(Rail::Files));

    press(&mut harness, Key::Character("k".into()));
    named(&mut harness, Named::Enter);
    assert_eq!(harness.app.workspace(), Workspace::Connections);
    assert!(matches!(harness.app.column(), Column::Resource(_)), "{:?}", harness.app.column());

    named(&mut harness, Named::ArrowDown);
    named(&mut harness, Named::Enter);
    assert_eq!(harness.app.column(), Column::Content);
    assert_eq!(Rail::of(harness.app.workspace()), Some(Rail::Servers));
}

#[test]
fn left_and_right_switch_the_file_panels_before_leaving_them() {
    let mut harness = Harness::new();
    harness.app.active = PanelSide::Remote;

    named(&mut harness, Named::ArrowLeft);

    assert_eq!(harness.app.active_side(), PanelSide::Local);
    assert_eq!(harness.app.column(), Column::Content);
}

#[test]
fn a_mouse_press_returns_the_keys_to_the_content() {
    let mut harness = Harness::new();
    named(&mut harness, Named::ArrowLeft);

    harness.press(Message::MousePressed);

    assert_eq!(harness.app.column(), Column::Content);
}
