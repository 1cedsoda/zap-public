use super::*;

#[test]
fn reads_exact_millimeters() {
    assert_eq!(parse_nm("1.27"), Some(Nm(1_270_000)));
    assert_eq!(parse_nm("-0.000001"), Some(Nm(-1)));
    assert_eq!(parse_nm("12"), Some(Nm(12_000_000)));
    assert_eq!(parse_nm(".5"), Some(Nm(500_000)));
    assert_eq!(parse_nm("0.0000005"), Some(Nm(1)));
    assert_eq!(parse_nm("-0.0000005"), Some(Nm(-1)));
    assert_eq!(parse_nm("1e3"), None);
    assert_eq!(parse_nm("-"), None);
}

#[test]
fn writes_shortest_decimals() {
    assert_eq!(kicad_mm(Nm(1_270_000)), "1.27");
    assert_eq!(kicad_mm(Nm(-500_000)), "-0.5");
    assert_eq!(zap_mm(Nm(-1)), "-0.000001mm");
    assert_eq!(zap_deg(Angle(90_000_000)), "90deg");
    assert_eq!(kicad_deg(Angle(-22_500_000)), "-22.5");
}
