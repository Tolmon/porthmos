use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::{Point, Size};
use porthmos_core::{Command, Event, Location};

use crate::app::tests::drop_ready;
use crate::app::{Message, PanelSide};
use crate::native::DesktopEvent;
use crate::shortcuts::{Action, KeyPress};
use crate::testing::Harness;
use crate::view::rail::Rail;
use crate::workspace::{HealthSection, Workspace};

fn elsewhere(view: Workspace) -> Harness {
    let mut harness = Harness::new();
    drop_ready(&mut harness, &["a"]);
    harness.app.set_workspace(view);
    harness.press(Message::DesktopDropFlush);
    harness.sent();
    harness
}

#[test]
fn tool_pages_have_no_blades_and_server_and_settings_pages_do() {
    let mut harness = Harness::new();
    assert_eq!(harness.app.workspace(), Workspace::Files);
    assert_eq!(harness.app.frame().list + harness.app.frame().resource, 0.0);

    for view in [Workspace::Connections, Workspace::Logs, Workspace::Keys, Workspace::Settings] {
        harness.app.set_workspace(view);
        assert!(harness.app.frame().list + harness.app.frame().resource > 0.0, "{view:?}");
    }
}

#[test]
fn file_actions_do_nothing_while_the_files_are_not_on_screen() {
    let mut harness = elsewhere(Workspace::Settings);

    for action in [Action::NewFolder, Action::Delete, Action::Copy, Action::Refresh] {
        harness.press(Message::ActionRequested(action));
    }

    assert!(harness.app.modal().is_none());
    assert!(harness.app.dialog().is_none());
    assert!(harness.sent().is_empty());
}

#[test]
fn a_desktop_drop_outside_files_uploads_nothing() {
    for view in [Workspace::Health(HealthSection::Overview), Workspace::Logs] {
        let mut harness = elsewhere(view);
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("dropped");
        std::fs::write(&file, b"x").unwrap();
        let frame = harness.app.frame();
        let over_remote = Point::new(frame.workspace.x + frame.workspace.width - 100.0, 150.0);

        for at in [Some(over_remote), None] {
            harness.press(Message::Desktop(DesktopEvent::Dropped { paths: vec![file.clone()], at }));
            harness.press(Message::DesktopDropFlush);
        }

        assert!(harness.sent().is_empty(), "{view:?}");
    }
}

#[test]
fn escape_goes_back_to_files_a_column_at_a_time() {
    let mut harness = elsewhere(Workspace::Logs);
    let key = Key::Named(Named::Escape);

    for _ in 0..3 {
        assert_eq!(harness.app.workspace(), Workspace::Logs);
        harness.press(Message::KeyPressed(KeyPress {
            key: key.clone(),
            modified_key: key.clone(),
            modifiers: Modifiers::empty(),
            text: None,
        }));
    }

    assert_eq!(harness.app.workspace(), Workspace::Files);
}

#[test]
fn toggling_the_agent_in_a_narrow_window_says_how_wide_it_must_be() {
    let mut harness = Harness::new();
    harness.resize(Size::new(780.0, 700.0));

    harness.press(Message::AgentToggled);

    assert!(!harness.app.agent_open());
    let notice = harness.app.notices().last().expect("a notice").message.to_string();
    assert!(notice.contains("792"), "{notice}");
}

#[test]
fn the_bottom_toggle_opens_and_closes_the_bottom_panel() {
    let mut harness = Harness::new();

    harness.press(Message::BottomToggled);
    assert!(harness.app.drawer().open);

    harness.press(Message::BottomToggled);
    assert!(!harness.app.drawer().open);
}

#[test]
fn every_menu_entry_opens_its_first_page() {
    for (rail, lands) in [
        (Rail::Servers, Workspace::Connections),
        (Rail::Transfers, Workspace::Transfers),
        (Rail::Settings, Workspace::Settings),
    ] {
        let mut harness = Harness::new();

        harness.press(Message::RailChosen(rail));

        assert_eq!(harness.app.workspace(), lands, "{rail:?}");
    }
}

#[test]
fn choosing_this_computer_shows_files_on_the_local_pane() {
    let mut harness = elsewhere(Workspace::Settings);

    harness.press(Message::ComputerChosen);

    assert_eq!(harness.app.workspace(), Workspace::Files);
    assert_eq!(harness.app.active_side(), PanelSide::Local);
}

#[test]
fn the_files_rail_icon_and_action_return_to_files() {
    for message in [Message::RailChosen(Rail::Files), Message::ActionRequested(Action::ShowFiles)] {
        let mut harness = elsewhere(Workspace::Logs);

        harness.press(message);

        assert_eq!(harness.app.workspace(), Workspace::Files);
    }
}

#[test]
fn a_path_bar_button_acts_on_its_own_panel() {
    let mut harness = Harness::new();
    drop_ready(&mut harness, &["a"]);
    assert_eq!(harness.app.active_side(), PanelSide::Local);

    harness.press(Message::PanelActionPressed(PanelSide::Remote, Action::Refresh));

    assert_eq!(harness.app.active_side(), PanelSide::Remote);
    let listed = harness.sent();
    assert!(matches!(listed.as_slice(), [Command::List { location: Location::Session(1), .. }]), "{listed:?}");
}

#[tokio::test]
async fn a_new_terminal_is_never_opened_off_screen() {
    for (view, after) in [(Workspace::Connections, Workspace::Files), (Workspace::Snippets, Workspace::Snippets)] {
        let mut harness = Harness::new();
        harness.app.set_workspace(view);

        harness.press(Message::ActionRequested(crate::shortcuts::Action::Terminal));

        assert_eq!(harness.app.workspace(), after);
        assert!(harness.app.drawer().open);
    }
}

#[test]
fn a_desktop_hover_outside_files_offers_no_upload() {
    let mut harness = elsewhere(Workspace::Logs);

    harness.press(Message::Desktop(DesktopEvent::Hover(vec![std::path::PathBuf::from("/x/a")])));

    assert!(harness.app.drag_hint().is_none());
}

#[test]
fn escape_used_by_a_field_does_not_leave_a_tool_view() {
    let escape = || {
        let key = Key::Named(Named::Escape);
        KeyPress { key: key.clone(), modified_key: key, modifiers: Modifiers::empty(), text: None }
    };
    let mut harness = elsewhere(Workspace::Logs);
    let window = harness.main_id();

    harness.press(Message::CapturedEscape(window, escape()));
    assert_eq!(harness.app.workspace(), Workspace::Logs);

    for _ in 0..3 {
        harness.press(Message::WindowKey(window, escape()));
    }
    assert_eq!(harness.app.workspace(), Workspace::Files);

    let mut settings = elsewhere(Workspace::Files);
    settings.app.open_settings().units();
    let window = settings.main_id();
    for _ in 0..3 {
        settings.press(Message::CapturedEscape(window, escape()));
    }
    assert_eq!(settings.app.workspace(), Workspace::Files);
}

mod panes {
    use porthmos_core::{Command, Event};

    use crate::app::tests::drop_ready;
    use crate::app::{Message, PanelSide};
    use crate::shortcuts::Action;
    use crate::testing::Harness;

    fn single_pane() -> Harness {
        let mut harness = Harness::new();
        drop_ready(&mut harness, &["a"]);
        harness.press(Message::ActionRequested(Action::TwoPanes));
        harness.sent();
        harness
    }

    #[test]
    fn two_panes_show_until_a_connection_makes_one_enough() {
        let mut harness = Harness::new();
        harness.press(Message::ActionRequested(Action::TwoPanes));
        assert_eq!(harness.app.shown_side(), None);

        harness.feed(Event::Connected { session: 3, name: "alpha".to_string(), shell_available: false });

        assert_eq!(harness.app.shown_side(), Some(PanelSide::Remote));
    }

    #[test]
    fn the_single_pane_follows_the_connection_strip() {
        let mut harness = single_pane();

        harness.press(Message::ComputerChosen);
        assert_eq!(harness.app.shown_side(), Some(PanelSide::Local));

        harness.press(Message::TabClicked(0));
        assert_eq!(harness.app.shown_side(), Some(PanelSide::Remote));
    }

    #[test]
    fn the_choice_of_panes_is_remembered() {
        let mut harness = single_pane();

        harness.press(Message::ActionRequested(Action::TwoPanes));

        assert!(harness.sent().contains(&Command::RememberTwoPanes { shown: true }));
    }

    #[test]
    fn a_move_with_one_pane_shows_the_destination_before_anything_moves() {
        let mut harness = single_pane();
        harness.press(Message::ComputerChosen);
        harness.press(Message::ActionRequested(Action::End));
        harness.sent();

        harness.press(Message::ActionRequested(Action::Move));

        assert_eq!(harness.app.shown_side(), None);
        assert!(harness.sent().is_empty());
        assert!(harness.app.notices().last().is_some());
    }

    #[test]
    fn a_copy_with_one_pane_names_where_it_goes() {
        let mut harness = single_pane();
        harness.press(Message::ComputerChosen);
        harness.press(Message::ActionRequested(Action::End));
        harness.sent();

        harness.press(Message::ActionRequested(Action::Copy));

        assert!(matches!(harness.sent().as_slice(), [Command::Copy { .. }]));
        let notice = harness.app.notices().last().expect("a notice").message.to_string();
        assert!(notice.starts_with("Copying to "), "{notice}");
    }
}

#[test]
fn a_server_chosen_in_the_list_opens_its_pages_and_keeps_the_logs_page() {
    let mut harness = Harness::new();
    for (session, name) in [(1, "alpha"), (2, "beta")] {
        harness.feed(Event::Connected { session, name: name.to_string(), shell_available: false });
    }

    harness.press(Message::ServerChosen(0));
    assert_eq!(harness.app.workspace(), Workspace::Health(HealthSection::Overview));
    assert_eq!(harness.app.health_target(), Some(1));

    harness.app.set_workspace(Workspace::Logs);
    harness.press(Message::ServerChosen(1));
    assert_eq!(harness.app.workspace(), Workspace::Logs);
    assert_eq!(harness.app.health_target(), Some(2));
}

#[test]
fn the_server_blades_list_every_page_and_mark_the_shown_one() {
    let mut harness = Harness::new();
    harness.feed(Event::Connected { session: 1, name: "alpha".to_string(), shell_available: false });
    harness.app.set_workspace(Workspace::Keys);

    let pages = crate::view::side::resource_items(&harness.app);
    let shown: Vec<&str> = pages.iter().filter(|item| item.selected).map(|item| item.title.as_str()).collect();

    assert_eq!(shown, ["SSH keys"]);
    assert_eq!(
        pages.len(),
        14,
        "four health pages, logs, tunnels, resources, score, kubernetes, node, plans, keys, certificates and Hetzner"
    );
    assert!(crate::view::side::items(&harness.app).iter().any(|item| item.title == "alpha"));
}
