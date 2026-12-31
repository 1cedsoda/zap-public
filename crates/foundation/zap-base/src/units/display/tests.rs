use crate::num::{Decimal, Interval, Limits};

use super::{DisplayOptions, format_dim, format_quantity, format_range};
use crate::units::{Dim, Quantity, ResolvedUnit, UnitTable};

fn table() -> UnitTable {
    UnitTable::standard()
}

fn lit(value: &str, suffix: &str) -> (Quantity, ResolvedUnit) {
    let t = table();
    let resolved = t.resolve(suffix).unwrap();
    let q = t.quantity(Decimal::parse(value).unwrap(), suffix).unwrap();
    (q, resolved)
}

/// A literal shown with the unit it was written in.
fn written(value: &str, suffix: &str) -> String {
    let (q, unit) = lit(value, suffix);
    format_quantity(&q, &table(), Some(&unit), &DisplayOptions::default())
}

fn written_ascii(value: &str, suffix: &str) -> String {
    let (q, unit) = lit(value, suffix);
    format_quantity(&q, &table(), Some(&unit), &DisplayOptions::ascii())
}

/// A computed quantity, shown in the preferred unit of its dimension.
fn show(dim: Dim, si: impl Into<Limits>) -> String {
    format_quantity(
        &Quantity { dim, si: si.into() },
        &table(),
        None,
        &DisplayOptions::default(),
    )
}

fn show_ascii(dim: Dim, si: impl Into<Limits>) -> String {
    format_quantity(
        &Quantity { dim, si: si.into() },
        &table(),
        None,
        &DisplayOptions::ascii(),
    )
}

fn scaled(value: &str, suffix: &str, lo: f64, hi: f64) -> Quantity {
    let (q, _) = lit(value, suffix);
    Quantity {
        dim: q.dim,
        si: q.si.mul(&Limits::new(lo, hi)),
    }
}

#[test]
fn points() {
    assert_eq!(written("3.3", "V"), "3.3V");
    assert_eq!(written("10", "k\u{3a9}"), "10k\u{3a9}");
    assert_eq!(written("4.7", "uF"), "4.7\u{b5}F");
    assert_eq!(written_ascii("4.7", "\u{b5}F"), "4.7uF");
    assert_eq!(written_ascii("10", "k\u{3a9}"), "10kOhm");
    assert_eq!(written("100", "nF"), "100nF");
    assert_eq!(written("0", "V"), "0V");
    assert_eq!(written("0", "mm"), "0mm");
    assert_eq!(written("1.5", "kg"), "1.5kg");
    // The written prefix stays while the number reads in [0.1, 1000).
    assert_eq!(written("0.47", "k\u{3a9}"), "0.47k\u{3a9}");
    assert_eq!(written("4700", "pF"), "4.7nF");
}

#[test]
fn float_noise_is_removed() {
    let raw = Interval::new(9899.999999999998, 10100.000000000002);
    assert_eq!(show(Dim::RESISTANCE, raw), "10k\u{3a9} \u{b1} 1%");
    assert_eq!(show_ascii(Dim::RESISTANCE, raw), "10kOhm +- 1%");
    assert_eq!(show(Dim::NONE, Interval::point(0.1 + 0.2)), "0.3");
    assert_eq!(show(Dim::VOLTAGE, Interval::point(1.0 / 3.0)), "333.3mV");
}

#[test]
fn tolerances() {
    let opts = DisplayOptions::default();
    let t = table();
    let r = scaled("10", "k\u{3a9}", 0.99, 1.01);
    assert_eq!(format_quantity(&r, &t, None, &opts), "10k\u{3a9} \u{b1} 1%");
    let r = scaled("10", "k\u{3a9}", 0.9, 1.05);
    assert_eq!(format_quantity(&r, &t, None, &opts), "10k\u{3a9} +5% -10%");
    let c = scaled("100", "nF", 0.8, 1.2);
    assert_eq!(format_quantity(&c, &t, None, &opts), "100nF \u{b1} 20%");
    let v = scaled("3.3", "V", 0.95, 1.05);
    assert_eq!(format_quantity(&v, &t, None, &opts), "3.3V \u{b1} 5%");
    let v = scaled("-5", "V", 0.9, 1.1);
    assert_eq!(format_quantity(&v, &t, None, &opts), "-5V \u{b1} 10%");
}

/// A known nominal is used where the shortest value inside the range is not it (here at an end).
#[test]
fn tolerances_around_a_nominal() {
    let opts = DisplayOptions::default();
    let t = table();
    let v = scaled("5", "V", 1.0, 1.1);
    assert_eq!(format_quantity(&v, &t, None, &opts), "5V .. 5.5V");
    let (five, _) = lit("5", "V");
    assert_eq!(format_range(&v, Some(&five), &t, None, &opts), "5V +10% -0%");
    let r = scaled("10", "k\u{3a9}", 0.99, 1.01);
    let (ten, _) = lit("10", "k\u{3a9}");
    assert_eq!(
        format_range(&r, Some(&ten), &t, None, &opts),
        "10k\u{3a9} \u{b1} 1%"
    );
    // A nominal of another dimension, or outside the range, is not used.
    let (amp, _) = lit("10", "A");
    assert_eq!(
        format_range(&r, Some(&amp), &t, None, &opts),
        "10k\u{3a9} \u{b1} 1%"
    );
    let (eight, _) = lit("4", "V");
    assert_eq!(format_range(&v, Some(&eight), &t, None, &opts), "5V .. 5.5V");
}

#[test]
fn ranges() {
    assert_eq!(show(Dim::VOLTAGE, Interval::new(4.5, 5.6)), "4.5V .. 5.6V");
    assert_eq!(show(Dim::VOLTAGE, Interval::new(3.0, 5.0)), "3V .. 5V");
    assert_eq!(show(Dim::VOLTAGE, Interval::new(-5.0, -1.0)), "-5V .. -1V");
    assert_eq!(show(Dim::VOLTAGE, Interval::new(0.0, 5.0)), "0V .. 5V");
    assert_eq!(
        show(Dim::CAPACITANCE, Interval::new(1e-7, 1e-6)),
        "100nF .. 1\u{b5}F"
    );
    // Bounds that would round alike get more digits.
    assert_eq!(
        show(Dim::VOLTAGE, Interval::new(1.00001, 1.00002)),
        "1.00001V .. 1.00002V"
    );
    assert_eq!(
        show(Dim::VOLTAGE, Interval::new(1.0 / 3.0, 2.0 / 3.0)),
        "333.3mV .. 666.7mV"
    );
}

#[test]
fn half_lines_any_and_empty() {
    let (c, _) = lit("100", "nF");
    assert_eq!(
        show(Dim::CAPACITANCE, Interval::at_least(c.si.lo_f64())),
        ">= 100nF"
    );
    assert_eq!(show(Dim::CURRENT, Interval::at_most(3.0)), "<= 3A");
    assert_eq!(show(Dim::CURRENT, Interval::ENTIRE), "any");
    assert_eq!(show(Dim::CURRENT, Interval::EMPTY), "empty");
}

#[test]
fn lengths() {
    let (q, unit) = lit("0.1", "mm");
    let t = table();
    let opts = DisplayOptions::default();
    assert_eq!(format_quantity(&q, &t, Some(&unit), &opts), "0.1mm");
    assert_eq!(format_quantity(&q, &t, None, &opts), "100\u{b5}m");
    let pcb = DisplayOptions::default().with_length_unit("mm");
    assert_eq!(format_quantity(&q, &t, None, &pcb), "0.1mm");
    let (mil, mil_unit) = lit("10", "mil");
    assert_eq!(format_quantity(&mil, &t, None, &pcb), "0.254mm");
    assert_eq!(format_quantity(&mil, &t, Some(&mil_unit), &opts), "10mil");
    let um = pcb.clone().with_length_unit("um");
    assert_eq!(format_quantity(&q, &t, None, &um), "100\u{b5}m");
    let um_ascii = DisplayOptions {
        length_unit: um.length_unit.clone(),
        ..DisplayOptions::ascii()
    };
    assert_eq!(format_quantity(&q, &t, None, &um_ascii), "100um");
    let mut prefers_mil = table();
    prefers_mil.prefer_unit("mil").unwrap();
    assert_eq!(format_quantity(&mil, &prefers_mil, None, &opts), "10mil");
}

#[test]
fn offsets_and_angles() {
    assert_eq!(written("25", "\u{b0}C"), "25\u{b0}C");
    assert_eq!(written_ascii("25", "degC"), "25degC");
    assert_eq!(written("-40", "degC"), "-40\u{b0}C");
    let (k, _) = lit("25", "degC");
    assert_eq!(show(Dim::TEMPERATURE, k.si), "298.2K");
    let (a, _) = lit("90", "deg");
    assert_eq!(show(Dim::ANGLE, a.si), "90\u{b0}");
    assert_eq!(show_ascii(Dim::ANGLE, a.si), "90deg");
}

#[test]
fn extremes() {
    assert_eq!(show(Dim::RESISTANCE, Interval::point(1e15)), "1e15\u{3a9}");
    assert_eq!(show(Dim::FREQUENCY, Interval::point(2.2e9)), "2.2GHz");
    assert_eq!(show(Dim::CAPACITANCE, Interval::point(1.5e-12)), "1.5pF");
    assert_eq!(show(Dim::CAPACITANCE, Interval::point(1e-18)), "1e-18F");
    assert_eq!(show(Dim::NONE, Interval::point(1e20)), "1e20");
    assert_eq!(show(Dim::VOLTAGE, Interval::point(-0.0033)), "-3.3mV");
}

#[test]
fn ratios() {
    assert_eq!(show(Dim::NONE, Interval::new(0.48, 0.52)), "0.48 .. 0.52");
    let (p, percent) = lit("5", "%");
    let t = table();
    let opts = DisplayOptions::default();
    assert_eq!(format_quantity(&p, &t, Some(&percent), &opts), "5%");
    assert_eq!(format_quantity(&p, &t, None, &opts), "0.05");
    let band = Quantity {
        dim: Dim::NONE,
        si: Limits::new(0.48, 0.52),
    };
    assert_eq!(format_quantity(&band, &t, Some(&percent), &opts), "48% .. 52%");
    let (ppm, ppm_unit) = lit("50", "ppm");
    assert_eq!(format_quantity(&ppm, &t, Some(&ppm_unit), &opts), "50ppm");
    let deviation = Quantity {
        dim: Dim::NONE,
        si: Limits::new(-0.02, 0.02),
    };
    assert_eq!(
        format_quantity(&deviation, &t, Some(&percent), &opts),
        "\u{b1} 2%"
    );
    assert_eq!(
        format_quantity(&deviation, &t, Some(&percent), &DisplayOptions::ascii()),
        "+- 2%"
    );
    assert_eq!(format_quantity(&deviation, &t, None, &opts), "-0.02 .. 0.02");
}

#[test]
fn derived_units() {
    let slew = Dim::VOLTAGE.div(Dim::TIME);
    assert_eq!(show(slew, Interval::point(1e6)), "1V/\u{b5}s");
    assert_eq!(show_ascii(slew, Interval::point(1e6)), "1V/us");
    assert_eq!(show(slew, Interval::point(2.0)), "2V/s");
    assert_eq!(show(slew, Interval::point(1e-3)), "1mV/s");
    let resistivity = Dim::RESISTANCE.mul(Dim::LENGTH);
    assert_eq!(show(resistivity, Interval::point(1.7e-8)), "17n\u{3a9}\u{b7}m");
    assert_eq!(show_ascii(resistivity, Interval::point(1.7e-8)), "17nOhm*m");
    assert_eq!(show(Dim::LENGTH.powi(2), Interval::point(2.0)), "2m^2");
    let odd = Dim::si(1, 1, -4, -1);
    assert_eq!(show(odd, Interval::point(1.0)), "1m\u{b7}kg/(s^4\u{b7}A)");
    assert_eq!(show_ascii(odd, Interval::point(1.0)), "1m*kg/(s^4*A)");
}

#[test]
fn dimensions() {
    let t = table();
    let opts = DisplayOptions::default();
    assert_eq!(format_dim(Dim::RESISTANCE, &t, &opts), "Resistance");
    assert_eq!(format_dim(Dim::NONE, &t, &opts), "Ratio");
    assert_eq!(format_dim(Dim::VOLTAGE.div(Dim::TIME), &t, &opts), "V/s");
    let empty = UnitTable::empty();
    assert_eq!(
        format_dim(Dim::VOLTAGE, &empty, &opts),
        "m^2\u{b7}kg/(s^3\u{b7}A)"
    );
    assert_eq!(format_dim(Dim::NONE, &empty, &opts), "1");
    let mut named = UnitTable::empty();
    named.declare_dim_name("Speed", Dim::LENGTH.div(Dim::TIME));
    named.declare_dim_name("Velocity", Dim::LENGTH.div(Dim::TIME));
    assert_eq!(format_dim(Dim::LENGTH.div(Dim::TIME), &named, &opts), "Speed");
}

#[test]
fn deterministic() {
    let r = scaled("10", "k\u{3a9}", 0.99, 1.01);
    let a = format_quantity(&r, &table(), None, &DisplayOptions::default());
    let b = format_quantity(&r, &table(), None, &DisplayOptions::default());
    assert_eq!(a, b);
}

/// An empty table with these units, each without prefixes and offset.
fn custom(units: &[(&str, Dim, Decimal)]) -> UnitTable {
    let mut t = UnitTable::empty();
    for (symbol, dim, scale) in units {
        t.declare_unit(crate::units::UnitDef::new(symbol, symbol, *dim, *scale, None))
            .unwrap();
    }
    t
}

fn dim_in(t: &UnitTable, dim: Dim) -> String {
    format_dim(dim, t, &DisplayOptions::default())
}

#[test]
fn products_use_only_coherent_units() {
    let t = custom(&[
        ("aa", Dim::LENGTH, Decimal::new(2, 0)),
        ("ab", Dim::LENGTH, Decimal::ONE),
    ]);
    assert_eq!(
        t.preferred_unit(Dim::LENGTH).map(|u| u.symbol.as_str()),
        Some("ab")
    );
    assert_eq!(dim_in(&t, Dim::LENGTH.powi(2)), "ab^2");
}

#[test]
fn only_the_gram_becomes_the_kilogram() {
    let milli = Decimal::new(1, 3);
    let t = custom(&[
        ("aa", Dim::LENGTH, milli),
        ("ab", Dim::LENGTH, Decimal::ONE),
        ("g", Dim::MASS, milli),
    ]);
    assert_eq!(dim_in(&t, Dim::MASS.mul(Dim::LENGTH)), "kg\u{b7}ab");
}

#[test]
fn products_use_the_most_preferred_unit_of_a_dimension() {
    let t = custom(&[
        ("aa", Dim::LENGTH, Decimal::ONE),
        ("m", Dim::LENGTH, Decimal::ONE),
        ("zz", Dim::LENGTH, Decimal::ONE),
    ]);
    assert_eq!(dim_in(&t, Dim::LENGTH.powi(2)), "m^2");
}

#[test]
fn equally_ranked_reciprocals_both_stay_and_the_first_wins_a_tie() {
    let t = custom(&[
        ("aa", Dim::LENGTH, Decimal::ONE),
        ("ab", Dim::LENGTH.powi(-1), Decimal::ONE),
    ]);
    assert_eq!(dim_in(&t, Dim::LENGTH.powi(2)), "aa^2");
}

#[test]
fn a_factor_is_not_paired_with_itself() {
    assert_eq!(dim_in(&table(), Dim::LENGTH.powi(4)), "m^4");
}

#[test]
fn single_units_take_negative_powers() {
    assert_eq!(dim_in(&table(), Dim::VOLTAGE.powi(-2)), "V^-2");
    assert_eq!(dim_in(&table(), Dim::VOLTAGE.powi(-3)), "V^-3");
}

#[test]
fn a_small_value_without_a_prefixable_numerator_prefixes_the_denominator() {
    let diffusivity = Dim::LENGTH.powi(2).div(Dim::TIME);
    assert_eq!(show(diffusivity, Interval::point(1e-3)), "1m^2/ks");
}

#[test]
fn product_units_get_tolerances() {
    let slew = Dim::VOLTAGE.div(Dim::TIME);
    assert_eq!(show(slew, Interval::new(0.99e6, 1.01e6)), "1V/\u{b5}s \u{b1} 1%");
}

#[test]
fn a_unit_spelled_like_a_prefix_stays() {
    let t = custom(&[("u", Dim::LENGTH, Decimal::ONE)]);
    assert_eq!(dim_in(&t, Dim::LENGTH), "u");
}

#[test]
fn prefix_spelling_follows_the_options() {
    let mut t = UnitTable::empty();
    t.declare_prefixes(
        "Greek",
        vec![
            crate::units::Prefix::new("x", 3),
            crate::units::Prefix::new("\u{3be}", 3),
        ],
    )
    .unwrap();
    t.declare_unit(crate::units::UnitDef::new(
        "zz",
        "zz",
        Dim::LENGTH,
        Decimal::ONE,
        Some("Greek"),
    ))
    .unwrap();
    let q = Quantity {
        dim: Dim::LENGTH,
        si: Limits::point(2000.0),
    };
    assert_eq!(
        format_quantity(&q, &t, None, &DisplayOptions::default()),
        "2\u{3be}zz"
    );
    assert_eq!(format_quantity(&q, &t, None, &DisplayOptions::ascii()), "2xzz");
}

#[test]
fn tolerances_stay_below_one_hundred_percent() {
    let values: Vec<f64> = (-20..=300).map(|k| f64::from(k) / 20.0).collect();
    for (i, &lo) in values.iter().enumerate() {
        for &hi in &values[i + 1..] {
            let text = show(Dim::VOLTAGE, Interval::new(lo, hi));
            for part in text.split('%').filter(|p| !p.is_empty()) {
                let Some(start) = part.rfind(['+', '-', ' ']) else {
                    continue;
                };
                if let Ok(percent) = part[start + 1..].parse::<f64>() {
                    assert!(percent < 100.0, "{lo} .. {hi} shows as {text}");
                }
            }
        }
    }
}
