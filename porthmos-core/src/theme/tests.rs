use super::*;

#[test]
fn rgb_parse_accepts_only_seven_character_hex() {
    assert_eq!(Rgb::parse("#9fb3c8"), Some(Rgb(0x9f, 0xb3, 0xc8)));
    assert_eq!(Rgb::parse("#9FB3C8"), Some(Rgb(0x9f, 0xb3, 0xc8)));
    for bad in ["9fb3c8", "#9fb3c", "#9fb3c8f", "#gggggg", "", "#", "red", "#9fb3c8 "] {
        assert_eq!(Rgb::parse(bad), None, "{bad:?}");
    }
}

#[test]
fn nearest_indexed_maps_into_the_colour_cube_and_the_grey_ramp() {
    assert_eq!(Rgb(0, 0, 0).nearest_indexed(), 16);
    assert_eq!(Rgb(255, 255, 255).nearest_indexed(), 231);
    assert_eq!(Rgb(255, 0, 0).nearest_indexed(), 196);
    assert_eq!(Rgb(0x1c, 0x1c, 0x1c).nearest_indexed(), 234);
    assert_eq!(Rgb(0x6e, 0x6e, 0x6e).nearest_indexed(), 242);
}

#[test]
fn nearest_indexed_matches_the_xterm_palette_at_saturated_and_boundary_inputs() {
    let expected = [
        (Rgb(255, 0, 255), 201),
        (Rgb(0, 255, 0), 46),
        (Rgb(0, 0, 255), 21),
        (Rgb(255, 255, 0), 226),
        (Rgb(0, 255, 255), 51),
        (Rgb(95, 95, 95), 59),
        (Rgb(135, 135, 135), 102),
        (Rgb(3, 3, 3), 16),
        (Rgb(4, 4, 4), 16),
        (Rgb(5, 5, 5), 232),
        (Rgb(8, 8, 8), 232),
        (Rgb(18, 18, 18), 233),
        (Rgb(48, 48, 48), 236),
        (Rgb(128, 128, 128), 244),
        (Rgb(238, 238, 238), 255),
        (Rgb(47, 255, 0), 46),
        (Rgb(48, 255, 0), 82),
        (Rgb(194, 0, 0), 124),
        (Rgb(196, 0, 0), 160),
    ];

    for (rgb, index) in expected {
        assert_eq!(rgb.nearest_indexed(), index, "{rgb:?}");
    }
}

#[test]
fn nearest_indexed_never_returns_a_system_colour_or_panics() {
    let channel_values = (0..=255u8).step_by(15).chain([1, 94, 95, 96, 254, 255]);
    let channel_values: Vec<u8> = channel_values.collect();

    for red in &channel_values {
        for green in &channel_values {
            for blue in &channel_values {
                let index = Rgb(*red, *green, *blue).nearest_indexed();
                assert!(index >= 16, "{red} {green} {blue} -> {index}");
            }
        }
    }
}

#[test]
fn contrast_is_21_between_black_and_white_and_1_between_equals() {
    assert!((Rgb(0, 0, 0).contrast(Rgb(255, 255, 255)) - 21.0).abs() < 1e-9);
    assert!((Rgb(255, 255, 255).contrast(Rgb(0, 0, 0)) - 21.0).abs() < 1e-9);
    assert!((Rgb(0x70, 0x80, 0x90).contrast(Rgb(0x70, 0x80, 0x90)) - 1.0).abs() < 1e-9);
}

#[test]
fn contrast_matches_the_published_wcag_examples() {
    assert!((Rgb(0x77, 0x77, 0x77).contrast(Rgb(255, 255, 255)) - 4.48).abs() < 0.01);
    assert!((Rgb(0x76, 0x76, 0x76).contrast(Rgb(255, 255, 255)) - 4.54).abs() < 0.01);
}

#[test]
fn base_names_round_trip() {
    for name in ThemeBase::NAMES {
        assert_eq!(ThemeBase::parse(name).map(ThemeBase::name), Some(name));
    }
    assert_eq!(ThemeBase::parse("Dark"), None);
    assert_eq!(ThemeBase::parse(""), None);
}
