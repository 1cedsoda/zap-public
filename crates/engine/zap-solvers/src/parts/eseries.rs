//! The preferred number series of IEC 60063 (E6 to E192): the values resistors and capacitors are made
//! in. A value is three significant digits per decade (`470` is 4.70, 47.0, 470, ..).
//!
//! E6, E12 and E24 are their own tables (they predate the formula and differ from it); E48, E96 and E192
//! follow `round(10^(i/n), 3 digits)` except the one listed exception of E192 (9.20 instead of 9.19).

use zap_base::num::Decimal;

#[cfg(test)]
mod tests;

/// One E series.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Series {
    E6,
    E12,
    E24,
    E48,
    E96,
    E192,
}

const E6: [u16; 6] = [100, 150, 220, 330, 470, 680];
const E12: [u16; 12] = [100, 120, 150, 180, 220, 270, 330, 390, 470, 560, 680, 820];
const E24: [u16; 24] = [
    100, 110, 120, 130, 150, 160, 180, 200, 220, 240, 270, 300, 330, 360, 390, 430, 470, 510, 560, 620, 680,
    750, 820, 910,
];

impl Series {
    pub const ALL: [Series; 6] = [
        Series::E6,
        Series::E12,
        Series::E24,
        Series::E48,
        Series::E96,
        Series::E192,
    ];

    /// Values per decade.
    pub const fn n(self) -> u16 {
        match self {
            Series::E6 => 6,
            Series::E12 => 12,
            Series::E24 => 24,
            Series::E48 => 48,
            Series::E96 => 96,
            Series::E192 => 192,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Series::E6 => "E6",
            Series::E12 => "E12",
            Series::E24 => "E24",
            Series::E48 => "E48",
            Series::E96 => "E96",
            Series::E192 => "E192",
        }
    }

    pub fn parse(name: &str) -> Option<Series> {
        Series::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The tolerance the series is made for (its neighbours overlap at it): 20 % for E6 down to 0.5 %
    /// for E192, as a ratio.
    pub fn tolerance(self) -> Decimal {
        match self {
            Series::E6 => Decimal::new(20, 2),
            Series::E12 => Decimal::new(10, 2),
            Series::E24 => Decimal::new(5, 2),
            Series::E48 => Decimal::new(2, 2),
            Series::E96 => Decimal::new(1, 2),
            Series::E192 => Decimal::new(5, 3),
        }
    }

    /// The mantissas of one decade, ascending, as three digits from `100` (1.00) to at most `988`.
    pub fn mantissas(self) -> Vec<u16> {
        match self {
            Series::E6 => E6.to_vec(),
            Series::E12 => E12.to_vec(),
            Series::E24 => E24.to_vec(),
            Series::E48 | Series::E96 | Series::E192 => {
                let n = self.n();
                (0..n).map(|i| formula(i, n)).collect()
            }
        }
    }

    /// Every value of the series from `min` to `max` (inclusive), ascending, over as many decades as
    /// that spans. Decades below 1e-15 or above 1e15 are left out.
    pub fn values(self, min: Decimal, max: Decimal) -> Vec<Decimal> {
        let mantissas = self.mantissas();
        let mut out = Vec::new();
        // A mantissa `m` in decade `e` is `m * 10^(e - 2)`.
        for exp in -15..=15 {
            for &m in &mantissas {
                let Some(value) = Decimal::new(i128::from(m), 0).checked_shift(exp - 2) else {
                    continue;
                };
                if value.cmp_value(&min).is_ge() && value.cmp_value(&max).is_le() {
                    out.push(normalize(value));
                }
            }
        }
        out
    }

    /// Whether `value` is a value of the series (any decade).
    pub fn contains(self, value: Decimal) -> bool {
        mantissa_of(value).is_some_and(|m| self.mantissas().contains(&m))
    }
}

/// `round(100 * 10^(i/n))`, with the exception IEC 60063 lists for E192.
fn formula(i: u16, n: u16) -> u16 {
    if n == 192 && i == 185 {
        return 920;
    }
    let x = 100.0 * zap_base::num::math::pow(10.0, f64::from(i) / f64::from(n));
    // Three digits from 100 to 999: the conversion cannot overflow.
    zap_base::num::round::round_f64_to_i64(x)
        .and_then(|m| u16::try_from(m).ok())
        .unwrap_or(100)
}

/// The three significant digits of `value` (`4.7k` is `470`), or `None` if it has more or is not
/// positive.
pub fn mantissa_of(value: Decimal) -> Option<u16> {
    if value.mantissa() <= 0 {
        return None;
    }
    let mut m = value.mantissa();
    while m % 10 == 0 {
        m /= 10;
    }
    let digits = m.to_string().len();
    if digits > 3 {
        return None;
    }
    let scaled = m * 10i128.pow(3 - u32::try_from(digits).ok()?);
    u16::try_from(scaled).ok()
}

/// `value` without trailing zeros in its fraction (`4.70` is `4.7`), so values print as written.
pub fn normalize(value: Decimal) -> Decimal {
    let (mut m, mut scale) = (value.mantissa(), value.scale());
    while scale > 0 && m % 10 == 0 {
        m /= 10;
        scale -= 1;
    }
    Decimal::try_new(m, scale).unwrap_or(value)
}
