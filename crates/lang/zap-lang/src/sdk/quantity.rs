//! Quantities with units in Rust source: `kohm(10).tol(pct(1))`, `volt(3).to(volt(5.5))`,
//! `at_most(mamp(500))`. A [`Q`] is a Zap expression (`10kOhm +- 1%`) with its dimension; the compiler
//! reads it like any written value, so the SDK has no arithmetic and no unit table of its own: units are
//! looked up in `zap_base::units` by their spelling.

use std::sync::OnceLock;

use zap_base::num::Decimal;
use zap_base::units::{Dim, UnitTable};

use crate::sdk::{Pref, Req, SdkError};

#[cfg(test)]
mod tests;

/// A misuse kept inside a [`Q`] or [`Ratio`] until the design is built, so builders stay fluent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Misuse {
    NotNumeric { what: String, value: String },
    UnknownUnit { suffix: String },
    MixedDimensions { text: String },
}

impl Misuse {
    pub(crate) fn error(&self) -> SdkError {
        match self {
            Misuse::NotNumeric { what, value } => SdkError::not_numeric(what.clone(), value.clone()),
            Misuse::UnknownUnit { suffix } => SdkError::unknown_unit(suffix.clone()),
            Misuse::MixedDimensions { text } => SdkError::mixed_dimensions(text.clone()),
        }
    }
    fn not_numeric(what: &str, value: impl Into<String>) -> Misuse {
        Misuse::NotNumeric {
            what: what.to_owned(),
            value: value.into(),
        }
    }
}

/// A number written in Rust source, as the decimal the compiler reads. Integers are exact; a float is read
/// through its shortest round-trip text, so `volt(3.3)` is the decimal 3.3 on every platform, not the
/// float nearest to it. A float without a decimal form (NaN, infinite, beyond the decimal range) is misuse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Number(Result<Decimal, String>);

/// Conversion of Rust number literals into [`Number`].
pub trait IntoNumber {
    fn into_number(self) -> Number;
}

impl IntoNumber for Number {
    fn into_number(self) -> Number {
        self
    }
}
impl IntoNumber for Decimal {
    fn into_number(self) -> Number {
        Number(Ok(self))
    }
}
impl IntoNumber for i32 {
    fn into_number(self) -> Number {
        Number(Ok(Decimal::new(i128::from(self), 0)))
    }
}
impl IntoNumber for i64 {
    fn into_number(self) -> Number {
        Number(Ok(Decimal::new(i128::from(self), 0)))
    }
}
impl IntoNumber for u32 {
    fn into_number(self) -> Number {
        Number(Ok(Decimal::new(i128::from(self), 0)))
    }
}
impl IntoNumber for u64 {
    fn into_number(self) -> Number {
        Number(Ok(Decimal::new(i128::from(self), 0)))
    }
}
impl IntoNumber for f64 {
    fn into_number(self) -> Number {
        // `Display` of f64 is the shortest text that reads back to the same float and never uses an
        // exponent.
        let text = self.to_string();
        Number(Decimal::parse(&text).map_err(|_| text))
    }
}

impl Number {
    pub fn decimal(&self) -> Option<Decimal> {
        self.0.as_ref().ok().copied()
    }
    /// `self * 10^exp`, exact.
    fn shifted(&self, exp: i32) -> Result<Decimal, Misuse> {
        let decimal = self
            .0
            .clone()
            .map_err(|text| Misuse::not_numeric("a number", text))?;
        decimal
            .checked_shift(exp)
            .ok_or_else(|| Misuse::not_numeric("a ratio", decimal.to_string()))
    }
}

/// A dimensionless ratio for tolerances: `pct(1)` is 0.01, written `1%`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ratio(Result<Decimal, Misuse>);

impl Ratio {
    pub fn new(value: impl IntoNumber) -> Ratio {
        Ratio(value.into_number().shifted(0))
    }
    pub fn decimal(&self) -> Option<Decimal> {
        self.0.as_ref().ok().copied()
    }
    /// The ratio as Zap text, in percent (`1%`, `0.5%`).
    fn text(&self) -> Result<String, Misuse> {
        let ratio = self.0.clone()?;
        let percent = ratio
            .checked_shift(2)
            .ok_or_else(|| Misuse::not_numeric("a ratio", ratio.to_string()))?;
        Ok(format!("{percent}%"))
    }
}

/// `pct(1)` is the ratio 0.01.
pub fn pct(value: impl IntoNumber) -> Ratio {
    Ratio(value.into_number().shifted(-2))
}
/// `ppm(50)` is the ratio 0.00005.
pub fn ppm(value: impl IntoNumber) -> Ratio {
    Ratio(value.into_number().shifted(-6))
}
/// A plain ratio: `ratio(0.5)`.
pub fn ratio(value: impl IntoNumber) -> Ratio {
    Ratio::new(value)
}

/// A value or range of values as a Zap expression with its dimension: a point (`kohm(10)` is `10kOhm`), a
/// tolerance (`.tol(pct(1))`), bounds (`.to(..)`, [`at_least`], [`at_most`]), a choice ([`one_of`], the
/// union of its values, not their hull) or [`any`]. A misuse (an unknown unit, mixed dimensions) is kept
/// and reported when the design is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Q {
    text: Result<String, Misuse>,
    /// `None` for [`any`].
    dim: Option<Dim>,
}

fn units() -> &'static UnitTable {
    static TABLE: OnceLock<UnitTable> = OnceLock::new();
    TABLE.get_or_init(UnitTable::standard)
}

impl Q {
    /// A quantity written with a unit suffix the compiler knows: `Q::with_unit(10, "kOhm")` is `10kOhm`.
    pub fn with_unit(value: impl IntoNumber, suffix: &str) -> Q {
        let number = value.into_number();
        let dim = units().resolve(suffix).ok().map(|u| u.unit.dim);
        let text = match (&number.0, dim) {
            (Ok(d), Some(_)) => Ok(format!("{d}{suffix}")),
            (Err(text), _) => Err(Misuse::not_numeric("a number", text.clone())),
            (_, None) => Err(Misuse::UnknownUnit {
                suffix: suffix.to_owned(),
            }),
        };
        Q { text, dim }
    }

    /// The Zap expression, or the first misuse in building it.
    pub fn text(&self) -> Result<&str, SdkError> {
        self.text.as_deref().map_err(Misuse::error)
    }
    pub(crate) fn raw(&self) -> Result<String, Misuse> {
        self.text.clone()
    }
    pub fn dim(&self) -> Option<Dim> {
        self.dim
    }

    fn combine(self, other: Q, op: impl FnOnce(&str, &str) -> String) -> Q {
        let dim = match (self.dim, other.dim) {
            (Some(a), Some(b)) if a != b => {
                return Q {
                    text: Err(Misuse::MixedDimensions {
                        text: format!("{} with {}", self.shown(), other.shown()),
                    }),
                    dim: None,
                };
            }
            (a, b) => a.or(b),
        };
        let text = match (self.text, other.text) {
            (Ok(a), Ok(b)) => Ok(op(&a, &b)),
            (Err(e), _) | (_, Err(e)) => Err(e),
        };
        Q { text, dim }
    }

    fn shown(&self) -> String {
        match &self.text {
            Ok(text) => text.clone(),
            Err(misuse) => misuse.error().to_string(),
        }
    }

    /// `nominal ± ratio`.
    pub fn tol(self, ratio: Ratio) -> Q {
        let text = match (self.text, ratio.text()) {
            (Ok(q), Ok(r)) => Ok(format!("{} +- {r}", group(&q))),
            (Err(e), _) | (_, Err(e)) => Err(e),
        };
        Q { text, dim: self.dim }
    }
    /// `nominal +plus -minus`, both as ratios of the nominal.
    pub fn tol_asym(self, minus: Ratio, plus: Ratio) -> Q {
        let text = match (self.text, minus.text(), plus.text()) {
            (Ok(q), Ok(m), Ok(p)) => Ok(format!("{} +{p} -{m}", group(&q))),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => Err(e),
        };
        Q { text, dim: self.dim }
    }
    /// `self .. max`.
    pub fn to(self, max: Q) -> Q {
        self.combine(max, |a, b| format!("{} .. {}", group(a), group(b)))
    }

    /// A stated requirement with a reason (`because "sets v_out within 2%"`).
    pub fn because(self, reason: impl Into<String>) -> Req {
        Req::from(self).because(reason)
    }
    /// The preference to be close to this value.
    pub fn preferred(self) -> Pref {
        Pref::toward(self)
    }
}

/// `text` in parentheses unless it is a single literal, so composing never changes how it parses.
fn group(text: &str) -> String {
    if text
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '%' | '-' | '_'))
    {
        text.to_owned()
    } else {
        format!("({text})")
    }
}

/// `>= q`.
pub fn at_least(q: Q) -> Q {
    Q {
        text: q.text.map(|t| format!(">= {}", group(&t))),
        dim: q.dim,
    }
}
/// `<= q`.
pub fn at_most(q: Q) -> Q {
    Q {
        text: q.text.map(|t| format!("<= {}", group(&t))),
        dim: q.dim,
    }
}
/// `a | b | c`: any of the values. A choice is their union: `one_of([volt(3.3), volt(5)])` excludes 4 V.
pub fn one_of(values: impl IntoIterator<Item = Q>) -> Q {
    let mut values = values.into_iter();
    let Some(first) = values.next() else {
        return Q {
            text: Err(Misuse::not_numeric("a choice", "no values")),
            dim: None,
        };
    };
    values.fold(first, |acc, q| {
        acc.combine(q, |a, b| format!("{a} | {}", group(b)))
    })
}
/// `any`: no constraint.
pub fn any() -> Q {
    Q {
        text: Ok("Range {}".to_owned()),
        dim: None,
    }
}
/// A dimensionless number (`num(0.5)`).
pub fn num(value: impl IntoNumber) -> Q {
    let number = value.into_number();
    Q {
        text: number
            .0
            .map(|d| d.to_string())
            .map_err(|text| Misuse::not_numeric("a number", text)),
        dim: Some(Dim::NONE),
    }
}
/// A quantity with any unit suffix the compiler knows: `qty(10, "kOhm")`. An unknown suffix is an error
/// here already.
pub fn qty(value: impl IntoNumber, suffix: &str) -> Result<Q, SdkError> {
    let q = Q::with_unit(value, suffix);
    q.text()?;
    Ok(q)
}

macro_rules! units {
    ($($(#[$doc:meta])* $name:ident => $suffix:literal;)*) => {
        $(
            $(#[$doc])*
            pub fn $name(value: impl IntoNumber) -> Q {
                Q::with_unit(value, $suffix)
            }
        )*
        /// The spelling of every helper, for the test that the compiler knows them all.
        #[cfg(test)]
        pub(crate) const SPELLINGS: &[&str] = &[$($suffix),*];
    };
}

units! {
    /// Ohm.
    ohm => "Ohm";
    /// Milliohm.
    milliohm => "mOhm";
    /// Kiloohm.
    kohm => "kOhm";
    /// Megaohm.
    megohm => "MOhm";
    /// Volt.
    volt => "V";
    /// Kilovolt.
    kvolt => "kV";
    /// Millivolt.
    mvolt => "mV";
    /// Microvolt.
    uvolt => "uV";
    /// Ampere.
    amp => "A";
    /// Milliampere.
    mamp => "mA";
    /// Microampere.
    uamp => "uA";
    /// Nanoampere.
    namp => "nA";
    /// Watt.
    watt => "W";
    /// Milliwatt.
    mwatt => "mW";
    /// Microwatt.
    uwatt => "uW";
    /// Farad.
    farad => "F";
    /// Microfarad.
    uf => "uF";
    /// Nanofarad.
    nf => "nF";
    /// Picofarad.
    pf => "pF";
    /// Henry.
    henry => "H";
    /// Millihenry.
    mh => "mH";
    /// Microhenry.
    uh => "uH";
    /// Nanohenry.
    nh => "nH";
    /// Hertz.
    hz => "Hz";
    /// Kilohertz.
    khz => "kHz";
    /// Megahertz.
    mhz => "MHz";
    /// Gigahertz.
    ghz => "GHz";
    /// Second.
    sec => "s";
    /// Millisecond.
    ms => "ms";
    /// Microsecond.
    us => "us";
    /// Nanosecond.
    ns => "ns";
    /// Metre.
    meter => "m";
    /// Millimetre.
    mm => "mm";
    /// Micrometre.
    um => "um";
    /// Kelvin.
    kelvin => "K";
}
