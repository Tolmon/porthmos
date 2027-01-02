#![cfg_attr(feature = "fonts", doc = include_str!("../README.md"))]
#![cfg_attr(not(feature = "fonts"), doc = "A theme and widget kit for iced. See the README.")]
#![warn(missing_docs)]

/// Shadows and the look of surfaces that float above the page.
pub mod elevation;
/// The text and monospace fonts.
pub mod font;
/// The colour roles.
pub mod palette;
/// Corner radii.
pub mod radius;
/// Fixed heights and widths of controls, rows and headers.
pub mod size;
/// The spacing scale.
pub mod spacing;
/// Text sizes and ready-made text widgets.
pub mod text;
/// The timing rules of waiting states.
pub mod wait;
mod widget;

#[cfg(feature = "fonts")]
pub use font::fonts;
pub use font::{MONO, SANS, SANS_MEDIUM, SANS_SEMIBOLD, code_mono, set_mono_fonts, terminal_mono};
pub use palette::{Palette, mix};
pub use widget::{button, card, chart, form_row, page_header, spinner, state, status, table, template, text_fit};
