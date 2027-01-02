use iced::Color;

/// Blends `from` towards `to`; 0.0 is `from`, 1.0 is `to`. The alpha channel is blended too.
pub fn mix(from: Color, to: Color, amount: f32) -> Color {
    Color {
        r: from.r + (to.r - from.r) * amount,
        g: from.g + (to.g - from.g) * amount,
        b: from.b + (to.b - from.b) * amount,
        a: from.a + (to.a - from.a) * amount,
    }
}

/// Every colour the widgets draw with, by role. The app supplies the values, one set per theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// Background of the window chrome: sidebars and the status bar.
    pub window: Color,
    /// The background of pages and panes.
    pub bg: Color,
    /// Titles and other emphasised text.
    pub fg_bright: Color,
    /// Text on a focused or chosen item.
    pub fg_focus: Color,
    /// Normal text.
    pub fg: Color,
    /// Secondary text.
    pub fg_muted: Color,
    /// Hints, labels and disabled text.
    pub fg_dim: Color,
    /// Hairlines and borders.
    pub line: Color,
    /// Borders of floating surfaces and inputs.
    pub line_strong: Color,
    /// Background of the selected row in the active list.
    pub row_focus: Color,
    /// Background of the selected row in a list without focus.
    pub row_focus_inactive: Color,
    /// Background of cards.
    pub surface: Color,
    /// The one accent: primary buttons and focus.
    pub accent: Color,
    /// Success.
    pub ok: Color,
    /// A quieter success colour.
    pub ok_dim: Color,
    /// Errors and destructive actions.
    pub err: Color,
    /// Something that is idle.
    pub idle: Color,
    /// Work that is paused or in progress; also the warning colour of the iced theme.
    pub paused: Color,
    /// File names in a pane without focus.
    pub inactive_file: Color,
    /// Folder names in a pane without focus.
    pub inactive_dir: Color,
    /// Warnings.
    pub warn: Color,
    /// Neutral notices that are neither good nor bad. Never a second accent.
    pub info: Color,
    /// Background of buttons and banners.
    pub raised: Color,
    /// Background of floating surfaces.
    pub elevated: Color,
    /// Background of terminals and raw output.
    pub terminal: Color,
    /// Syntax highlighting: keywords.
    pub syntax_keyword: Color,
    /// Syntax highlighting: strings.
    pub syntax_string: Color,
    /// Syntax highlighting: numbers.
    pub syntax_number: Color,
    /// Syntax highlighting: types.
    pub syntax_type: Color,
    /// Syntax highlighting: functions.
    pub syntax_function: Color,
    /// Six colours to tell servers (or any other sources) apart.
    pub server: [Color; 6],
    /// Whether this is a light theme; shadows are weaker on one.
    pub light: bool,
}

impl Palette {
    /// An iced theme made from this palette, named "Custom".
    pub fn iced_theme(&self) -> iced::Theme {
        self.iced_theme_named("Custom")
    }

    /// Like [`Palette::iced_theme`], with the theme name your app shows.
    pub fn iced_theme_named(&self, name: impl Into<String>) -> iced::Theme {
        iced::Theme::custom(
            name.into(),
            iced::theme::Palette {
                background: self.bg,
                text: self.fg,
                primary: self.accent,
                success: self.ok,
                warning: self.paused,
                danger: self.err,
            },
        )
    }
}
