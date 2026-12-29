//! The half of the shortcuts that needs iced: key presses, and their translation for the settings feature's table.

use iced::keyboard;
pub use porthmos_feature_settings::platform::Platform;
pub use porthmos_feature_settings::shortcuts::{Action, AssignError, Chord, Key, Modifiers, Named, Shortcuts};

#[derive(Debug, Clone)]
pub struct KeyPress {
    pub key: keyboard::Key,
    pub modified_key: keyboard::Key,
    pub modifiers: keyboard::Modifiers,
    pub text: Option<String>,
}

pub fn key_of(key: &keyboard::Key) -> Key {
    use keyboard::key::Named as Iced;
    let named = match key {
        keyboard::Key::Character(text) => return Key::Character(text.to_string()),
        keyboard::Key::Unidentified => return Key::Unidentified,
        keyboard::Key::Named(named) => match named {
            Iced::Enter => Named::Enter,
            Iced::Escape => Named::Escape,
            Iced::Tab => Named::Tab,
            Iced::Space => Named::Space,
            Iced::Backspace => Named::Backspace,
            Iced::Delete => Named::Delete,
            Iced::Insert => Named::Insert,
            Iced::ArrowUp => Named::ArrowUp,
            Iced::ArrowDown => Named::ArrowDown,
            Iced::ArrowLeft => Named::ArrowLeft,
            Iced::ArrowRight => Named::ArrowRight,
            Iced::PageUp => Named::PageUp,
            Iced::PageDown => Named::PageDown,
            Iced::Home => Named::Home,
            Iced::End => Named::End,
            Iced::F1 => Named::F1,
            Iced::F2 => Named::F2,
            Iced::F3 => Named::F3,
            Iced::F4 => Named::F4,
            Iced::F5 => Named::F5,
            Iced::F6 => Named::F6,
            Iced::F7 => Named::F7,
            Iced::F8 => Named::F8,
            Iced::F9 => Named::F9,
            Iced::F10 => Named::F10,
            Iced::F11 => Named::F11,
            Iced::F12 => Named::F12,
            _ => return Key::Unidentified,
        },
    };
    Key::Named(named)
}

pub fn modifiers_of(held: keyboard::Modifiers) -> Modifiers {
    [
        (held.control(), Modifiers::CTRL),
        (held.shift(), Modifiers::SHIFT),
        (held.alt(), Modifiers::ALT),
        (held.logo(), Modifiers::LOGO),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(Modifiers::empty(), |all, (_, modifier)| all | modifier)
}

pub fn latinized(
    key: keyboard::Key, physical: keyboard::key::Physical, modifiers: keyboard::Modifiers,
) -> keyboard::Key {
    if !modifiers.control() {
        return key;
    }
    match key.to_latin(physical) {
        Some(letter) if key != keyboard::Key::Character(letter.to_string().into()) => {
            keyboard::Key::Character(letter.to_string().into())
        }
        _ => key,
    }
}

pub fn effective(press: &KeyPress) -> (Key, Modifiers) {
    if press.modifiers == keyboard::Modifiers::SHIFT
        && let keyboard::Key::Character(typed) = &press.modified_key
        && let mut characters = typed.chars()
        && let (Some(only), None) = (characters.next(), characters.next())
        && !only.is_alphanumeric()
    {
        return (key_of(&press.modified_key), Modifiers::empty());
    }
    (key_of(&press.key), modifiers_of(press.modifiers))
}

pub fn chord_from_press(press: &KeyPress) -> Option<Chord> {
    let (key, modifiers) = effective(press);
    Chord::from_press(key, modifiers)
}

/// A chord label written with Linux names ("Ctrl+Shift+A"), spelled the way this platform shows it.
#[cfg(test)]
pub(crate) fn platform_label(linux: &str) -> String {
    let names = Platform::Linux.modifier_names();
    let own = Platform::current().modifier_names();
    linux
        .split('+')
        .map(|part| names.iter().position(|name| *name == part).map_or(part, |i| own[i]))
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests;
