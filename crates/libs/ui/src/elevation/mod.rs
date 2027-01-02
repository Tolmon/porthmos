use iced::widget::container;
use iced::{Background, Border, Color, Shadow, Vector};

use crate::palette::Palette;

const DARK_STRENGTH: f32 = 2.5;

/// How far a surface floats above the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Level {
    /// Menus, tooltips and other small popups.
    Elevated,
    /// Dialogs.
    Modal,
}

/// The shadow cast at `level`; stronger on a dark palette.
pub fn shadow(level: Level, palette: &Palette) -> Shadow {
    let (down, blur_radius, alpha) = match level {
        Level::Elevated => (2.0, 6.0, 0.12),
        Level::Modal => (6.0, 18.0, 0.16),
    };
    let strength = if palette.light { 1.0 } else { DARK_STRENGTH };
    Shadow { color: Color::BLACK.scale_alpha(alpha * strength), offset: Vector::new(0.0, down), blur_radius }
}

/// The style of a floating container: elevated background, border and shadow, rounded by `corner`.
pub fn floating(level: Level, corner: f32, palette: &Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette.elevated)),
        border: Border { color: palette.line_strong, width: 1.0, radius: corner.into() },
        shadow: shadow(level, palette),
        ..container::Style::default()
    }
}
