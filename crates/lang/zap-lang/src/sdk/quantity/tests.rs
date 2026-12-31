use zap_base::num::Decimal;
use zap_base::units::{Dim, UnitTable};

use super::*;

fn text(q: &Q) -> &str {
    q.text().expect("valid")
}

#[test]
fn units_are_written_as_the_compiler_reads_them() {
    assert_eq!(text(&kohm(10)), "10kOhm");
    assert_eq!(kohm(10).dim(), Some(Dim::RESISTANCE));
    assert_eq!(text(&mamp(500)), "500mA");
    assert_eq!(mamp(500).dim(), Some(Dim::CURRENT));
}

#[test]
fn every_helper_spelling_is_a_unit_of_the_table() {
    let table = UnitTable::standard();
    for spelling in SPELLINGS {
        assert!(table.resolve(spelling).is_ok(), "{spelling}");
    }
}

#[test]
fn float_literals_are_read_as_decimals() {
    assert_eq!(text(&volt(3.3)), "3.3V");
    assert_eq!(3.3f64.into_number().decimal(), Decimal::parse("3.3").ok());
    assert_eq!(volt(f64::NAN).text().expect_err("NaN").code(), "sdk.not_numeric");
}

#[test]
fn tolerances_bounds_and_choices() {
    assert_eq!(text(&kohm(10).tol(pct(1))), "10kOhm +- 1%");
    assert_eq!(text(&kohm(10).tol(pct(0.5))), "10kOhm +- 0.5%");
    assert_eq!(text(&kohm(10).tol_asym(pct(1), pct(2))), "10kOhm +2% -1%");
    assert_eq!(text(&volt(3).to(volt(5.5))), "3V .. 5.5V");
    assert_eq!(text(&at_most(mamp(500))), "<= 500mA");
    assert_eq!(text(&at_least(volt(3).tol(pct(5)))), ">= (3V +- 5%)");
    assert_eq!(pct(1).decimal(), Some(Decimal::new(1, 2)));
}

#[test]
fn a_choice_is_a_union_of_its_values() {
    // The old SDK widened `one_of` to the hull 1 .. 3 Ω and a test asserted that; the choice is written
    // as `|` now and the compiler keeps it as two parts.
    assert_eq!(text(&one_of([ohm(1), ohm(3)])), "1Ohm | 3Ohm");
    assert_eq!(
        text(&one_of([volt(3.3), volt(5).tol(pct(5))])),
        "3.3V | (5V +- 5%)"
    );
}

#[test]
fn mixing_dimensions_is_misuse() {
    let error = one_of([ohm(1), volt(3)]).text().expect_err("mixed").code();
    assert_eq!(error, "sdk.mixed_dimensions");
    assert_eq!(
        volt(1).to(amp(2)).text().expect_err("mixed").code(),
        "sdk.mixed_dimensions"
    );
}

#[test]
fn unit_suffixes_from_the_table() {
    assert_eq!(qty(10, "kOhm").expect("unit"), kohm(10));
    assert_eq!(qty(1, "furlong").expect_err("unknown").code(), "sdk.unknown_unit");
    assert_eq!(text(&num(0.5)), "0.5");
    assert_eq!(text(&any()), "Range {}");
}
