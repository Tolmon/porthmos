//! Keys and modifiers without a UI toolkit. A frontend converts its own key events into these.

use std::ops::{BitOr, BitOrAssign};

/// The keys that have a name in the shortcuts file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Enter,
    Escape,
    Tab,
    Space,
    Backspace,
    Delete,
    Insert,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    PageUp,
    PageDown,
    Home,
    End,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Named(Named),
    /// The text the key types.
    Character(String),
    /// Any other key; nothing can be bound to it.
    Unidentified,
}

/// The modifier keys held down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const CTRL: Modifiers = Modifiers(1);
    pub const SHIFT: Modifiers = Modifiers(2);
    pub const ALT: Modifiers = Modifiers(4);
    pub const LOGO: Modifiers = Modifiers(8);
    /// The platform's shortcut modifier: Command on macOS, Ctrl elsewhere.
    pub const COMMAND: Modifiers = if cfg!(target_os = "macos") { Modifiers::LOGO } else { Modifiers::CTRL };

    pub const fn empty() -> Modifiers {
        Modifiers(0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, other: Modifiers) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn control(self) -> bool {
        self.contains(Modifiers::CTRL)
    }

    pub fn shift(self) -> bool {
        self.contains(Modifiers::SHIFT)
    }

    pub fn alt(self) -> bool {
        self.contains(Modifiers::ALT)
    }

    pub fn logo(self) -> bool {
        self.contains(Modifiers::LOGO)
    }
}

impl BitOr for Modifiers {
    type Output = Modifiers;

    fn bitor(self, other: Modifiers) -> Modifiers {
        Modifiers(self.0 | other.0)
    }
}

impl BitOrAssign for Modifiers {
    fn bitor_assign(&mut self, other: Modifiers) {
        self.0 |= other.0;
    }
}
