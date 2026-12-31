use super::*;

#[test]
fn millimeters_are_exact_and_short() {
    assert_eq!(mm(Nm(1_250_000)), "1.25");
    assert_eq!(mm(Nm(-500)), "-0.0005");
    assert_eq!(mm(Nm(0)), "0");
    assert_eq!(mm(Nm(1)), "0.000001");
    assert_eq!(mm(Nm(i64::MIN)), "-9223372036854.775808");
    assert_eq!(degrees(Angle(22_500_000)), "22.5");
}

#[test]
fn gerber_fields_escape_separators() {
    assert_eq!(gerber_field("a,b*c%d\\e"), "a\\u002Cb\\u002Ac\\u0025d\\u005Ce");
    assert_eq!(gerber_field("bar.data[0]"), "bar.data[0]");
}

#[test]
fn json_and_csv_quote() {
    assert_eq!(json_str("a\"b\\\n"), "\"a\\\"b\\\\\\n\"");
    assert_eq!(csv("4.7\"k"), "\"4.7\"\"k\"");
}
