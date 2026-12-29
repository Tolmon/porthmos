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
        Action::ToggleSelect => 9,
        Action::SelectAll => 10,
        Action::ToggleHidden => 11,
        Action::CycleSort => 12,
        Action::Refresh => 13,
        Action::StartFilter => 14,
        Action::ClearFilter => 15,
        Action::NextTab => 16,
        Action::PreviousTab => 17,
        Action::NewFolder => 18,
        Action::Rename => 19,
        Action::Permissions => 20,
        Action::Properties => 21,
        Action::Delete => 22,
        Action::Copy => 23,
        Action::Move => 24,
        Action::ToggleQueue => 25,
        Action::Preview => 26,
        Action::Edit => 27,
        Action::Terminal => 28,
        Action::TerminalExternal => 29,
        Action::TerminalToggle => 30,
        Action::TerminalFocus => 31,
        Action::TerminalCopy => 32,
        Action::TerminalPaste => 33,
        Action::TerminalSearch => 34,
        Action::TerminalNewTab => 35,
        Action::TerminalCloseTab => 36,
        Action::TerminalNextTab => 37,
        Action::TerminalPreviousTab => 38,
        Action::TerminalClosePane => 39,
        Action::TerminalSplitRight => 40,
        Action::TerminalSplitDown => 41,
        Action::TerminalFocusLeft => 42,
        Action::TerminalFocusRight => 43,
        Action::TerminalFocusUp => 44,
        Action::TerminalFocusDown => 45,
        Action::TerminalOpenDirectory => 46,
        Action::TerminalChangeDirectory => 47,
        Action::ShowSnippets => 48,
        Action::ShowAudit => 49,
        Action::NewSnippet => 50,
        Action::ImportSnippets => 51,
        Action::ExportSnippets => 52,
        Action::ShowKeys => 53,
        Action::GenerateKey => 54,
        Action::ImportKey => 55,
        Action::ShowHealth => 56,
        Action::ShowServices => 57,
        Action::ShowPorts => 58,
        Action::ShowLogs => 59,
        Action::ShowContainers => 60,
        Action::Search => 61,
        Action::Bookmarks => 62,
        Action::BookmarkHere => 63,
        Action::History => 64,
        Action::Sync => 65,
        Action::CompareFolders => 66,
        Action::ToggleAgent => 67,
        Action::ShowFiles => 68,
        Action::ShowConnections => 69,
        Action::ShowActivity => 70,
        Action::TwoPanes => 71,
        Action::Palette => 72,
        Action::Settings => 73,
        Action::CheckForUpdates => 74,
        Action::Quit => 75,
        Action::AskAgentAboutSelection => 76,
        Action::CopyAgentConversation => 77,
        Action::AskAgentAboutLog => 78,
        Action::AskAgentAboutService => 79,
        Action::AskAgentAboutProcess => 80,
        Action::AskAgentAboutFile => 81,
        Action::RestartService => 82,
        Action::ShowServiceLogs => 83,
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
