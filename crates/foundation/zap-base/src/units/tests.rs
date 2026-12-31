use crate::num::{Bound, Decimal, Limits, Nm, Rational};

use super::*;

fn d(text: &str) -> Decimal {
    Decimal::parse(text).unwrap()
}

fn q(value: &str, suffix: &str) -> Quantity {
    UnitTable::standard().quantity(d(value), suffix).unwrap()
}

fn code<T>(result: Result<T, UnitError>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(e) => e.code(),
    }
}

/// The interval is the tightest enclosure of `x`'s decimal: a point or two neighbouring floats around it.
fn tight_around(set: &Limits, x: f64) -> bool {
    let iv = set.enclosure();
    iv.contains(x)
        && (iv.lo().to_bits() == iv.hi().to_bits() || iv.lo().next_up().to_bits() == iv.hi().to_bits())
}

#[test]
fn dimension_arithmetic() {
    assert_eq!(Dim::POWER.div(Dim::CURRENT), Dim::VOLTAGE);
    assert_eq!(Dim::VOLTAGE.div(Dim::CURRENT), Dim::RESISTANCE);
    assert_eq!(Dim::CHARGE.div(Dim::VOLTAGE), Dim::CAPACITANCE);
    assert_eq!(Dim::VOLTAGE.mul(Dim::TIME).div(Dim::CURRENT), Dim::INDUCTANCE);
    assert_eq!(Dim::NONE.div(Dim::RESISTANCE), Dim::CONDUCTANCE);
    assert_eq!(Dim::POWER.mul(Dim::TIME), Dim::ENERGY);
    assert_eq!(Dim::CURRENT.mul(Dim::TIME), Dim::CHARGE);
    assert_eq!(Dim::NONE.div(Dim::TIME), Dim::FREQUENCY);
    assert_eq!(Dim::base(Base::Length), Dim::LENGTH);
    assert_eq!(Dim::base(Base::Angle), Dim::ANGLE);
    assert_eq!(Dim::base(Base::Temperature), Dim::TEMPERATURE);
    assert_eq!(Dim::LENGTH.powi(2), Dim::si(2, 0, 0, 0));
    assert_eq!(Dim::LENGTH.powi(0), Dim::NONE);
    assert!(Dim::RESISTANCE.mul(Dim::CONDUCTANCE).is_none());
    let capacitance = Dim::CURRENT
        .powi(2)
        .mul(Dim::TIME.powi(4))
        .div(Dim::MASS.mul(Dim::LENGTH.powi(2)));
    assert_eq!(capacitance, Dim::CAPACITANCE);
}

#[test]
fn dimension_overflow() {
    let big = Dim::si(100, 0, 0, 0);
    assert_eq!(big.checked_mul(big), None);
    assert_eq!(big.mul(big), Dim::si(127, 0, 0, 0));
    assert_eq!(big.checked_powi(2), None);
    assert_eq!(Dim::si(-100, 0, 0, 0).checked_div(big), None);
    assert_eq!(Dim::LENGTH.checked_powi(3), Some(Dim::si(3, 0, 0, 0)));
}

#[test]
fn electronics_literals() {
    let r = q("10", "kΩ");
    assert_eq!(r.dim, Dim::RESISTANCE);
    assert_eq!(r.si, Limits::point(10_000.0));

    let r_ascii = q("10", "kOhm");
    assert_eq!(r_ascii.dim, Dim::RESISTANCE);
    assert_eq!(r_ascii.si, r.si);
    assert_eq!(q("10", "k\u{2126}").si, r.si);

    let c = q("4.7", "uF");
    assert_eq!(c.dim, Dim::CAPACITANCE);
    assert!(tight_around(&c.si, 4.7e-6));
    assert_eq!(q("4.7", "\u{b5}F").si, c.si);
    assert_eq!(q("4.7", "\u{3bc}F").si, c.si);

    let len = q("0.1", "mm");
    assert_eq!(len.dim, Dim::LENGTH);
    assert!(tight_around(&len.si, 1e-4));

    let v = q("3.3", "V");
    assert_eq!(v.dim, Dim::VOLTAGE);
    assert!(tight_around(&v.si, 3.3));

    let i = q("100", "mA");
    assert_eq!(i.dim, Dim::CURRENT);
    assert!(tight_around(&i.si, 0.1));

    let t = q("25", "degC");
    assert_eq!(t.dim, Dim::TEMPERATURE);
    assert!(tight_around(&t.si, 298.15));
    assert_eq!(q("25", "\u{b0}C").si, t.si);
    assert!(tight_around(&q("-273.15", "degC").si, 0.0));
}

#[test]
fn more_units() {
    let kg = q("1", "kg");
    assert_eq!(kg.dim, Dim::MASS);
    assert_eq!(kg.si, Limits::point(1.0));
    assert!(tight_around(&q("1", "g").si, 0.001));
    assert!(tight_around(&q("10", "mil").si, 0.000254));
    assert!(tight_around(&q("1", "inch").si, 0.0254));
    assert_eq!(q("1", "MHz").si, Limits::point(1e6));
    assert_eq!(q("1", "ms").si, q("1000", "us").si);
    assert_eq!(q("1", "mS").dim, Dim::CONDUCTANCE);
    assert_eq!(q("1", "nH").dim, Dim::INDUCTANCE);
    assert_eq!(q("1", "kW").dim, Dim::POWER);
    assert_eq!(q("1", "mJ").dim, Dim::ENERGY);
    assert_eq!(q("1", "pC").dim, Dim::CHARGE);
    assert!(tight_around(&q("5", "%").si, 0.05));
    assert!(tight_around(&q("50", "ppm").si, 5e-5));
    assert_eq!(q("2", "").si, Limits::point(2.0));
    assert!(q("2", "").dim.is_none());
    assert_eq!(q("1", "mK").si, Limits::point(d("0.001")));
    assert_eq!(q("1", "mrad").dim, Dim::ANGLE);
    assert!(tight_around(&q("1", "cm").si, 0.01));
    assert!(tight_around(&q("3", "fF").si, 3e-15));
    assert_eq!(q("1", "GHz").si, Limits::point(1e9));
    assert_eq!(q("1", "TW").si, Limits::point(1e12));
}

#[test]
fn quarter_turns_are_exact_and_radians_approximate() {
    let right = q("90", "deg");
    assert_eq!(right.dim, Dim::ANGLE);
    assert_eq!(right.si, Limits::point(90i64));
    assert_eq!(q("180", "\u{b0}").si, Limits::point(180i64));
    let radian = q("1", "rad").si;
    assert!(!radian.is_exact());
    assert!(radian.contains(180.0 / core::f64::consts::PI));
    assert!(radian.enclosure().width() < 1e-13);
}

#[test]
fn out_of_range_values_fall_back_to_intervals() {
    let tiny = q("0.0000000000000000000000000001", "fg");
    assert_eq!(tiny.dim, Dim::MASS);
    assert!(!tiny.si.is_exact());
    let iv = tiny.si.enclosure();
    assert!(iv.lo() > 0.0 && iv.lo() <= 1e-46 && iv.hi() >= 1e-46 && iv.hi() < 1.1e-46);
}

#[test]
fn resolve_reports_the_reading() {
    let table = UnitTable::standard();
    let r = table.resolve("kΩ").unwrap();
    assert_eq!(r.unit.symbol, "Ω");
    assert_eq!(r.prefix, Some(Prefix::new("k", 3)));
    let m = table.resolve("m").unwrap();
    assert_eq!(m.unit.name, "metre");
    assert_eq!(m.prefix, None);
    let mm = table.resolve("mm").unwrap();
    assert_eq!(mm.prefix.map(|p| p.exponent), Some(-3));
    assert_eq!(table.resolve("mil").unwrap().unit.name, "mil");
    assert_eq!(table.resolve("cd").unwrap().unit.name, "candela");
    assert_eq!(table.resolve("mol").unwrap().prefix, None);
}

#[test]
fn unknown_suffixes() {
    let table = UnitTable::standard();
    for suffix in [
        "",
        "dB",
        "dBm",
        "xyz",
        "kdegC",
        "k%",
        "kk\u{3a9}",
        "Ω k",
        "K\u{3a9}",
        "mmm",
    ] {
        assert_eq!(code(table.resolve(suffix)), "units.unknown", "{suffix:?}");
    }
    assert_eq!(code(table.quantity(d("1"), "dB")), "units.unknown");
}

#[test]
fn ambiguous_suffixes() {
    let mut table = UnitTable::standard();
    let inch = UnitDef::new("inch", "in", Dim::LENGTH, d("0.0254"), Some(SI_PREFIXES));
    table.declare_unit(inch).unwrap();
    table
        .declare_unit(UnitDef::new("minute", "min", Dim::TIME, d("60"), None))
        .unwrap();
    assert_eq!(code(table.resolve("min")), "units.ambiguous");
    assert_eq!(code(table.quantity(d("1"), "min")), "units.ambiguous");
    assert_eq!(table.resolve("in").unwrap().unit.name, "inch");
    assert_eq!(table.resolve("kin").unwrap().prefix.map(|p| p.exponent), Some(3));
}

#[test]
fn declarations_reject_duplicates() {
    let mut table = UnitTable::standard();
    let volt = UnitDef::new("volt", "V", Dim::VOLTAGE, Decimal::ONE, None);
    assert_eq!(code(table.declare_unit(volt)), "units.duplicate");
    assert_eq!(
        code(table.declare_prefixes(SI_PREFIXES, vec![])),
        "units.duplicate"
    );
    let twice = vec![Prefix::new("x", 1), Prefix::new("x", 2)];
    assert_eq!(code(table.declare_prefixes("Other", twice)), "units.duplicate");
    let orphan = UnitDef::new("rack unit", "U", Dim::LENGTH, d("0.04445"), Some("Missing"));
    assert_eq!(code(table.declare_unit(orphan)), "units.unknown_prefix_set");
    table
        .declare_prefixes("Binary", vec![Prefix::new("Ki", 3)])
        .unwrap();
    let rack = UnitDef::new("rack unit", "U", Dim::LENGTH, d("0.04445"), Some("Binary"));
    table.declare_unit(rack).unwrap();
    assert!(tight_around(&table.quantity(d("2"), "KiU").unwrap().si, 88.9));
}

#[test]
fn standard_table_passes_the_declaration_checks() {
    let mut table = UnitTable::empty();
    table.declare_prefixes(SI_PREFIXES, standard_prefixes()).unwrap();
    for unit in standard_units() {
        let symbol = unit.symbol.clone();
        assert_eq!(code(table.declare_unit(unit)), "ok", "{symbol}");
    }
    // Every unit with prefixes resolves unambiguously under every prefix.
    let standard = UnitTable::standard();
    for unit in standard_units().into_iter().filter(|u| u.prefixes.is_some()) {
        for prefix in standard_prefixes() {
            let suffix = format!("{}{}", prefix.symbol, unit.symbol);
            assert_eq!(code(standard.resolve(&suffix)), "ok", "{suffix}");
        }
        assert_eq!(code(standard.resolve(&unit.symbol)), "ok", "{}", unit.symbol);
    }
}

#[test]
fn quantity_arithmetic_checks_dimensions() {
    let v = q("3.3", "V");
    let i = q("100", "mA");
    assert_eq!(code(v.add(&i)), "units.mismatch");
    assert_eq!(code(v.sub(&i)), "units.mismatch");
    let sum = v.add(&q("1.7", "V")).unwrap();
    assert_eq!(sum.si, Limits::point(5i64));
    let r = v.div(&i).unwrap();
    assert_eq!(r.dim, Dim::RESISTANCE);
    assert_eq!(r.si, Limits::point(33i64));
    assert_eq!(v.mul(&i).unwrap().dim, Dim::POWER);
}

#[test]
fn base_names_and_symbols_are_data() {
    assert_eq!(Base::ALL.len(), BASE_COUNT);
    for (i, b) in Base::ALL.into_iter().enumerate() {
        assert_eq!(b as usize, i);
        assert_eq!(Base::from_name(b.name()), Some(b));
        assert_eq!(Dim::base(b).exponents[i], 1);
    }
    assert_eq!(Base::from_name("Voltage"), None);
    assert_eq!(Base::Mass.si_symbol(), "kg");
    assert_eq!(Dim::VOLTAGE.describe(), "Length^2*Mass*Time^-3*Current^-1");
    assert_eq!(Dim::NONE.describe(), "Ratio");
    assert_eq!(Dim::VOLTAGE.si_symbols(), "m^2*kg*s^-3*A^-1");
    assert_eq!(Dim::NONE.si_symbols(), "1");
    assert_eq!(Dim::TEMPERATURE, Dim::base(Base::Temperature));
    assert_eq!(Dim::ANGLE.exponents, [0, 0, 0, 0, 0, 0, 0, 1]);
}

#[test]
fn spellings_cover_the_standard_table() {
    let table = UnitTable::standard();
    for pair in STANDARD_SPELLINGS {
        let all = [pair.unicode, pair.ascii]
            .into_iter()
            .chain(pair.alternatives.iter().copied());
        for spelling in all {
            assert_eq!(spelling_of(spelling), Some(pair));
            match pair.kind {
                SpellingKind::Unit => assert!(table.unit(spelling).is_some(), "{spelling}"),
                SpellingKind::Prefix => assert!(table.prefix(SI_PREFIXES, spelling).is_some(), "{spelling}"),
                SpellingKind::Operator => {}
            }
        }
    }
    // Every non-ASCII standard symbol has a pair, so a mirror built from these lists is complete.
    for unit in standard_units() {
        if !unit.symbol.is_ascii() {
            assert!(spelling_of(&unit.symbol).is_some(), "{}", unit.symbol);
        }
    }
    for prefix in standard_prefixes() {
        if !prefix.symbol.is_ascii() {
            assert!(spelling_of(&prefix.symbol).is_some(), "{}", prefix.symbol);
        }
    }
    assert_eq!(spelling_of("V"), None);
}

#[test]
fn affine_units_convert_differences_without_offset() {
    let table = UnitTable::standard();
    let celsius = table.resolve("degC").unwrap();
    assert!(celsius.unit.is_affine());
    assert!(!table.resolve("K").unwrap().unit.is_affine());
    assert_eq!(celsius.to_si(d("25")), Bound::from(d("298.15")));
    // A tolerance or increment of 5 degC is 5 K, not 278.15 K.
    assert_eq!(celsius.to_si_delta(d("5")), Bound::from(5i64));
}

#[test]
fn a_scale_with_27_digits_is_a_rounded_irrational() {
    let rounded = UnitDef::written_scale(d("0.0174532925199432957692369077"));
    assert!(rounded.enclosure().contains(core::f64::consts::PI / 180.0));
    assert!(!rounded.is_exact());
    assert_eq!(
        UnitDef::written_scale(d("0.0000254")),
        Bound::from(d("0.0000254"))
    );
}

#[test]
fn a_written_number_may_have_more_digits_than_a_decimal() {
    let pi = UnitDef::written_number("3.14159265358979323846264338327950288").unwrap();
    assert!(!pi.is_exact() && pi.enclosure().contains(core::f64::consts::PI));
    let radian = Bound::from(180).div(&pi);
    assert!(!radian.is_exact());
    assert!(radian.enclosure().contains(180.0 / core::f64::consts::PI));
    for (text, exact) in [
        ("0.0000254", "0.0000254"),
        ("1_000.5e-3", "1.0005"),
        ("2.50000000000000000000000000000000000", "2.5"),
    ] {
        assert_eq!(UnitDef::written_number(text), Some(Bound::from(d(exact))));
    }
    for text in ["", "x", "1.2.3", "3.1415926535897932384626433832795x", "1e99"] {
        assert_eq!(UnitDef::written_number(text), None, "{text}");
    }
}

#[test]
fn si_scales_and_prefixes_are_exact() {
    let r = |n: i128, den: i128| Limits::point(Rational::new(n, den).unwrap());
    assert_eq!(q("1", "pF").si, r(1, 1_000_000_000_000));
    assert_eq!(q("1", "mil").si, r(254, 10_000_000));
    assert_eq!(q("0.1", "mm").si, r(1, 10_000));
    let Some(mil) = q("0.5", "mil").si.point_value() else {
        panic!("a literal is a point");
    };
    assert_eq!(Nm::round_metres(&mil), Some((Nm(12_700), true)));
}

#[test]
fn logarithmic_units_are_approximate() {
    let mut table = UnitTable::standard();
    let log = |symbol: &str, dim: Dim, per: i64, reference: &str| UnitDef {
        log: Some(LogScale {
            per: Rational::int(per),
            reference: d(reference).into(),
        }),
        ..UnitDef::new(symbol, symbol, dim, Decimal::ONE, None)
    };
    table.declare_unit(log("dB", Dim::NONE, 10, "1")).unwrap();
    table.declare_unit(log("dBm", Dim::POWER, 10, "0.001")).unwrap();
    table.declare_unit(log("dBV", Dim::VOLTAGE, 20, "1")).unwrap();
    let power = table.quantity(d("30"), "dBm").unwrap();
    assert_eq!(power.dim, Dim::POWER);
    assert!(!power.si.is_exact() && power.si.point_value().is_some());
    assert!(power.si.contains(1.0) && power.si.enclosure().width() < 1e-14);
    assert!(table.quantity(d("-20"), "dB").unwrap().si.contains(0.01));
    let volts = table.quantity(d("40"), "dBV").unwrap();
    assert!(volts.si.contains(100.0));
    let written = table.resolve("dBV").unwrap();
    let text = format_quantity(&volts, &table, Some(&written), &DisplayOptions::default());
    assert_eq!(text, "40dBV");
}

#[test]
fn unknown_prefix_set_is_its_own_error() {
    let mut table = UnitTable::empty();
    let unit = UnitDef::new("volt", "V", Dim::VOLTAGE, Decimal::ONE, Some("Missing"));
    assert_eq!(code(table.declare_unit(unit)), "units.unknown_prefix_set");
}

#[test]
fn display_preferences() {
    let mut table = UnitTable::standard();
    assert_eq!(table.dim_name(Dim::RESISTANCE), Some("Resistance"));
    assert_eq!(
        table.preferred_unit(Dim::VOLTAGE).map(|u| u.symbol.as_str()),
        Some("V")
    );
    assert_eq!(table.preferred_unit(Dim::NONE), None);
    assert_eq!(code(table.prefer_unit("nope")), "units.unknown");
    table.prefer_unit("mil").unwrap();
    assert_eq!(
        table.preferred_unit(Dim::LENGTH).map(|u| u.symbol.as_str()),
        Some("mil")
    );
}
