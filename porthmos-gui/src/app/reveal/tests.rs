use super::offset_showing;

#[test]
fn a_field_in_view_is_left_where_it_is() {
    assert_eq!(offset_showing(40.0, 30.0, 0.0, 100.0), None);
}

#[test]
fn a_field_below_or_above_is_brought_to_the_nearer_edge() {
    assert_eq!(offset_showing(150.0, 30.0, 0.0, 100.0), Some(80.0));
    assert_eq!(offset_showing(20.0, 30.0, 80.0, 100.0), Some(20.0));
}
