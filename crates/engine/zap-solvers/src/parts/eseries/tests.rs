use zap_base::num::Decimal;

use super::{Series, mantissa_of, normalize};

fn d(text: &str) -> Decimal {
    Decimal::parse(text).expect("decimal")
}

/// E96 as printed in IEC 60063.
const E96: [u16; 96] = [
    100, 102, 105, 107, 110, 113, 115, 118, 121, 124, 127, 130, 133, 137, 140, 143, 147, 150, 154, 158, 162,
    165, 169, 174, 178, 182, 187, 191, 196, 200, 205, 210, 215, 221, 226, 232, 237, 243, 249, 255, 261, 267,
    274, 280, 287, 294, 301, 309, 316, 324, 332, 340, 348, 357, 365, 374, 383, 392, 402, 412, 422, 432, 442,
    453, 464, 475, 487, 499, 511, 523, 536, 549, 562, 576, 590, 604, 619, 634, 649, 665, 681, 698, 715, 732,
    750, 768, 787, 806, 825, 845, 866, 887, 909, 931, 953, 976,
];

#[test]
fn every_series_has_n_ascending_values_per_decade() {
    for series in Series::ALL {
        let m = series.mantissas();
        assert_eq!(m.len(), usize::from(series.n()), "{}", series.name());
        assert!(m.windows(2).all(|w| w[0] < w[1]), "{}", series.name());
        assert_eq!(m[0], 100);
        assert_eq!(Series::parse(series.name()), Some(series));
    }
}

#[test]
fn the_formula_series_match_the_standard() {
    assert_eq!(Series::E96.mantissas(), E96);
    let e48: Vec<u16> = E96.iter().step_by(2).copied().collect();
    assert_eq!(Series::E48.mantissas(), e48);
    let e192 = Series::E192.mantissas();
    let even: Vec<u16> = e192.iter().step_by(2).copied().collect();
    assert_eq!(even, E96);
    assert_eq!(e192[185], 920);
    assert_eq!(e192[191], 988);
}

#[test]
fn the_old_series_are_tables_not_the_formula() {
    // E24 has 2.7, 3.0, 3.3 .. 4.3, 4.7 .. 8.2, 9.1 where the formula gives 2.6, 2.9, 3.2 ..
    assert!(Series::E24.contains(d("2.7")));
    assert!(Series::E24.contains(d("9100")));
    assert!(!Series::E24.contains(d("2.6")));
    assert!(
        Series::E12
            .mantissas()
            .iter()
            .all(|m| Series::E24.mantissas().contains(m))
    );
    assert!(
        Series::E6
            .mantissas()
            .iter()
            .all(|m| Series::E12.mantissas().contains(m))
    );
}

#[test]
fn values_span_decades_and_bounds_are_inclusive() {
    let values = Series::E6.values(d("10"), d("1000"));
    let texts: Vec<String> = values.iter().map(ToString::to_string).collect();
    assert_eq!(
        texts,
        [
            "10", "15", "22", "33", "47", "68", "100", "150", "220", "330", "470", "680", "1000"
        ]
    );
    let small = Series::E12.values(d("0.000000001"), d("0.0000000015"));
    assert_eq!(small.len(), 3);
    assert_eq!(Series::E96.values(d("1"), d("10000000")).len(), 7 * 96 + 1);
}

#[test]
fn mantissas_and_tolerances() {
    assert_eq!(mantissa_of(d("4700")), Some(470));
    assert_eq!(mantissa_of(d("0.0499")), Some(499));
    assert_eq!(mantissa_of(d("1")), Some(100));
    assert_eq!(mantissa_of(d("4.991")), None);
    assert_eq!(mantissa_of(d("0")), None);
    assert_eq!(normalize(d("4.700")).to_string(), "4.7");
    assert_eq!(Series::E96.tolerance().to_string(), "0.01");
    assert_eq!(Series::E192.tolerance().to_string(), "0.005");
}
