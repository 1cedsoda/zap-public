//! The compiler's runtime unit model. Units written in `.zap` files are only known when the compiler runs,
//! so dimensions are checked here as exponent vectors, not in Rust's type system. This crate is the single
//! source of the standard unit table: [`UnitTable::standard`], the spelling pairs of spec section 2.3
//! ([`STANDARD_SPELLINGS`]) and the base dimension names ([`Base::name`]).
//!
//! Scales and prefixes are exact, so a value written in a unit converts exactly; a rounded irrational scale
//! (`rad`) and logarithmic units (`dB`, `dBm`) give approximate bounds. The coherent unit of angles is the
//! degree, which makes quarter turns exact.

use std::collections::BTreeMap;

use crate::num::{Bound, Decimal, Interval, Limits, Rational};

mod display;
#[cfg(test)]
mod tests;

pub use display::{DisplayOptions, Spelling, format_dim, format_quantity, format_range};

/// The base dimensions. Angle is kept as a base (SI treats it as dimensionless) so that mixing radians and
/// plain ratios is caught.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Base {
    Length,
    Mass,
    Time,
    Current,
    Temperature,
    Amount,
    Luminosity,
    Angle,
}

impl Base {
    /// Every base in [`Dim::exponents`] order.
    pub const ALL: [Base; 8] = [
        Base::Length,
        Base::Mass,
        Base::Time,
        Base::Current,
        Base::Temperature,
        Base::Amount,
        Base::Luminosity,
        Base::Angle,
    ];

    /// The name of the base as a Zap dimension (`dim Length`).
    pub const fn name(self) -> &'static str {
        match self {
            Base::Length => "Length",
            Base::Mass => "Mass",
            Base::Time => "Time",
            Base::Current => "Current",
            Base::Temperature => "Temperature",
            Base::Amount => "Amount",
            Base::Luminosity => "Luminosity",
            Base::Angle => "Angle",
        }
    }

    /// The coherent SI unit symbol of the base (`kg` for mass, `rad` for angle).
    pub const fn si_symbol(self) -> &'static str {
        match self {
            Base::Length => "m",
            Base::Mass => "kg",
            Base::Time => "s",
            Base::Current => "A",
            Base::Temperature => "K",
            Base::Amount => "mol",
            Base::Luminosity => "cd",
            Base::Angle => "rad",
        }
    }

    /// The base with this [`Base::name`].
    pub fn from_name(name: &str) -> Option<Base> {
        Base::ALL.into_iter().find(|b| b.name() == name)
    }
}

pub const BASE_COUNT: usize = Base::ALL.len();

/// A dimension as integer exponents over [`Base`], in declaration order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dim {
    pub exponents: [i8; BASE_COUNT],
}

impl Dim {
    pub const NONE: Dim = Dim {
        exponents: [0; BASE_COUNT],
    };
    pub const LENGTH: Dim = Dim::si(1, 0, 0, 0);
    pub const MASS: Dim = Dim::si(0, 1, 0, 0);
    pub const TIME: Dim = Dim::si(0, 0, 1, 0);
    pub const CURRENT: Dim = Dim::si(0, 0, 0, 1);
    pub const TEMPERATURE: Dim = Dim::base(Base::Temperature);
    pub const ANGLE: Dim = Dim::base(Base::Angle);
    pub const FREQUENCY: Dim = Dim::si(0, 0, -1, 0);
    pub const CHARGE: Dim = Dim::si(0, 0, 1, 1);
    pub const ENERGY: Dim = Dim::si(2, 1, -2, 0);
    pub const POWER: Dim = Dim::si(2, 1, -3, 0);
    pub const VOLTAGE: Dim = Dim::si(2, 1, -3, -1);
    pub const RESISTANCE: Dim = Dim::si(2, 1, -3, -2);
    pub const CONDUCTANCE: Dim = Dim::si(-2, -1, 3, 2);
    pub const CAPACITANCE: Dim = Dim::si(-2, -1, 4, 2);
    pub const INDUCTANCE: Dim = Dim::si(2, 1, -2, -2);

    /// A dimension over length, mass, time and current, the four bases electronics needs.
    pub const fn si(length: i8, mass: i8, time: i8, current: i8) -> Dim {
        Dim {
            exponents: [length, mass, time, current, 0, 0, 0, 0],
        }
    }

    /// The dimension of one base, exponent 1.
    pub const fn base(base: Base) -> Dim {
        let mut d = Dim::NONE;
        d.exponents[base as usize] = 1;
        d
    }

    /// The product dimension; exponents saturate at the `i8` range (see [`Dim::checked_mul`]).
    // Kept for existing callers; new code should use the checked forms, which report overflow.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, other: Dim) -> Dim {
        self.zip(other, i8::saturating_add)
    }

    /// The quotient dimension; exponents saturate at the `i8` range (see [`Dim::checked_div`]).
    #[allow(clippy::should_implement_trait)]
    pub fn div(self, other: Dim) -> Dim {
        self.zip(other, i8::saturating_sub)
    }

    /// `self^n`; exponents saturate at the `i8` range (see [`Dim::checked_powi`]).
    pub fn powi(self, n: i8) -> Dim {
        let mut d = self;
        for e in &mut d.exponents {
            *e = e.saturating_mul(n);
        }
        d
    }

    pub fn checked_mul(self, other: Dim) -> Option<Dim> {
        self.checked_zip(other, i8::checked_add)
    }

    pub fn checked_div(self, other: Dim) -> Option<Dim> {
        self.checked_zip(other, i8::checked_sub)
    }

    pub fn checked_powi(self, n: i8) -> Option<Dim> {
        let mut d = self;
        for e in &mut d.exponents {
            *e = e.checked_mul(n)?;
        }
        Some(d)
    }

    /// The product of base names with exponents (`Length^2*Mass*Time^-3*Current^-1`), `Ratio` for none.
    pub fn describe(&self) -> String {
        if self.is_none() {
            return "Ratio".to_owned();
        }
        self.join_bases(Base::name)
    }

    /// The dimension in SI base symbols (`m^2*kg*s^-3*A^-1` for voltage), `1` for none.
    pub fn si_symbols(&self) -> String {
        if self.is_none() {
            return "1".to_owned();
        }
        self.join_bases(Base::si_symbol)
    }

    fn join_bases(&self, label: fn(Base) -> &'static str) -> String {
        let parts: Vec<String> = Base::ALL
            .into_iter()
            .zip(self.exponents)
            .filter(|(_, e)| *e != 0)
            .map(|(b, e)| {
                if e == 1 {
                    label(b).to_owned()
                } else {
                    format!("{}^{e}", label(b))
                }
            })
            .collect();
        parts.join("*")
    }

    /// Whether this is the dimension of a plain number.
    pub fn is_none(&self) -> bool {
        *self == Dim::NONE
    }

    fn zip(self, other: Dim, f: impl Fn(i8, i8) -> i8) -> Dim {
        let mut d = self;
        for (e, o) in d.exponents.iter_mut().zip(other.exponents) {
            *e = f(*e, o);
        }
        d
    }

    fn checked_zip(self, other: Dim, f: impl Fn(i8, i8) -> Option<i8>) -> Option<Dim> {
        let mut d = self;
        for (e, o) in d.exponents.iter_mut().zip(other.exponents) {
            *e = f(*e, o)?;
        }
        Some(d)
    }
}

/// A declared unit: `value_in_si = value * scale + offset` (offset only for temperatures), or for a
/// logarithmic unit `reference * 10^(value / per)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitDef {
    pub name: String,
    pub symbol: String,
    pub dim: Dim,
    /// Approximate for a rounded irrational (180/π for radians), see [`UnitDef::written_scale`].
    pub scale: Bound,
    pub offset: Rational,
    /// Whether SI prefixes may be attached (`kΩ`, `mm`), and from which prefix set.
    pub prefixes: Option<String>,
    /// Set for a logarithmic unit, whose `scale` is not used.
    pub log: Option<LogScale>,
}

/// The scale of a logarithmic unit: `x` stands for `reference * 10^(x / per)`; `dB` has `per` 10 and the
/// reference 1, `dBm` 10 and 1 mW, `dBV` 20 and 1 V.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogScale {
    pub per: Rational,
    pub reference: Bound,
}

impl LogScale {
    fn to_si(self, value: Bound) -> Bound {
        let tenths = value.div(&Bound::Exact(self.per));
        let ln10 = Interval::point(10.0).ln();
        let power = tenths.enclosure().mul(&ln10).exp();
        self.reference.mul(&Bound::approx(power))
    }
}
impl UnitDef {
    /// A unit without offset.
    pub fn new(
        name: &str,
        symbol: &str,
        dim: Dim,
        scale: impl Into<Bound>,
        prefixes: Option<&str>,
    ) -> UnitDef {
        UnitDef {
            name: name.to_owned(),
            symbol: symbol.to_owned(),
            dim,
            scale: scale.into(),
            offset: Rational::ZERO,
            prefixes: prefixes.map(str::to_owned),
            log: None,
        }
    }

    /// Whether the unit has an offset (`°C`): its values are absolute points, and a difference or tolerance
    /// in it must be converted with [`ResolvedUnit::to_si_delta`].
    pub fn is_affine(&self) -> bool {
        !self.offset.is_zero()
    }

    /// Whether the unit is a multiple of the coherent one by the exact factor `scale`.
    pub fn is_scaled_by(&self, scale: Rational) -> bool {
        self.log.is_none() && self.offset.is_zero() && self.scale == Bound::Exact(scale)
    }

    /// The scale a declaration writes as a plain number. One with 27 or more significant digits cannot be
    /// anything but a rounded irrational (`57.2957795130823208767981548` for the radian): it is taken as the
    /// floats around it, so values in the unit are approximate instead of exactly wrong.
    pub fn written_scale(scale: Decimal) -> Bound {
        const ROUNDED_DIGITS: u32 = 27;
        let mut digits = scale.mantissa().unsigned_abs();
        // Trailing zeros say nothing about precision: `2.500…0` is 2.5.
        while digits != 0 && digits.is_multiple_of(10) {
            digits /= 10;
        }
        let digits = digits.checked_ilog10().map_or(1, |d| d + 1);
        if digits < ROUNDED_DIGITS {
            return scale.into();
        }
        UnitDef::around(scale)
    }

    /// [`UnitDef::written_scale`] of a number as written, also with more digits than a [`Decimal`] holds (`π` to 36
    /// digits). A scale written as a calculation (`180 / 3.14159265358979323846264338327950288`) is the same
    /// calculation on these bounds, so one rounded irrational makes it approximate. `None` if `text` is no number
    /// or out of range.
    pub fn written_number(text: &str) -> Option<Bound> {
        let text = text.replace('_', "");
        let (mantissa, exponent) = text.split_at(text.find(['e', 'E']).unwrap_or(text.len()));
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let places = (Decimal::MAX_SCALE as usize).saturating_sub(whole.len());
        // What is cut off is far below the floats `around` puts next to a number of this length.
        let Some((kept, cut)) = fraction
            .split_at_checked(places)
            .filter(|(_, cut)| !cut.is_empty())
        else {
            return Decimal::parse(&text).ok().map(UnitDef::written_scale);
        };
        if cut.bytes().any(|b| !b.is_ascii_digit()) {
            return None;
        }
        let near = Decimal::parse(&format!("{whole}.{kept}{exponent}")).ok()?;
        Some(if cut.bytes().all(|b| b == b'0') {
            UnitDef::written_scale(near)
        } else {
            UnitDef::around(near)
        })
    }

    /// The floats around a number that is only written to the precision of `near`.
    fn around(near: Decimal) -> Bound {
        let near = near.to_interval();
        Bound::Approx(Interval::new(near.lo().next_down(), near.hi().next_up()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prefix {
    pub symbol: String,
    pub exponent: i32,
}

impl Prefix {
    pub fn new(symbol: &str, exponent: i32) -> Prefix {
        Prefix {
            symbol: symbol.to_owned(),
            exponent,
        }
    }
}

/// A physical quantity at run time: a dimension and the range of its values in coherent units (SI base
/// units, the degree for angles).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Quantity {
    pub dim: Dim,
    pub si: Limits,
}

/// The result of reading a unit suffix such as `kΩ` or `mm`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedUnit {
    pub unit: UnitDef,
    pub prefix: Option<Prefix>,
}

impl ResolvedUnit {
    /// The SI value of `value` written in this unit: exact unless the unit is approximate or the result
    /// does not fit.
    pub fn to_si(&self, value: Decimal) -> Bound {
        self.convert(value, true)
    }

    /// The SI size of a difference of `value` in this unit: the scale without the offset, so `5degC` as a
    /// tolerance or an increment is 5 K, not 278.15 K.
    pub fn to_si_delta(&self, value: Decimal) -> Bound {
        self.convert(value, false)
    }

    fn convert(&self, value: Decimal, with_offset: bool) -> Bound {
        let exponent = self.prefix.as_ref().map_or(0, |p| p.exponent);
        let prefix = Rational::pow10(exponent).map_or_else(
            || Bound::approx(Interval::point(10.0).powi(exponent)),
            Bound::Exact,
        );
        let value = Bound::from(value).mul(&prefix);
        if let Some(log) = self.unit.log {
            return log.to_si(value);
        }
        let scaled = value.mul(&self.unit.scale);
        if with_offset && self.unit.is_affine() {
            scaled.add(&Bound::Exact(self.unit.offset))
        } else {
            scaled
        }
    }
}

#[inception::error]
pub enum UnitError {
    #[code("units.unknown")]
    #[description("The unit is not declared.")]
    Unknown,
    #[code("units.ambiguous")]
    #[description("The unit suffix can be read in more than one way.")]
    Ambiguous,
    #[code("units.duplicate")]
    #[description("A unit or prefix with this symbol is already declared.")]
    Duplicate,
    #[code("units.mismatch")]
    #[description("The dimensions do not match.")]
    Mismatch,
    /// A unit names a prefix set that is not declared (the unit itself may be fine).
    #[code("units.unknown_prefix_set")]
    #[description("The prefix set of the unit is not declared.")]
    UnknownPrefixSet { set: String },
}

/// Declared units and prefix sets. Libraries add to it; lookups are deterministic.
#[derive(Clone, Debug, Default)]
pub struct UnitTable {
    /// Units by symbol.
    units: BTreeMap<String, UnitDef>,
    /// Prefix sets by name, each by prefix symbol.
    prefix_sets: BTreeMap<String, BTreeMap<String, Prefix>>,
    /// Declared dimension names (`Resistance`), the first name per dimension vector.
    dim_names: BTreeMap<Dim, String>,
    /// The unit a dimension is displayed in, by unit symbol.
    preferred: BTreeMap<Dim, String>,
}

/// The name of the SI prefix set in [`UnitTable::standard`].
pub const SI_PREFIXES: &str = "Si";

impl UnitTable {
    pub fn empty() -> UnitTable {
        UnitTable::default()
    }

    /// SI base and derived units used in electronics plus the ASCII spellings (`Ohm`, `u`).
    pub fn standard() -> UnitTable {
        let mut table = UnitTable::empty();
        let set: BTreeMap<String, Prefix> = standard_prefixes()
            .into_iter()
            .map(|p| (p.symbol.clone(), p))
            .collect();
        table.prefix_sets.insert(SI_PREFIXES.to_owned(), set);
        for unit in standard_units() {
            table.units.insert(unit.symbol.clone(), unit);
        }
        for (name, dim) in standard_dim_names() {
            table.dim_names.entry(dim).or_insert_with(|| name.to_owned());
        }
        table
    }

    /// Names a dimension for display (`dim Resistance = Voltage / Current`). Two names of the same vector
    /// are the same dimension; the first declared name is the one shown.
    pub fn declare_dim_name(&mut self, name: &str, dim: Dim) {
        self.dim_names.entry(dim).or_insert_with(|| name.to_owned());
    }

    /// The display name of a dimension, if one was declared.
    pub fn dim_name(&self, dim: Dim) -> Option<&str> {
        self.dim_names.get(&dim).map(String::as_str)
    }

    /// Makes the unit with this symbol the display unit of its dimension (`mil` for lengths, say).
    pub fn prefer_unit(&mut self, symbol: &str) -> Result<(), UnitError> {
        let Some(unit) = self.units.get(symbol) else {
            return Err(UnitError::unknown());
        };
        self.preferred.insert(unit.dim, symbol.to_owned());
        Ok(())
    }

    /// The unit a quantity of `dim` is displayed in: the one set with [`UnitTable::prefer_unit`], else the
    /// first declared of `V Ω F H Hz A W s m g K J C S mol cd ° rad` with that dimension, else the first
    /// coherent unit (scale 1, no offset) by symbol. `None` for plain numbers and dimensions without a unit.
    pub fn preferred_unit(&self, dim: Dim) -> Option<&UnitDef> {
        if dim.is_none() {
            return None;
        }
        if let Some(unit) = self.preferred.get(&dim).and_then(|s| self.units.get(s)) {
            return Some(unit);
        }
        let builtin = PREFERRED_SYMBOLS
            .iter()
            .filter_map(|s| self.units.get(*s))
            .find(|u| u.dim == dim);
        builtin.or_else(|| {
            self.units
                .values()
                .find(|u| u.dim == dim && u.is_scaled_by(Rational::ONE))
        })
    }

    /// The units in symbol order.
    pub fn units(&self) -> impl Iterator<Item = &UnitDef> {
        self.units.values()
    }

    /// The prefixes of a set in symbol order; empty for an unknown set.
    pub fn prefixes(&self, set: &str) -> impl Iterator<Item = &Prefix> {
        self.prefix_sets.get(set).into_iter().flat_map(BTreeMap::values)
    }

    /// Adds a unit. Its prefix set, if any, must be declared first.
    pub fn declare_unit(&mut self, unit: UnitDef) -> Result<(), UnitError> {
        if self.units.contains_key(&unit.symbol) {
            return Err(UnitError::duplicate());
        }
        if let Some(set) = &unit.prefixes
            && !self.prefix_sets.contains_key(set)
        {
            return Err(UnitError::unknown_prefix_set(set.clone()));
        }
        self.units.insert(unit.symbol.clone(), unit);
        Ok(())
    }

    /// Adds a prefix set; a set name or a symbol within the set may appear only once.
    pub fn declare_prefixes(&mut self, set: &str, prefixes: Vec<Prefix>) -> Result<(), UnitError> {
        if self.prefix_sets.contains_key(set) {
            return Err(UnitError::duplicate());
        }
        let mut by_symbol = BTreeMap::new();
        for prefix in prefixes {
            if by_symbol.contains_key(&prefix.symbol) {
                return Err(UnitError::duplicate());
            }
            by_symbol.insert(prefix.symbol.clone(), prefix);
        }
        self.prefix_sets.insert(set.to_owned(), by_symbol);
        Ok(())
    }

    pub fn unit(&self, symbol: &str) -> Option<&UnitDef> {
        self.units.get(symbol)
    }

    pub fn prefix(&self, set: &str, symbol: &str) -> Option<&Prefix> {
        self.prefix_sets.get(set)?.get(symbol)
    }

    /// Reads a suffix such as `kΩ`, `uF`, `mm`, `degC`: either a unit symbol, or a prefix from the unit's set
    /// followed by the unit symbol. More than one reading (a library unit `min` next to `m` + `in`) is
    /// `Ambiguous`, even if one of them needs no prefix.
    pub fn resolve(&self, suffix: &str) -> Result<ResolvedUnit, UnitError> {
        let mut readings = Vec::new();
        if let Some(unit) = self.units.get(suffix) {
            readings.push(ResolvedUnit {
                unit: unit.clone(),
                prefix: None,
            });
        }
        for (split, _) in suffix.char_indices().skip(1) {
            let (prefix, symbol) = suffix.split_at(split);
            let Some(unit) = self.units.get(symbol) else {
                continue;
            };
            let Some(set) = &unit.prefixes else { continue };
            if let Some(prefix) = self.prefix(set, prefix) {
                readings.push(ResolvedUnit {
                    unit: unit.clone(),
                    prefix: Some(prefix.clone()),
                });
            }
        }
        let mut readings = readings.into_iter();
        match (readings.next(), readings.next()) {
            (None, _) => Err(UnitError::unknown()),
            (Some(reading), None) => Ok(reading),
            (Some(_), Some(_)) => Err(UnitError::ambiguous()),
        }
    }

    /// `10kΩ` → a point quantity of dimension resistance, 10000 in SI. An empty suffix is a plain number.
    pub fn quantity(&self, value: Decimal, suffix: &str) -> Result<Quantity, UnitError> {
        if suffix.is_empty() {
            return Ok(Quantity {
                dim: Dim::NONE,
                si: Limits::point(value),
            });
        }
        let resolved = self.resolve(suffix)?;
        Ok(Quantity {
            dim: resolved.unit.dim,
            si: Limits::point(resolved.to_si(value)),
        })
    }
}

impl Quantity {
    pub fn new(dim: Dim, si: impl Into<Limits>) -> Quantity {
        Quantity { dim, si: si.into() }
    }
    /// The sum; the dimensions must agree.
    pub fn add(&self, other: &Quantity) -> Result<Quantity, UnitError> {
        if self.dim != other.dim {
            return Err(UnitError::mismatch());
        }
        Ok(Quantity {
            dim: self.dim,
            si: self.si.add(&other.si),
        })
    }

    /// The difference; the dimensions must agree.
    pub fn sub(&self, other: &Quantity) -> Result<Quantity, UnitError> {
        if self.dim != other.dim {
            return Err(UnitError::mismatch());
        }
        Ok(Quantity {
            dim: self.dim,
            si: self.si.sub(&other.si),
        })
    }

    /// The product; `None` if a dimension exponent leaves the `i8` range.
    pub fn mul(&self, other: &Quantity) -> Option<Quantity> {
        Some(Quantity {
            dim: self.dim.checked_mul(other.dim)?,
            si: self.si.mul(&other.si),
        })
    }

    /// The quotient; `None` if a dimension exponent leaves the `i8` range.
    pub fn div(&self, other: &Quantity) -> Option<Quantity> {
        Some(Quantity {
            dim: self.dim.checked_div(other.dim)?,
            si: self.si.div(&other.si),
        })
    }
}

/// Display units in order of preference; also the order of factors in a derived unit (`V/s`, not `W/C`).
pub(crate) const PREFERRED_SYMBOLS: &[&str] = &[
    "V", "\u{3a9}", "Ohm", "\u{2126}", "A", "s", "m", "F", "H", "Hz", "W", "g", "K", "J", "C", "S", "mol",
    "cd", "\u{b0}", "deg", "rad",
];

/// What a spelling pair of spec section 2.3 spells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpellingKind {
    /// The tolerance operator token.
    Operator,
    /// A unit symbol in a quantity suffix.
    Unit,
    /// An SI prefix in a quantity suffix.
    Prefix,
}

/// One row of the spelling table of spec section 2.3: the canonical Unicode and ASCII spelling and other
/// accepted code points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpellingPair {
    pub unicode: &'static str,
    pub ascii: &'static str,
    pub alternatives: &'static [&'static str],
    pub kind: SpellingKind,
}

/// The non-ASCII spellings of the language and their ASCII equivalents (spec section 2.3). Everything else
/// in [`standard_units`] and [`standard_prefixes`] is spelled the same in both.
pub const STANDARD_SPELLINGS: &[SpellingPair] = &[
    SpellingPair {
        unicode: "\u{b1}",
        ascii: "+-",
        alternatives: &[],
        kind: SpellingKind::Operator,
    },
    SpellingPair {
        unicode: "\u{3a9}",
        ascii: "Ohm",
        alternatives: &["\u{2126}"],
        kind: SpellingKind::Unit,
    },
    SpellingPair {
        unicode: "\u{b5}",
        ascii: "u",
        alternatives: &["\u{3bc}"],
        kind: SpellingKind::Prefix,
    },
    SpellingPair {
        unicode: "\u{b0}",
        ascii: "deg",
        alternatives: &[],
        kind: SpellingKind::Unit,
    },
    SpellingPair {
        unicode: "\u{b0}C",
        ascii: "degC",
        alternatives: &[],
        kind: SpellingKind::Unit,
    },
];

/// The spelling pair a unit symbol, prefix symbol or operator belongs to, in any of its spellings.
pub fn spelling_of(text: &str) -> Option<&'static SpellingPair> {
    STANDARD_SPELLINGS
        .iter()
        .find(|p| p.unicode == text || p.ascii == text || p.alternatives.contains(&text))
}

fn standard_dim_names() -> Vec<(&'static str, Dim)> {
    vec![
        ("Ratio", Dim::NONE),
        ("Length", Dim::LENGTH),
        ("Mass", Dim::MASS),
        ("Time", Dim::TIME),
        ("Current", Dim::CURRENT),
        ("Temperature", Dim::TEMPERATURE),
        ("Amount", Dim::base(Base::Amount)),
        ("Luminosity", Dim::base(Base::Luminosity)),
        ("Angle", Dim::ANGLE),
        ("Voltage", Dim::VOLTAGE),
        ("Resistance", Dim::RESISTANCE),
        ("Conductance", Dim::CONDUCTANCE),
        ("Capacitance", Dim::CAPACITANCE),
        ("Inductance", Dim::INDUCTANCE),
        ("Frequency", Dim::FREQUENCY),
        ("Power", Dim::POWER),
        ("Energy", Dim::ENERGY),
        ("Charge", Dim::CHARGE),
    ]
}

/// The SI prefixes with ASCII `u` and both code points of micro (U+00B5 micro sign, U+03BC Greek mu).
/// The prefixes of the standard set [`SI_PREFIXES`] (also the source for mirrors such as zap-syntax's
/// spelling table).
pub fn standard_prefixes() -> Vec<Prefix> {
    [
        ("f", -15),
        ("p", -12),
        ("n", -9),
        ("u", -6),
        ("\u{b5}", -6),
        ("\u{3bc}", -6),
        ("m", -3),
        ("c", -2),
    ]
    .into_iter()
    .chain([("k", 3), ("M", 6), ("G", 9), ("T", 12)])
    .map(|(symbol, exponent)| Prefix::new(symbol, exponent))
    .collect()
}

/// The units of [`UnitTable::standard`], every spelling a separate entry.
pub fn standard_units() -> Vec<UnitDef> {
    let one = Decimal::ONE;
    let si = Some(SI_PREFIXES);
    // 180/π to 27 significant digits.
    let radian = UnitDef::written_scale(Decimal::new(572_957_795_130_823_208_767_981_548, 25));
    let mut units = vec![
        UnitDef::new("metre", "m", Dim::LENGTH, one, si),
        // The SI base unit of mass is the kilogram, but prefixes attach to the gram: `kg` is `k` + `g`.
        UnitDef::new("gram", "g", Dim::MASS, Decimal::new(1, 3), si),
        UnitDef::new("second", "s", Dim::TIME, one, si),
        UnitDef::new("ampere", "A", Dim::CURRENT, one, si),
        UnitDef::new("kelvin", "K", Dim::TEMPERATURE, one, si),
        UnitDef::new("mole", "mol", Dim::base(Base::Amount), one, si),
        UnitDef::new("candela", "cd", Dim::base(Base::Luminosity), one, si),
        UnitDef::new("radian", "rad", Dim::ANGLE, radian, si),
        UnitDef::new("degree", "deg", Dim::ANGLE, one, None),
        UnitDef::new("degree", "\u{b0}", Dim::ANGLE, one, None),
        UnitDef::new("volt", "V", Dim::VOLTAGE, one, si),
        UnitDef::new("Ohm", "\u{3a9}", Dim::RESISTANCE, one, si),
        // U+2126 OHM SIGN, canonically equivalent to U+03A9 but a different code point.
        UnitDef::new("Ohm", "\u{2126}", Dim::RESISTANCE, one, si),
        UnitDef::new("Ohm", "Ohm", Dim::RESISTANCE, one, si),
        UnitDef::new("farad", "F", Dim::CAPACITANCE, one, si),
        UnitDef::new("henry", "H", Dim::INDUCTANCE, one, si),
        UnitDef::new("hertz", "Hz", Dim::FREQUENCY, one, si),
        UnitDef::new("watt", "W", Dim::POWER, one, si),
        UnitDef::new("joule", "J", Dim::ENERGY, one, si),
        UnitDef::new("coulomb", "C", Dim::CHARGE, one, si),
        UnitDef::new("siemens", "S", Dim::CONDUCTANCE, one, si),
        UnitDef::new("percent", "%", Dim::NONE, Decimal::new(1, 2), None),
        UnitDef::new("ppm", "ppm", Dim::NONE, Decimal::new(1, 6), None),
        UnitDef::new("mil", "mil", Dim::LENGTH, Decimal::new(254, 7), None),
        UnitDef::new("inch", "inch", Dim::LENGTH, Decimal::new(254, 4), None),
    ];
    let celsius_offset = Rational::from(Decimal::new(27_315, 2));
    for symbol in ["degC", "\u{b0}C"] {
        let celsius = UnitDef::new("degree Celsius", symbol, Dim::TEMPERATURE, one, None);
        units.push(UnitDef {
            offset: celsius_offset,
            ..celsius
        });
    }
    units
}
