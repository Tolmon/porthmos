use super::Rail;
use crate::theme::{ThemeSettings, chrome, palette_for};
use crate::workspace::{HealthSection, Workspace};
use porthmos_feature_settings::theme::ColorScheme;

#[test]
fn every_view_belongs_to_one_menu_entry() {
    for (view, place) in [
        (Workspace::Files, Rail::Files),
        (Workspace::Connections, Rail::Servers),
        (Workspace::Keys, Rail::Servers),
        (Workspace::Health(HealthSection::Ports), Rail::Servers),
        (Workspace::Logs, Rail::Servers),
        (Workspace::Snippets, Rail::Snippets),
        (Workspace::Terminals, Rail::Terminals),
        (Workspace::Transfers, Rail::Transfers),
        (Workspace::Audit, Rail::Transfers),
        (Workspace::Settings, Rail::Settings),
    ] {
        assert_eq!(Rail::of(view), Some(place), "{view:?}");
    }
    assert_eq!(Rail::of(Workspace::Search), None);
}

#[test]
fn every_menu_entry_has_a_title() {
    for rail in Rail::ALL {
        assert!(!rail.title().is_empty() && !rail.title().starts_with("gui."), "{rail:?}");
    }
}

#[test]
fn the_menu_words_are_readable_in_every_scheme() {
    for scheme in [ColorScheme::dark(), ColorScheme::light(), ColorScheme::high_contrast()] {
        let palette = chrome(&palette_for(&ThemeSettings::default().with_scheme(scheme)));
        let rgb = |color: iced::Color| {
            let [r, g, b, _] = color.into_rgba8();
            porthmos_core::theme::Rgb(r, g, b)
        };
        for ground in [palette.window, palette.row_focus, palette.row_focus_inactive] {
            assert!(rgb(palette.fg).contrast(rgb(ground)) >= 4.5, "{ground:?}");
        }
        assert!(rgb(palette.accent).contrast(rgb(palette.window)) >= 3.0);
    }
}
