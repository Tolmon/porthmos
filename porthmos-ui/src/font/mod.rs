use std::sync::OnceLock;

use iced::Font;
use iced::font::{Family, Weight};

/// IBM Plex Sans, the interface font.
pub const SANS: Font = Font::with_name("IBM Plex Sans");
/// [`SANS`] at medium weight.
pub const SANS_MEDIUM: Font = Font { weight: Weight::Medium, ..SANS };
/// [`SANS`] at semibold weight.
pub const SANS_SEMIBOLD: Font = Font { weight: Weight::Semibold, ..SANS };
/// IBM Plex Mono.
pub const MONO: Font = Font { family: Family::Name("IBM Plex Mono"), ..Font::MONOSPACE };

static TERMINAL: OnceLock<Font> = OnceLock::new();
static CODE: OnceLock<Font> = OnceLock::new();

fn named(family: &str) -> Font {
    // The name lives for the whole run and is set at most once per role, so leaking it is bounded.
    Font { family: Family::Name(Box::leak(family.to_string().into_boxed_str())), ..Font::MONOSPACE }
}

/// Chooses the monospace fonts for the terminal and for code views, by family name. Call once at startup:
/// both are process-wide and can be set only once, so a later call for the same role is ignored.
/// `None` keeps IBM Plex Mono.
pub fn set_mono_fonts(terminal: Option<&str>, code: Option<&str>) {
    if let Some(name) = terminal {
        let _ = TERMINAL.set(named(name));
    }
    if let Some(name) = code {
        let _ = CODE.set(named(name));
    }
}

/// The terminal font: the one given to [`set_mono_fonts`], or [`MONO`].
pub fn terminal_mono() -> Font {
    TERMINAL.get().copied().unwrap_or(MONO)
}

/// The font of code views: the one given to [`set_mono_fonts`], or [`MONO`].
pub fn code_mono() -> Font {
    CODE.get().copied().unwrap_or(MONO)
}

/// The bundled IBM Plex files. Load each with `iced`'s `font` setting before the first frame.
#[cfg(feature = "fonts")]
pub fn fonts() -> [&'static [u8]; 7] {
    [
        include_bytes!("../../fonts/IBMPlexSans-Regular.ttf"),
        include_bytes!("../../fonts/IBMPlexSans-Medium.ttf"),
        include_bytes!("../../fonts/IBMPlexSans-SemiBold.ttf"),
        include_bytes!("../../fonts/IBMPlexMono-Regular.ttf"),
        include_bytes!("../../fonts/IBMPlexMono-Medium.ttf"),
        include_bytes!("../../fonts/IBMPlexMono-Italic.ttf"),
        include_bytes!("../../fonts/IBMPlexMono-MediumItalic.ttf"),
    ]
}

#[cfg(all(test, feature = "fonts"))]
mod tests;
