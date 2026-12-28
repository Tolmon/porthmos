use std::{ops::BitOr, sync::Arc};

use crate::TermSize;

/// A cell colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    /// The theme's foreground or background.
    Default,
    /// An entry of the 256-colour palette.
    Indexed(u8),
    /// A 24-bit colour.
    Rgb(u8, u8, u8),
}

/// A set of text styles; combine them with `|`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style(u8);

impl Style {
    /// Bold.
    pub const BOLD: Style = Style(1);
    /// Dim.
    pub const DIM: Style = Style(2);
    /// Italic.
    pub const ITALIC: Style = Style(4);
    /// Any kind of underline.
    pub const UNDERLINE: Style = Style(8);
    /// Foreground and background swapped.
    pub const INVERSE: Style = Style(16);
    /// Struck through.
    pub const STRIKEOUT: Style = Style(32);
    /// Not shown.
    pub const HIDDEN: Style = Style(64);

    /// Whether every style of `other` is set.
    pub fn contains(self, other: Style) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for Style {
    type Output = Style;

    fn bitor(self, other: Style) -> Style {
        Style(self.0 | other.0)
    }
}

/// How many columns a cell takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellWidth {
    /// One column.
    Single,
    /// The first of two columns.
    Wide,
    /// The column covered by a wide character; draw nothing.
    Spacer,
}

/// One cell of a [`Snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// The character; a space when empty.
    pub character: char,
    /// Combining marks to draw over the character.
    pub combining: Option<Box<[char]>>,
    /// The columns it takes.
    pub width: CellWidth,
    /// Text colour.
    pub foreground: Color,
    /// Background colour.
    pub background: Color,
    /// Text styles.
    pub style: Style,
    /// The OSC 8 link of the cell. It comes from the program: check it with [`is_openable`](crate::is_openable).
    pub hyperlink: Option<Arc<str>>,
    /// Part of the current selection.
    pub selected: bool,
}

/// The shape of the cursor the program asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    /// A block.
    Block,
    /// An underline.
    Underline,
    /// A vertical bar.
    Bar,
}

/// The cursor of a [`Snapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    /// Screen row, from 0.
    pub row: u16,
    /// Screen column, from 0.
    pub column: u16,
    /// Its shape.
    pub shape: CursorShape,
    /// False when the program hid it or the view is scrolled into the history.
    pub visible: bool,
}

/// Which mouse events the program asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MouseMode {
    /// None.
    #[default]
    Off,
    /// Presses, releases and the wheel.
    Click,
    /// Also movement while a button is held.
    Drag,
    /// All movement.
    Motion,
}

/// The modes of the program that change how input is encoded and shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modes {
    /// Arrow keys send application sequences.
    pub application_cursor: bool,
    /// The keypad is in application mode.
    pub application_keypad: bool,
    /// Pastes are wrapped in markers.
    pub bracketed_paste: bool,
    /// Which mouse events are reported.
    pub mouse: MouseMode,
    /// Mouse events use the SGR encoding.
    pub mouse_sgr: bool,
    /// A full-screen program is on the alternate screen.
    pub alternate_screen: bool,
}

/// A copy of the visible screen, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The size of the screen.
    pub size: TermSize,
    /// The cells row by row, `columns * rows` of them.
    pub cells: Vec<Cell>,
    /// For each row, whether its line continues on the next one.
    pub wrapped: Vec<bool>,
    /// The cursor.
    pub cursor: Cursor,
    /// How many lines the view is scrolled into the history.
    pub display_offset: usize,
    /// How many lines the history holds.
    pub history: usize,
    /// The current modes.
    pub modes: Modes,
}

impl Snapshot {
    /// The text of a row without trailing spaces.
    ///
    /// # Panics
    ///
    /// Panics if `row` is outside the screen.
    pub fn row_text(&self, row: u16) -> String {
        let columns = usize::from(self.size.columns);
        let start = usize::from(row) * columns;
        let mut text = String::new();
        for cell in &self.cells[start..start + columns] {
            if cell.width == CellWidth::Spacer {
                continue;
            }
            text.push(cell.character);
            if let Some(marks) = &cell.combining {
                text.extend(marks.iter());
            }
        }
        text.truncate(text.trim_end_matches(' ').len());
        text
    }
}
