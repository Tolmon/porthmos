use porthmos_core::theme::{Rgb, ThemeBase};

use super::*;

#[test]
fn the_dark_scheme_has_these_values() {
    let scheme = ColorScheme::dark();

    assert_eq!(scheme.bg, Rgb(0x25, 0x24, 0x23));
    assert_eq!(scheme.fg_bright, Rgb(0xfa, 0xf9, 0xf8));
    assert_eq!(scheme.fg_focus, Rgb(0xff, 0xff, 0xff));
    assert_eq!(scheme.fg, Rgb(0xe1, 0xdf, 0xdd));
    assert_eq!(scheme.fg_muted, Rgb(0xc8, 0xc6, 0xc4));
    assert_eq!(scheme.fg_dim, Rgb(0xb3, 0xb0, 0xad));
    assert_eq!(scheme.line, Rgb(0x42, 0x40, 0x3f));
    assert_eq!(scheme.line_strong, Rgb(0x8a, 0x88, 0x86));
    assert_eq!(scheme.row_focus, Rgb(0x21, 0x3c, 0x55));
    assert_eq!(scheme.row_focus_inactive, Rgb(0x34, 0x33, 0x32));
    assert_eq!(scheme.surface, Rgb(0x2e, 0x2d, 0x2c));
    assert_eq!(scheme.accent, Rgb(0x62, 0xac, 0xec));
    assert_eq!(scheme.ok, Rgb(0x6c, 0xcb, 0x5f));
    assert_eq!(scheme.ok_dim, Rgb(0x5f, 0xb8, 0x54));
    assert_eq!(scheme.err, Rgb(0xf5, 0x82, 0x8b));
    assert_eq!(scheme.idle, Rgb(0x8a, 0x88, 0x86));
    assert_eq!(scheme.paused, Rgb(0xb3, 0xb0, 0xad));
    assert_eq!(scheme.inactive_file, Rgb(0xb3, 0xb0, 0xad));
    assert_eq!(scheme.inactive_dir, Rgb(0xc8, 0xc6, 0xc4));
    assert_eq!(scheme.warn, Rgb(0xf2, 0xc6, 0x61));
    assert_eq!(scheme.info, Rgb(0x56, 0xbf, 0xdc));
    assert_eq!(scheme.raised, Rgb(0x2e, 0x2d, 0x2c));
    assert_eq!(scheme.elevated, Rgb(0x2e, 0x2d, 0x2c));
    assert_eq!(scheme.terminal, Rgb(0x1f, 0x1e, 0x1d));
    assert_eq!(scheme.syntax_keyword, Rgb(0xc4, 0xa3, 0xdd));
    assert_eq!(scheme.syntax_string, Rgb(0xa5, 0xc5, 0x8a));
    assert_eq!(scheme.syntax_number, Rgb(0xd9, 0xa0, 0x7c));
    assert_eq!(scheme.syntax_type, Rgb(0x7f, 0xc4, 0xc4));
    assert_eq!(scheme.syntax_function, Rgb(0x8f, 0xb4, 0xe8));
}

#[test]
fn the_syntax_colours_are_distinct_in_every_scheme() {
    for base in [ThemeBase::Dark, ThemeBase::HighContrast, ThemeBase::Light] {
        let scheme = ColorScheme::for_base(base, false);
        let mut colours = [
            scheme.warn,
            scheme.syntax_keyword,
            scheme.syntax_string,
            scheme.syntax_number,
            scheme.syntax_type,
            scheme.syntax_function,
        ]
        .map(|rgb| (rgb.0, rgb.1, rgb.2))
        .to_vec();
        colours.sort_unstable();
        colours.dedup();
        assert_eq!(colours.len(), 6, "{base:?}");
    }
}

#[test]
fn every_role_name_is_settable_and_listed_once() {
    let mut scheme = ColorScheme::dark();
    let mut seen = std::collections::HashSet::new();

    assert_eq!(ColorScheme::ROLES.len(), 30);
    for role in ColorScheme::ROLES {
        assert!(seen.insert(role), "{role} is listed twice");
        assert!(scheme.role_mut(role).is_some(), "{role} cannot be set");
    }
}

#[test]
fn a_custom_accent_replaces_only_the_accent() {
    let custom = Rgb(0x10, 0x20, 0x30);

    let scheme = ColorScheme::dark().with_accent(Some(custom));

    assert_eq!(scheme.accent, custom);
    assert_eq!(ColorScheme { accent: ColorScheme::dark().accent, ..scheme }, ColorScheme::dark());
}

#[test]
fn no_accent_keeps_the_default() {
    assert_eq!(ColorScheme::dark().with_accent(None), ColorScheme::dark());
}

const TEXT: f64 = 4.5;
const BORDER: f64 = 1.45;
const SEPARATOR: f64 = 1.2;
const GRAPHIC: f64 = 2.0;
const SELECTION: f64 = 1.15;
const INACTIVE_SELECTION: f64 = 1.15;

fn text_roles(scheme: &ColorScheme) -> [(&'static str, Rgb); 19] {
    [
        ("fg_bright", scheme.fg_bright),
        ("fg_focus", scheme.fg_focus),
        ("fg", scheme.fg),
        ("fg_muted", scheme.fg_muted),
        ("fg_dim", scheme.fg_dim),
        ("accent", scheme.accent),
        ("ok", scheme.ok),
        ("ok_dim", scheme.ok_dim),
        ("err", scheme.err),
        ("paused", scheme.paused),
        ("inactive_file", scheme.inactive_file),
        ("inactive_dir", scheme.inactive_dir),
        ("warn", scheme.warn),
        ("info", scheme.info),
        ("syntax_keyword", scheme.syntax_keyword),
        ("syntax_string", scheme.syntax_string),
        ("syntax_number", scheme.syntax_number),
        ("syntax_type", scheme.syntax_type),
        ("syntax_function", scheme.syntax_function),
    ]
}

fn assert_readable(scheme: &ColorScheme) {
    let grounds = [
        ("window", scheme.window),
        ("bg", scheme.bg),
        ("surface", scheme.surface),
        ("row_focus", scheme.row_focus),
        ("row_focus_inactive", scheme.row_focus_inactive),
    ];
    for (role, colour) in text_roles(scheme) {
        for (ground_name, ground) in grounds {
            let ratio = colour.contrast(ground);
            assert!(ratio >= TEXT, "{role} on {ground_name} is {ratio:.2}:1, needs {TEXT}:1");
        }
    }
}

fn assert_visible(scheme: &ColorScheme) {
    let checks = [
        ("line", scheme.line, SEPARATOR),
        ("line_strong", scheme.line_strong, BORDER),
        ("idle", scheme.idle, GRAPHIC),
        ("row_focus", scheme.row_focus, SELECTION),
        ("row_focus_inactive", scheme.row_focus_inactive, INACTIVE_SELECTION),
    ];
    for (role, colour, needed) in checks {
        let ratio = colour.contrast(scheme.bg);
        assert!(ratio >= needed, "{role} against bg is {ratio:.2}:1, needs {needed}:1");
    }
}

#[test]
fn every_text_colour_of_the_dark_scheme_is_readable_on_every_ground() {
    assert_readable(&ColorScheme::dark());
}

#[test]
fn the_lines_graphics_and_selection_of_the_dark_scheme_can_be_seen() {
    assert_visible(&ColorScheme::dark());
}

#[test]
fn the_dark_text_ladder_gets_dimmer_step_by_step() {
    let scheme = ColorScheme::dark();
    let ladder = [scheme.fg_focus, scheme.fg_bright, scheme.fg, scheme.fg_muted, scheme.fg_dim];

    for pair in ladder.windows(2) {
        assert!(pair[0].contrast(scheme.bg) > pair[1].contrast(scheme.bg), "{pair:?}");
    }
}

#[test]
fn the_selected_row_is_more_visible_in_the_active_panel_than_in_the_other() {
    let scheme = ColorScheme::dark();

    assert!(scheme.row_focus.contrast(scheme.bg) > scheme.row_focus_inactive.contrast(scheme.bg));
}

const STRONG_TEXT: f64 = 7.0;

fn assert_text_at_least(scheme: &ColorScheme, needed: f64) {
    let grounds = [scheme.window, scheme.bg, scheme.surface, scheme.row_focus, scheme.row_focus_inactive];
    for (role, colour) in text_roles(scheme) {
        for ground in grounds {
            let ratio = colour.contrast(ground);
            assert!(ratio >= needed, "{role} on {ground:?} is {ratio:.2}:1, needs {needed}:1");
        }
    }
}

fn assert_ladder(scheme: &ColorScheme) {
    let ladder = [scheme.fg_focus, scheme.fg_bright, scheme.fg, scheme.fg_muted, scheme.fg_dim];
    for pair in ladder.windows(2) {
        assert!(pair[0].contrast(scheme.bg) > pair[1].contrast(scheme.bg), "{pair:?}");
    }
}

#[test]
fn every_text_colour_of_the_high_contrast_scheme_reaches_seven_to_one_on_every_ground() {
    assert_text_at_least(&ColorScheme::high_contrast(), STRONG_TEXT);
}

#[test]
fn the_high_contrast_lines_are_clearer_than_the_dark_ones() {
    let (dark, strong) = (ColorScheme::dark(), ColorScheme::high_contrast());

    assert!(strong.line.contrast(strong.bg) >= 3.0);
    assert!(strong.line_strong.contrast(strong.bg) >= 7.0);
    assert!(strong.idle.contrast(strong.bg) >= 3.0);
    assert!(strong.row_focus.contrast(strong.bg) >= 1.5);
    assert!(strong.row_focus_inactive.contrast(strong.bg) >= 1.3);
    assert!(strong.line.contrast(strong.bg) > dark.line.contrast(dark.bg));
    assert!(strong.line_strong.contrast(strong.bg) > dark.line_strong.contrast(dark.bg));
}

#[test]
fn the_high_contrast_text_ladder_gets_dimmer_step_by_step() {
    assert_ladder(&ColorScheme::high_contrast());
}

#[test]
fn the_high_contrast_selected_row_is_more_visible_in_the_active_panel() {
    let scheme = ColorScheme::high_contrast();

    assert!(scheme.row_focus.contrast(scheme.bg) > scheme.row_focus_inactive.contrast(scheme.bg));
}

#[test]
fn every_text_colour_of_the_light_scheme_is_readable_on_every_ground() {
    assert_text_at_least(&ColorScheme::light(), TEXT);
}

#[test]
fn the_lines_graphics_and_selection_of_the_light_scheme_can_be_seen() {
    let scheme = ColorScheme::light();
    let checks = [
        ("line", scheme.line, SEPARATOR),
        ("line_strong", scheme.line_strong, BORDER),
        ("idle", scheme.idle, GRAPHIC),
        ("row_focus", scheme.row_focus, SELECTION),
        ("row_focus_inactive", scheme.row_focus_inactive, INACTIVE_SELECTION),
    ];
    for (role, colour, needed) in checks {
        let ratio = colour.contrast(scheme.bg);
        assert!(ratio >= needed, "{role} against bg is {ratio:.2}:1, needs {needed}:1");
    }
}

#[test]
fn the_light_text_ladder_gets_dimmer_step_by_step() {
    assert_ladder(&ColorScheme::light());
}

#[test]
fn the_light_selected_row_is_more_visible_in_the_active_panel() {
    let scheme = ColorScheme::light();

    assert!(scheme.row_focus.contrast(scheme.bg) > scheme.row_focus_inactive.contrast(scheme.bg));
}

#[test]
fn the_light_scheme_has_a_light_ground_and_the_dark_ones_a_dark_ground() {
    let light = ColorScheme::light();
    let white = Rgb(255, 255, 255);

    assert!(light.bg.contrast(white) < 1.2);
    assert!(ColorScheme::dark().bg.contrast(white) > 12.0);
    assert!(ColorScheme::high_contrast().bg.contrast(Rgb(0, 0, 0)) < 1.2);
}

#[test]
fn the_three_schemes_differ_in_every_ground_that_matters() {
    let all = [
        ColorScheme::for_base(ThemeBase::Dark, false),
        ColorScheme::for_base(ThemeBase::HighContrast, false),
        ColorScheme::for_base(ThemeBase::Light, false),
    ];

    assert_ne!(all[0], all[1]);
    assert_ne!(all[0], all[2]);
    assert_ne!(all[1], all[2]);
}

#[test]
fn the_default_base_follows_the_system_and_is_dark_until_told_otherwise() {
    assert_eq!(ThemeBase::default(), ThemeBase::System);
    assert_eq!(ColorScheme::for_base(ThemeBase::System, true), ColorScheme::light());
    assert_eq!(ColorScheme::for_base(ThemeBase::default(), false), ColorScheme::default());
}

#[test]
fn every_role_of_every_scheme_survives_the_indexed_mapping_without_colliding_in_the_text_ladder() {
    for base in [ThemeBase::Dark, ThemeBase::HighContrast, ThemeBase::Light] {
        let scheme = ColorScheme::for_base(base, false);
        let ladder = [scheme.fg_focus, scheme.fg_bright, scheme.fg, scheme.fg_muted, scheme.fg_dim];
        let indexes: Vec<u8> = ladder.iter().map(|rgb| rgb.nearest_indexed()).collect();
        let mut unique = indexes.clone();
        unique.sort_unstable();
        unique.dedup();
        assert!(unique.len() >= 4, "{base:?}: {indexes:?}");
    }
}

#[test]
fn only_the_light_scheme_counts_as_light() {
    assert!(ColorScheme::light().is_light());
    assert!(!ColorScheme::dark().is_light());
    assert!(!ColorScheme::high_contrast().is_light());
}

#[test]
fn a_scheme_is_light_when_its_background_is_nearer_to_white_than_to_black() {
    let on = |bg| ColorScheme { bg, ..ColorScheme::dark() }.is_light();

    assert!(on(Rgb(0xff, 0xff, 0xff)));
    assert!(on(Rgb(0xc0, 0xc0, 0xc0)));
    assert!(!on(Rgb(0x00, 0x00, 0x00)));
    assert!(!on(Rgb(0x30, 0x30, 0x40)));
}

#[test]
fn the_status_bar_ground_is_the_raised_grey_of_the_design() {
    assert_eq!(ColorScheme::dark().window, Rgb(0x2e, 0x2d, 0x2c));
    assert_eq!(ColorScheme::light().window, Rgb(0xf3, 0xf2, 0xf1));
    assert_eq!(ColorScheme::high_contrast().window, Rgb(0x00, 0x00, 0x00));
}

#[test]
fn server_colours_read_on_every_scheme() {
    for scheme in [ColorScheme::dark(), ColorScheme::light(), ColorScheme::high_contrast()] {
        for color in scheme.server {
            for behind in [scheme.bg, scheme.surface] {
                assert!(color.contrast(behind) >= 4.5, "{color:?} on {behind:?}");
            }
        }
    }
}

#[test]
fn text_and_the_accent_stay_readable_on_every_ground_of_every_scheme() {
    for base in [ThemeBase::Dark, ThemeBase::HighContrast, ThemeBase::Light] {
        let scheme = ColorScheme::for_base(base, false);
        let grounds = [
            ("bg", scheme.bg),
            ("window", scheme.window),
            ("surface", scheme.surface),
            ("raised", scheme.raised),
            ("elevated", scheme.elevated),
        ];
        for (name, ground) in grounds {
            for (role, text) in [("fg", scheme.fg), ("fg_muted", scheme.fg_muted), ("fg_dim", scheme.fg_dim)] {
                assert!(text.contrast(ground) >= 4.5, "{base:?}: {role} on {name} is {}", text.contrast(ground));
            }
            let accent = scheme.accent.contrast(ground);
            assert!(accent >= 3.0, "{base:?}: accent on {name} is {accent}");
        }
    }
}

#[test]
fn every_offered_accent_stays_readable_on_every_scheme() {
    for scheme in [ColorScheme::dark(), ColorScheme::light(), ColorScheme::high_contrast()] {
        for accent in ACCENT_CHOICES {
            let applied = scheme.with_accent(Some(accent)).accent;
            assert!(applied.contrast(scheme.bg) >= 4.5, "{accent:?} on {:?}", scheme.bg);
        }
    }
}

#[test]
fn an_accent_that_is_not_offered_is_used_as_written() {
    assert_eq!(ColorScheme::light().with_accent(Some(Rgb(250, 250, 250))).accent, Rgb(250, 250, 250));
}

#[test]
fn the_info_colour_reads_on_the_background_of_every_built_in_scheme() {
    for base in [ThemeBase::Dark, ThemeBase::HighContrast, ThemeBase::Light] {
        let scheme = ColorScheme::for_base(base, false);
        let ratio = scheme.info.contrast(scheme.bg);
        assert!(ratio >= TEXT, "{base:?}: info on bg is {ratio:.2}:1, needs {TEXT}:1");
    }
}
