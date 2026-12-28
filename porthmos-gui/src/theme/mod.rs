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

pub mod ansi;

pub fn server_color(color: ServerColor, palette: &Palette) -> Color {
    palette.server[color as usize]
}

#[cfg(test)]
mod tests;
