use iced::Color;
use porthmos_core::ServerColor;

pub use porthmos_core::theme::Rgb;
pub use porthmos_feature_settings::theme::ThemeSettings;
pub use porthmos_ui::{Palette, mix};

pub fn color_of(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.0, rgb.1, rgb.2)
}

pub fn palette_for(settings: &ThemeSettings) -> Palette {
    let scheme = settings.scheme.with_accent(settings.accent);
    Palette {
        window: color_of(scheme.window),
        bg: color_of(scheme.bg),
        fg_bright: color_of(scheme.fg_bright),
        fg_focus: color_of(scheme.fg_focus),
        fg: color_of(scheme.fg),
        fg_muted: color_of(scheme.fg_muted),
        fg_dim: color_of(scheme.fg_dim),
        line: color_of(scheme.line),
        line_strong: color_of(scheme.line_strong),
        row_focus: color_of(scheme.row_focus),
        row_focus_inactive: color_of(scheme.row_focus_inactive),
        surface: color_of(scheme.surface),
        accent: color_of(scheme.accent),
        ok: color_of(scheme.ok),
        ok_dim: color_of(scheme.ok_dim),
        err: color_of(scheme.err),
        idle: color_of(scheme.idle),
        paused: color_of(scheme.paused),
        inactive_file: color_of(scheme.inactive_file),
        inactive_dir: color_of(scheme.inactive_dir),
        warn: color_of(scheme.warn),
        info: color_of(scheme.info),
        raised: color_of(scheme.raised),
        elevated: color_of(scheme.elevated),
        terminal: color_of(scheme.terminal),
        syntax_keyword: color_of(scheme.syntax_keyword),
        syntax_string: color_of(scheme.syntax_string),
        syntax_number: color_of(scheme.syntax_number),
        syntax_type: color_of(scheme.syntax_type),
        syntax_function: color_of(scheme.syntax_function),
        server: scheme.server.map(color_of),
        light: scheme.is_light(),
    }
}

const CHROME_ACCENT_LIFT: f32 = 0.25;

/// The palette of the header and the menu, which stay dark in the light theme too. High contrast keeps its own.
pub fn chrome(palette: &Palette) -> Palette {
    if palette.bg == Color::BLACK {
        return *palette;
    }
    let grey = |red, green, blue| Color::from_rgb8(red, green, blue);
    // Ground, hover, selected.
    let (ground, hover, chosen) = if palette.light {
        (grey(0x25, 0x24, 0x23), grey(0x3b, 0x3a, 0x39), grey(0x48, 0x46, 0x44))
    } else {
        (grey(0x18, 0x17, 0x16), grey(0x2a, 0x29, 0x28), grey(0x35, 0x34, 0x33))
    };
    let text = grey(0xf3, 0xf2, 0xf1);
    Palette {
        window: ground,
        bg: ground,
        surface: ground,
        elevated: hover,
        raised: hover,
        row_focus: chosen,
        row_focus_inactive: hover,
        line: chosen,
        fg: text,
        fg_bright: text,
        fg_focus: text,
        fg_muted: grey(0xc8, 0xc6, 0xc4),
        fg_dim: grey(0xb3, 0xb0, 0xad),
        accent: mix(palette.accent, Color::WHITE, CHROME_ACCENT_LIFT),
        light: false,
        ..*palette
    }
}

pub mod ansi;

pub fn server_color(color: ServerColor, palette: &Palette) -> Color {
    palette.server[color as usize]
}

#[cfg(test)]
mod tests;
