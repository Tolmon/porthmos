use super::*;

#[test]
fn a_gap_in_the_data_is_not_joined_over() {
    let points = [(0.0, 1.0), (1.0, 2.0), (5.0, 3.0), (6.0, 4.0), (20.0, 5.0)];
    let lengths: Vec<usize> = runs(&points, 2.0).map(<[_]>::len).collect();
    assert_eq!(lengths, [2, 2, 1]);
    assert_eq!(runs(&[], 2.0).count(), 0);
}

#[test]
fn the_pointer_reads_the_nearest_point_of_any_line() {
    let line = |points: &[(f64, f64)]| Line { color: Color::BLACK, points: points.to_vec() };
    let lines = [line(&[(0.0, 1.0), (10.0, 1.0)]), line(&[(4.0, 1.0)])];
    assert_eq!(nearest(&lines, 3.0), Some(4.0));
    assert_eq!(nearest(&lines, 9.0), Some(10.0));
    assert_eq!(nearest(&[], 9.0), None);
}

#[test]
fn a_value_outside_the_axes_stays_on_the_plot() {
    let area = plot_area(Size::new(400.0, HEIGHT));
    let corner = place(area, (0.0, 10.0), 100.0, (-5.0, 500.0));
    assert_eq!(corner, Point::new(area.x, area.y));
    let other = place(area, (0.0, 10.0), 100.0, (50.0, -1.0));
    assert_eq!(other, Point::new(area.x + area.width, area.y + area.height));
    // No width of time and no top must not divide by zero.
    assert_eq!(place(area, (3.0, 3.0), 0.0, (3.0, 1.0)), Point::new(area.x, area.y + area.height));
    assert!(plot_area(Size::new(10.0, 0.0)).width >= 0.0);
}
