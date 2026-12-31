use super::{acos, asin, atan, atan2, cbrt, cos, exp, hypot, ln, log10, pow, sin, sin_cos, sqrt, tan};

/// Each wrapper calls its own libm function: values far from the constants a wrong wrapper would return.
#[test]
fn wrappers_compute_their_function() {
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * b.abs().max(1.0);
    let x = 0.4;
    let cases = [
        (sqrt(2.25), 1.5),
        (sin(x), 0.389_418_342_308_650_5),
        (cos(x), 0.921_060_994_002_885_1),
        (tan(x), 0.422_793_218_738_161_6),
        (asin(x), 0.411_516_846_067_488_4),
        (acos(x), 1.159_279_480_727_408_2),
        (atan(x), 0.380_506_377_112_364_8),
        (atan2(-2.0, 3.0), -0.588_002_603_547_567_8),
        (exp(x), 1.491_824_697_641_270_3),
        (ln(5.0), 1.609_437_912_434_100_3),
        (log10(500.0), 2.698_970_004_336_018_8),
        (pow(2.5, 3.5), 24.705_294_220_065_465),
        (hypot(3.0, 4.0), 5.0),
        (cbrt(-27.0), -3.0),
    ];
    for (i, (got, want)) in cases.into_iter().enumerate() {
        assert!(close(got, want), "case {i}: {got} != {want}");
    }
    let (s, c) = sin_cos(x);
    assert!(close(s, sin(x)) && close(c, cos(x)), "{s} {c}");
}
