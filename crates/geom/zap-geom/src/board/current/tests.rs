use super::*;

fn is_near(value: f64, by_hand: f64, share: f64) -> bool {
    (value / by_hand - 1.0).abs() <= share
}

/// By hand, for 1 A and 10 K outside: 0.048 * 10^0.44 = 0.13220, 1 / 0.13220 = 7.564, 7.564^(1 / 0.725) = 16.30 square
/// mils, over 1.378 mil of copper 11.83 mil or 0.3004 mm. Inside, half the factor asks for 2^(1 / 0.725) = 2.601 times that.
#[test]
fn widths_follow_ipc_2221() {
    let width = |a: f64, cooling| width_for(a, Nm(35_000), 10.0, cooling);
    assert_eq!(width(1.0, Cooling::Outside), Nm(310_000));
    assert_eq!(width(1.0, Cooling::Inside), Nm(790_000));
    // 5 A: 37.82^1.3793 = 150.0 square mils, 2.766 mm.
    assert_eq!(width(5.0, Cooling::Outside), Nm(2_770_000));
    // Twice the copper needs half the width.
    assert_eq!(width_for(5.0, Nm(70_000), 10.0, Cooling::Outside), Nm(1_390_000));
}

#[test]
fn rise_and_capacity_are_one_law() {
    let section = 2e-3 * 35e-6;
    for kelvin in [1.0, 10.0, 40.0] {
        let amperes = capacity(section, kelvin, Cooling::Outside);
        assert!(is_near(rise(amperes, section, Cooling::Outside), kelvin, 1e-9));
    }
}

/// By hand: pi * 0.32 mm * 0.02 mm = 0.02011 mm² or 31.16 square mils, 31.16^0.725 = 12.10, times 0.024 * 2.754: 0.80 A.
#[test]
fn a_via_of_a_usual_size_carries_less_than_an_ampere() {
    let section = barrel_section(Nm(300_000));
    assert!(is_near(section, 2.0106e-8, 1e-3), "{section}");
    assert!(is_near(capacity(section, 10.0, Cooling::Inside), 0.80, 0.01));
    let counts = [0.0, 0.5, 1.0, 5.0].map(|a| vias_for(a, Nm(300_000), 10.0));
    assert_eq!(counts, [1, 1, 2, 7]);
}
