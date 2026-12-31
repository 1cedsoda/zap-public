use super::model::{Range, format_number, parse_number};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn snapping_clamps_and_rounds_to_steps() {
    let r = Range::new(0.0, 100.0, 5.0);
    assert!(close(r.snap(42.0), 40.0));
    assert!(close(r.snap(42.6), 45.0));
    assert!(close(r.snap(-3.0), 0.0));
    assert!(close(r.snap(1000.0), 100.0));
    assert!(close(r.snap(f64::NAN), 0.0));
    let odd = Range::new(1.0, 10.0, 4.0);
    assert!(close(odd.snap(10.0), 9.0), "steps count from min and stay inside");
}

#[test]
fn fraction_and_back() {
    let r = Range::new(-10.0, 10.0, 0.0);
    assert!(close(r.fraction(0.0), 0.5));
    assert!(close(r.at(0.25), -5.0));
    assert!(close(r.at(2.0), 10.0));
    assert!(close(Range::new(3.0, 3.0, 1.0).fraction(3.0), 0.0));
    assert_eq!(Range::new(10.0, 0.0, 1.0), Range::new(0.0, 10.0, 1.0));
}

#[test]
fn stepping() {
    let r = Range::new(0.0, 1.0, 0.1);
    assert!(close(r.step_by(0.5, 1.0), 0.6));
    assert!(close(r.step_by(0.95, 1.0), 1.0));
    assert!(close(r.step_by(0.0, -1.0), 0.0));
    assert!(close(Range::new(0.0, 50.0, 0.0).step_by(0.0, 1.0), 5.0));
}

#[test]
fn number_text() {
    assert_eq!(parse_number(" 1_000 "), Some(1000.0));
    assert_eq!(parse_number("-2.5"), Some(-2.5));
    assert_eq!(parse_number("1e3"), Some(1000.0));
    assert_eq!(parse_number("abc"), None);
    assert_eq!(parse_number(""), None);
    assert_eq!(parse_number("inf"), None);
    assert_eq!(format_number(0.1 + 0.2, 6), "0.3");
    assert_eq!(format_number(2.0, 3), "2");
    assert_eq!(format_number(-0.0001, 2), "0");
}
