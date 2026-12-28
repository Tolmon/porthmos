use super::*;

#[test]
fn off_and_empty_and_zero_mean_no_limit() {
    for text in ["off", "OFF", " off ", "none", "no", "0", "", "  ", "0k", "0M"] {
        assert_eq!(parse_speed_limit(text), Ok(None), "{text:?}");
    }
}

#[test]
fn a_plain_number_is_bytes_per_second() {
    assert_eq!(parse_speed_limit("500"), Ok(Some(500)));
    assert_eq!(parse_speed_limit("1"), Ok(Some(1)));
}

#[test]
fn the_units_are_binary_like_the_sizes_the_screens_show() {
    assert_eq!(parse_speed_limit("500k"), Ok(Some(500 * 1024)));
    assert_eq!(parse_speed_limit("2M"), Ok(Some(2 * 1024 * 1024)));
    assert_eq!(parse_speed_limit("1g"), Ok(Some(1024 * 1024 * 1024)));
}

#[test]
fn a_unit_may_be_followed_by_b_or_a_per_second_suffix_and_spaces() {
    for text in ["2M", "2MB", "2 M", "2 MB/s", "2m/s", " 2Mb/s ", "2mib/s"] {
        assert_eq!(parse_speed_limit(text), Ok(Some(2 * 1024 * 1024)), "{text:?}");
    }
}

#[test]
fn decimals_are_allowed_and_round_down_to_whole_bytes() {
    assert_eq!(parse_speed_limit("1.5M"), Ok(Some(1_572_864)));
    assert_eq!(parse_speed_limit("0.5k"), Ok(Some(512)));
    assert_eq!(parse_speed_limit("1.0000001"), Ok(Some(1)));
}

#[test]
fn nonsense_is_rejected_with_the_text_in_the_message() {
    for text in ["fast", "-5", "1x", "k", "1..5M", "M2", "1 2", "NaN", "inf", "1e3"] {
        let error = parse_speed_limit(text).unwrap_err();
        assert!(error.contains(text.trim()), "{text:?}: {error}");
    }
}

#[test]
fn a_limit_too_large_to_hold_is_rejected() {
    assert!(parse_speed_limit("99999999999999G").is_err());
}

#[test]
fn a_value_below_one_byte_a_second_is_rejected() {
    assert!(parse_speed_limit("0.0001").is_err());
}

#[test]
fn a_limit_is_written_in_the_largest_unit_that_keeps_it_exact() {
    assert_eq!(format_speed_limit(None), "off");
    assert_eq!(format_speed_limit(Some(2 * 1024 * 1024)), "2M");
    assert_eq!(format_speed_limit(Some(512 * 1024)), "512k");
    assert_eq!(format_speed_limit(Some(1024 * 1024 * 1024)), "1G");
    assert_eq!(format_speed_limit(Some(1536)), "1536");
    assert_eq!(format_speed_limit(Some(1500)), "1500");
    assert_eq!(format_speed_limit(Some(1)), "1");
    assert_eq!(format_speed_limit(Some(3 * 1024 * 1024 + 1)), "3145729");
}

#[test]
fn what_is_written_is_read_back_as_the_same_limit() {
    for limit in [None, Some(1), Some(999), Some(1024), Some(1536), Some(2 * 1024 * 1024), Some(u64::MAX / 4)] {
        assert_eq!(parse_speed_limit(&format_speed_limit(limit)), Ok(limit), "{limit:?}");
    }
}

#[test]
fn a_value_below_one_byte_a_second_and_a_value_too_large_say_why() {
    let small = parse_speed_limit("0.5").unwrap_err();
    let large = parse_speed_limit("99999999999999G").unwrap_err();

    assert!(small.contains("at least 1 byte"), "{small}");
    assert!(large.contains("too large"), "{large}");
}

#[test]
fn more_odd_inputs_are_rejected() {
    for text in ["+5", "1_000", "\u{ff15}", "5 k b", "5bb", "ib", "/s", "k/s"] {
        assert!(parse_speed_limit(text).is_err(), "{text:?}");
    }
}

#[test]
fn a_limit_in_force_is_announced_and_no_limit_is_not() {
    assert_eq!(speed_limit_note(None), None);
    assert_eq!(speed_limit_note(Some(512 * 1024)).as_deref(), Some("speed limit 512k"));
    assert_eq!(speed_limit_note(Some(1500)).as_deref(), Some("speed limit 1500"));
}
