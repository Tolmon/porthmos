use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};

use super::{self as own, Action, Chord, KeyPress, Shortcuts, effective, latinized};
use crate::drawer::keys::chord_of;
use crate::features::Features;

fn named(key: Named) -> Key {
    Key::Named(key)
}

fn character(text: &str) -> Key {
    Key::Character(text.into())
}

fn typed(text: &str) -> own::Key {
    own::Key::Character(text.to_string())
}

fn chord(key: own::Key, modifiers: own::Modifiers) -> Chord {
    Chord::new(key, modifiers)
}

fn press_of(key: Key, modified_key: Key, modifiers: Modifiers) -> KeyPress {
    KeyPress { key, modified_key, modifiers, text: None }
}

#[test]
fn a_shifted_punctuation_key_is_read_as_the_character_it_types() {
    let german_slash =
        KeyPress { key: character("7"), modified_key: character("/"), modifiers: Modifiers::SHIFT, text: None };
    assert_eq!(effective(&german_slash), (typed("/"), own::Modifiers::empty()));

    let plain =
        KeyPress { key: character("/"), modified_key: character("/"), modifiers: Modifiers::empty(), text: None };
    assert_eq!(effective(&plain), (typed("/"), own::Modifiers::empty()));

    let shifted_letter =
        KeyPress { key: character("k"), modified_key: character("K"), modifiers: Modifiers::SHIFT, text: None };
    assert_eq!(effective(&shifted_letter), (typed("k"), own::Modifiers::SHIFT));

    let ctrl_digit =
        KeyPress { key: character("7"), modified_key: character("/"), modifiers: Modifiers::CTRL, text: None };
    assert_eq!(effective(&ctrl_digit), (typed("7"), own::Modifiers::CTRL));
}

fn rank(action: Action) -> usize {
    match action {
        Action::Feature(id, name) => {
            let plugged = Features::actions();
            let at = plugged.iter().position(|(feature, action)| *feature == id && action.name == name);
            rank(Action::ShowServiceLogs) + 1 + at.expect("a plugged-in action")
        }
        Action::MoveUp => 0,
        Action::MoveDown => 1,
        Action::PageUp => 2,
        Action::PageDown => 3,
        Action::Home => 4,
        Action::End => 5,
        Action::Open => 6,
        Action::Parent => 7,
        Action::SwitchPanel => 8,
        Action::ColumnLeft => 9,
        Action::ColumnRight => 10,
        Action::ToggleSelect => 11,
        Action::SelectAll => 12,
        Action::ToggleHidden => 13,
        Action::CycleSort => 14,
        Action::Refresh => 15,
        Action::StartFilter => 16,
        Action::ClearFilter => 17,
        Action::NextTab => 18,
        Action::PreviousTab => 19,
        Action::NewFolder => 20,
        Action::Rename => 21,
        Action::Permissions => 22,
        Action::Properties => 23,
        Action::Delete => 24,
        Action::Copy => 25,
        Action::Move => 26,
        Action::ToggleQueue => 27,
        Action::Preview => 28,
        Action::Edit => 29,
        Action::Terminal => 30,
        Action::TerminalExternal => 31,
        Action::TerminalToggle => 32,
        Action::TerminalFocus => 33,
        Action::TerminalCopy => 34,
        Action::TerminalPaste => 35,
        Action::TerminalSearch => 36,
        Action::TerminalNewTab => 37,
        Action::TerminalCloseTab => 38,
        Action::TerminalNextTab => 39,
        Action::TerminalPreviousTab => 40,
        Action::TerminalClosePane => 41,
        Action::TerminalSplitRight => 42,
        Action::TerminalSplitDown => 43,
        Action::TerminalFocusLeft => 44,
        Action::TerminalFocusRight => 45,
        Action::TerminalFocusUp => 46,
        Action::TerminalFocusDown => 47,
        Action::TerminalOpenDirectory => 48,
        Action::TerminalChangeDirectory => 49,
        Action::ShowSnippets => 50,
        Action::ShowTerminals => 51,
        Action::ShowAudit => 52,
        Action::NewSnippet => 53,
        Action::ImportSnippets => 54,
        Action::ExportSnippets => 55,
        Action::ShowKeys => 56,
        Action::GenerateKey => 57,
        Action::ImportKey => 58,
        Action::ShowHealth => 59,
        Action::ShowServices => 60,
        Action::ShowPorts => 61,
        Action::ShowLogs => 62,
        Action::ShowContainers => 63,
        Action::Search => 64,
        Action::Bookmarks => 65,
        Action::BookmarkHere => 66,
        Action::History => 67,
        Action::Sync => 68,
        Action::CompareFolders => 69,
        Action::ToggleAgent => 70,
        Action::ShowFiles => 71,
        Action::ShowConnections => 72,
        Action::ShowActivity => 73,
        Action::TwoPanes => 74,
        Action::Palette => 75,
        Action::Settings => 76,
        Action::CheckForUpdates => 77,
        Action::Quit => 78,
        Action::AskAgentAboutSelection => 79,
        Action::CopyAgentConversation => 80,
        Action::AskAgentAboutLog => 81,
        Action::AskAgentAboutService => 82,
        Action::AskAgentAboutProcess => 83,
        Action::AskAgentAboutFile => 84,
        Action::RestartService => 85,
        Action::ShowServiceLogs => 86,
    }
}

#[test]
fn every_action_has_a_unique_name_and_a_non_empty_title() {
    let names: Vec<&str> = Action::all(&Features::actions()).map(Action::name).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();

    assert_eq!(sorted.len(), names.len(), "{names:?}");
    for action in Action::all(&Features::actions()) {
        assert!(!action.title(&Features::actions()).trim().is_empty(), "{action:?}");
        assert_eq!(Action::from_name(action.name(), &Features::actions()), Some(action));
    }
    let mut titles: Vec<String> =
        Action::all(&Features::actions()).map(|action| action.title(&Features::actions())).collect();
    titles.sort_unstable();
    titles.dedup();
    assert_eq!(titles.len(), names.len(), "two actions share a title");
}

#[test]
fn all_lists_every_action_once_in_names_order() {
    let ranks: Vec<usize> = Action::all(&Features::actions()).map(rank).collect();

    assert_eq!(ranks, (0..ranks.len()).collect::<Vec<_>>());
    assert_eq!(ranks.len(), rank(Action::ShowServiceLogs) + 1 + Features::actions().len());
}

#[test]
fn chord_from_press_reads_the_effective_key_and_modifiers() {
    let german_slash = press_of(character("7"), character("/"), Modifiers::SHIFT);
    assert_eq!(super::chord_from_press(&german_slash), Some(chord(typed("/"), own::Modifiers::empty())));

    let ctrl_k = press_of(character("k"), character("k"), Modifiers::CTRL);
    assert_eq!(super::chord_from_press(&ctrl_k), Some(chord(typed("k"), own::Modifiers::CTRL)));

    let shifted_letter = press_of(character("k"), character("K"), Modifiers::SHIFT);
    assert_eq!(super::chord_from_press(&shifted_letter), Some(chord(typed("k"), own::Modifiers::SHIFT)));

    let function = press_of(named(Named::F9), named(Named::F9), Modifiers::ALT);
    assert_eq!(super::chord_from_press(&function), Some(chord(own::Key::Named(own::Named::F9), own::Modifiers::ALT)));
}

#[test]
fn chord_from_press_ignores_a_modifier_only_press() {
    for modifier in
        [Named::Shift, Named::Control, Named::Alt, Named::Super, Named::Meta, Named::AltGraph, Named::CapsLock]
    {
        let held = press_of(named(modifier), named(modifier), Modifiers::SHIFT);

        assert_eq!(super::chord_from_press(&held), None, "{modifier:?}");
    }
}

#[test]
fn chord_from_press_ignores_keys_the_config_cannot_name() {
    let unnamed = [named(Named::F13), named(Named::MediaPlayPause), Key::Unidentified, character(" "), character("")];

    for key in unnamed {
        assert_eq!(super::chord_from_press(&press_of(key.clone(), key.clone(), Modifiers::empty())), None, "{key:?}");
    }
}

#[test]
fn a_ctrl_chord_on_a_non_latin_layout_uses_the_latin_letter_of_the_physical_key() {
    use iced::keyboard::key::{Code, Physical};

    let greek_c = Key::Character("\u{3c8}".into());

    assert_eq!(latinized(greek_c.clone(), Physical::Code(Code::KeyC), Modifiers::CTRL), Key::Character("c".into()));
    assert_eq!(latinized(greek_c.clone(), Physical::Code(Code::KeyC), Modifiers::empty()), greek_c);
    assert_eq!(
        latinized(Key::Character("c".into()), Physical::Code(Code::KeyC), Modifiers::CTRL),
        Key::Character("c".into())
    );
    assert_eq!(
        latinized(Key::Named(Named::Enter), Physical::Code(Code::Enter), Modifiers::CTRL),
        Key::Named(Named::Enter)
    );
}

#[test]
fn the_toggle_agent_chord_is_not_a_terminal_chord() {
    let both = Modifiers::CTRL | Modifiers::SHIFT;

    assert_eq!(Shortcuts::default().action_for(&typed("a"), own::modifiers_of(both)), Some(Action::ToggleAgent));
    assert_eq!(chord_of(&press_of(character("a"), character("A"), both)), None);
}

#[test]
fn every_key_the_shortcuts_file_names_is_translated_from_iced() {
    let keys = [
        Named::Enter,
        Named::Escape,
        Named::Tab,
        Named::Space,
        Named::Backspace,
        Named::Delete,
        Named::Insert,
        Named::ArrowUp,
        Named::ArrowDown,
        Named::ArrowLeft,
        Named::ArrowRight,
        Named::PageUp,
        Named::PageDown,
        Named::Home,
        Named::End,
        Named::F1,
        Named::F2,
        Named::F3,
        Named::F4,
        Named::F5,
        Named::F6,
        Named::F7,
        Named::F8,
        Named::F9,
        Named::F10,
        Named::F11,
        Named::F12,
    ];
    for key in keys {
        let translated = own::key_of(&Key::Named(key));
        assert_eq!(format!("{translated:?}"), format!("Named({key:?})"));
    }
}
