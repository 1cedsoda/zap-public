//! Readable quantities for diagnostics and exports: `10kΩ ± 1%` instead of
//! `9899.999999999998 .. 10100.000000000002 m^2*kg*s^-3*A^-2`.
//!
//! A quantity is shown in the unit the user wrote, else the preferred unit of its dimension
//! ([`UnitTable::preferred_unit`]), else a product of named units (`V/s`, `Ω·m`) or SI base symbols. Each
//! number gets an engineering prefix so that it reads between 1 and 1000. Bounds are first moved to the
//! shortest decimal within a few floats ([`Sci::snap`]), which removes the noise of outward rounding; then the
//! interval prints as a point (`3.3V`), a tolerance around a short nominal (`10kΩ ± 1%`, `10kΩ +5% -10%`), a
//! range (`4.5V .. 5.5V`), a deviation around zero in `%` or `ppm` (`± 2%`), a half-line (`>= 100nF`,
//! `<= 3A`), `any` or `empty`. Spellings follow spec section 2.3 (`Ω`/`Ohm`, `µ`/`u`, `±`/`+-`, `°`/`deg`,
//! `°C`/`degC`).
//!
//! Pure and deterministic: the result depends only on the arguments.

use core::cmp::Ordering;

use crate::num::{Bound, Interval, Limits, Rational, Sci};

use crate::units::{BASE_COUNT, Base, Dim, PREFERRED_SYMBOLS, Quantity, ResolvedUnit, UnitDef, UnitTable};

#[cfg(test)]
mod tests;

/// ASCII or Unicode spelling of the tokens that have both (spec section 2.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Spelling {
    #[default]
    Unicode,
    Ascii,
}

/// How [`format_quantity`] prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayOptions {
    pub spelling: Spelling,
    /// Significant digits per printed number (at least 1). Bounds that would print alike get more.
    pub max_digits: u32,
    /// A fixed suffix for lengths, resolved in the unit table (`mm` for board output). It wins over the unit
    /// the user wrote and is used without an engineering prefix.
    pub length_unit: Option<String>,
    /// How many floats a bound may move to reach a shorter decimal; covers the outward rounding of a few
    /// operations.
    pub snap_ulps: u32,
}

impl Default for DisplayOptions {
    fn default() -> DisplayOptions {
        DisplayOptions {
            spelling: Spelling::Unicode,
            max_digits: 4,
            length_unit: None,
            snap_ulps: 64,
        }
    }
}

impl DisplayOptions {
    /// The defaults in ASCII spelling.
    pub fn ascii() -> DisplayOptions {
        DisplayOptions {
            spelling: Spelling::Ascii,
            ..DisplayOptions::default()
        }
    }

    /// These options with lengths fixed to `suffix` (such as `mm`).
    pub fn with_length_unit(mut self, suffix: &str) -> DisplayOptions {
        self.length_unit = Some(suffix.to_owned());
        self
    }
}

/// The shortest readable form of `quantity`. `written` is the unit of the literal the value came from, if
/// known; it is used when its dimension matches, with its prefix kept while the number stays in
/// `[0.1, 1000)`.
pub fn format_quantity(
    quantity: &Quantity,
    table: &UnitTable,
    written: Option<&ResolvedUnit>,
    options: &DisplayOptions,
) -> String {
    format_range(quantity, None, table, written, options)
}

/// [`format_quantity`] around a known nominal (spec section 6) of the same dimension: a range that
/// contains it prints as a tolerance around it when the percentages are short (`10kΩ +5% -10%`), instead
/// of around the shortest value inside.
pub fn format_range(
    quantity: &Quantity,
    nominal: Option<&Quantity>,
    table: &UnitTable,
    written: Option<&ResolvedUnit>,
    options: &DisplayOptions,
) -> String {
    if quantity.si.is_empty() {
        return "empty".to_owned();
    }
    if quantity.si.is_entire() {
        // A nominal without bounds is a typical value.
        return match nominal.filter(|n| n.dim == quantity.dim && !n.si.is_entire()) {
            Some(typical) => format!("typ. {}", format_range(typical, None, table, written, options)),
            None => "any".to_owned(),
        };
    }
    let plan = plan(quantity.dim, table, written, options);
    let values = match &plan {
        Plan::Named { unit, .. } => to_unit(&quantity.si, unit),
        Plan::Plain | Plan::Product(_) => quantity.si.enclosure(),
    };
    let r = Renderer {
        table,
        plan: &plan,
        options,
    };
    let digits = options.max_digits.max(1);
    let lo = Sci::snap(values.lo(), options.snap_ulps);
    let hi = Sci::snap(values.hi(), options.snap_ulps);
    match (lo, hi) {
        (Some(lo), Some(hi)) => {
            match lo.cmp_value(&hi) {
                Ordering::Equal => return r.value(lo.round_to_digits(digits)),
                // Crossed snapping windows of a very narrow interval.
                Ordering::Greater => {
                    let point = Sci::shortest_in(values.lo(), values.hi()).unwrap_or(lo);
                    return r.value(point.round_to_digits(digits));
                }
                Ordering::Less => {}
            }
            if let Some(text) = r.symmetric_deviation(lo, hi, digits) {
                return text;
            }
            let given = nominal.filter(|n| n.dim == quantity.dim).and_then(|n| {
                let n = match &plan {
                    Plan::Named { unit, .. } => to_unit(&n.si, unit),
                    Plan::Plain | Plan::Product(_) => n.si.enclosure(),
                };
                Sci::shortest_in(n.lo(), n.hi())
            });
            if let Some(text) = given.and_then(|n| r.tolerance_around(lo, hi, n)) {
                return text;
            }
            if let Some(text) = r.tolerance(lo, hi) {
                return text;
            }
            let (lo, hi) = distinct_rounding(lo, hi, digits);
            format!("{} .. {}", r.value(lo), r.value(hi))
        }
        (Some(lo), None) => format!(">= {}", r.value(lo.round_to_digits(digits))),
        (None, Some(hi)) => format!("<= {}", r.value(hi.round_to_digits(digits))),
        (None, None) => "any".to_owned(),
    }
}

/// A dimension for messages: its declared name (`Resistance`), else its unit (`V/s`), `1` for a plain number.
pub fn format_dim(dim: Dim, table: &UnitTable, options: &DisplayOptions) -> String {
    if let Some(name) = table.dim_name(dim) {
        return name.to_owned();
    }
    if dim.is_none() {
        return "1".to_owned();
    }
    let plan = plan(dim, table, None, options);
    let r = Renderer {
        table,
        plan: &plan,
        options,
    };
    match &plan {
        Plan::Named { unit, .. } => r.symbol(&unit.symbol),
        Plan::Product(factors) => r.product_unit(factors, None),
        Plan::Plain => "1".to_owned(),
    }
}

/// The unit part of a displayed value.
enum Plan {
    Plain,
    Named {
        unit: Box<UnitDef>,
        prefix: PrefixChoice,
    },
    /// Coherent units with exponents, numerator first, each side in preference order.
    Product(Vec<Factor>),
}

enum PrefixChoice {
    /// This prefix exponent (or none), whatever the value.
    Fixed(Option<i32>, Option<String>),
    /// An engineering prefix; the written one while it keeps the number in `[0.1, 1000)`, and for zero.
    Engineering { written: Option<i32> },
}

struct Factor {
    symbol: String,
    prefixes: Option<String>,
    exp: i8,
    rank: usize,
}

fn plan(dim: Dim, table: &UnitTable, written: Option<&ResolvedUnit>, options: &DisplayOptions) -> Plan {
    if dim == Dim::LENGTH
        && let Some(suffix) = &options.length_unit
        && let Ok(fixed) = table.resolve(suffix)
        && fixed.unit.dim == dim
    {
        let prefix = fixed.prefix.as_ref();
        return Plan::Named {
            prefix: PrefixChoice::Fixed(prefix.map(|p| p.exponent), prefix.map(|p| p.symbol.clone())),
            unit: Box::new(fixed.unit),
        };
    }
    if let Some(w) = written.filter(|w| w.unit.dim == dim) {
        let exponent = w.prefix.as_ref().map(|p| p.exponent);
        let prefix = if w.unit.prefixes.is_some() {
            PrefixChoice::Engineering { written: exponent }
        } else {
            PrefixChoice::Fixed(exponent, w.prefix.as_ref().map(|p| p.symbol.clone()))
        };
        return Plan::Named {
            unit: Box::new(w.unit.clone()),
            prefix,
        };
    }
    if let Some(unit) = table.preferred_unit(dim) {
        return Plan::Named {
            unit: Box::new(unit.clone()),
            prefix: PrefixChoice::Engineering { written: None },
        };
    }
    if dim.is_none() {
        return Plan::Plain;
    }
    Plan::Product(factorize(dim, table))
}

fn to_unit(si: &Limits, unit: &UnitDef) -> Interval {
    if let Some(log) = unit.log {
        return si
            .div(&Limits::point(log.reference))
            .log10()
            .mul(&Limits::point(Bound::Exact(log.per)))
            .enclosure();
    }
    if unit.is_scaled_by(Rational::ONE) {
        return si.enclosure();
    }
    si.sub(&Limits::point(Bound::Exact(unit.offset)))
        .div(&Limits::point(unit.scale))
        .enclosure()
}

/// Rounds both bounds to `digits`, or to more if they would print alike.
fn distinct_rounding(lo: Sci, hi: Sci, digits: u32) -> (Sci, Sci) {
    for d in digits..=40 {
        let (a, b) = (lo.round_to_digits(d), hi.round_to_digits(d));
        if a.cmp_value(&b) != Ordering::Equal {
            return (a, b);
        }
    }
    (lo, hi)
}

fn rank_of(symbol: &str) -> usize {
    PREFERRED_SYMBOLS
        .iter()
        .position(|s| *s == symbol)
        .unwrap_or(PREFERRED_SYMBOLS.len())
}

/// Writes `dim` as the shortest product of at most two coherent named units (`V/s`, `Ω·m`, `m^2`), else
/// over the SI base symbols (`kg·m^2/s^3`).
fn factorize(dim: Dim, table: &UnitTable) -> Vec<Factor> {
    struct Block {
        symbol: String,
        prefixes: Option<String>,
        dim: Dim,
        rank: usize,
    }
    let mut blocks: Vec<Block> = Vec::new();
    for unit in table.units() {
        let coherent = unit.is_scaled_by(Rational::ONE);
        let (symbol, prefixes) =
            if unit.dim == Dim::MASS && Rational::pow10(-3).is_some_and(|milli| unit.is_scaled_by(milli)) {
                // The coherent unit of mass is the kilogram, written with its prefix already attached.
                ("kg".to_owned(), None)
            } else if coherent {
                (unit.symbol.clone(), unit.prefixes.clone())
            } else {
                continue;
            };
        if unit.dim.is_none() {
            continue;
        }
        let rank = rank_of(&unit.symbol);
        match blocks.iter_mut().find(|b| b.dim == unit.dim) {
            Some(b) if b.rank <= rank => {}
            Some(b) => {
                *b = Block {
                    symbol,
                    prefixes,
                    dim: unit.dim,
                    rank,
                }
            }
            None => blocks.push(Block {
                symbol,
                prefixes,
                dim: unit.dim,
                rank,
            }),
        }
    }
    // A reciprocal of a more preferred unit (`Hz` of `s`, `S` of `Ω`) only stands alone, never in a product.
    let inverse_of_better = |b: &Block| {
        blocks
            .iter()
            .any(|o| o.rank < b.rank && o.dim.checked_powi(-1) == Some(b.dim))
    };
    let usable: Vec<&Block> = blocks.iter().filter(|b| !inverse_of_better(b)).collect();
    const EXPS: [i8; 6] = [1, -1, 2, -2, 3, -3];
    type Choice = ((usize, u32, Vec<usize>), Vec<(usize, i8)>);
    let mut best: Option<Choice> = None;
    let mut consider = |parts: Vec<(usize, i8)>| {
        let mut ranks: Vec<usize> = parts.iter().map(|(i, _)| usable[*i].rank).collect();
        ranks.sort_unstable();
        let cost = (
            parts.len(),
            parts.iter().map(|(_, e)| u32::from(e.unsigned_abs())).sum(),
            ranks,
        );
        if best.as_ref().is_none_or(|(c, _)| cost < *c) {
            best = Some((cost, parts));
        }
    };
    for (i, a) in usable.iter().enumerate() {
        for ea in EXPS {
            let Some(da) = a.dim.checked_powi(ea) else {
                continue;
            };
            if da == dim {
                consider(vec![(i, ea)]);
            }
            for (j, b) in usable.iter().enumerate().skip(i + 1) {
                for eb in EXPS {
                    if b.dim.checked_powi(eb).and_then(|db| da.checked_mul(db)) == Some(dim) {
                        consider(vec![(i, ea), (j, eb)]);
                    }
                }
            }
        }
    }
    let mut factors: Vec<Factor> = match best {
        Some((_, parts)) => parts
            .into_iter()
            .map(|(i, exp)| Factor {
                symbol: usable[i].symbol.clone(),
                prefixes: usable[i].prefixes.clone(),
                exp,
                rank: usable[i].rank,
            })
            .collect(),
        None => base_factors(dim, table),
    };
    factors.sort_by_key(|f| (f.exp < 0, f.rank));
    factors
}

fn base_factors(dim: Dim, table: &UnitTable) -> Vec<Factor> {
    const BASES: [(Base, &str); BASE_COUNT] = [
        (Base::Length, "m"),
        (Base::Mass, "kg"),
        (Base::Time, "s"),
        (Base::Current, "A"),
        (Base::Temperature, "K"),
        (Base::Amount, "mol"),
        (Base::Luminosity, "cd"),
        (Base::Angle, "deg"),
    ];
    BASES
        .iter()
        .enumerate()
        .filter(|(_, (base, _))| dim.exponents[*base as usize] != 0)
        .map(|(order, (base, symbol))| Factor {
            symbol: (*symbol).to_owned(),
            prefixes: table.unit(symbol).and_then(|u| u.prefixes.clone()),
            exp: dim.exponents[*base as usize],
            rank: order,
        })
        .collect()
}

struct Renderer<'a> {
    table: &'a UnitTable,
    plan: &'a Plan,
    options: &'a DisplayOptions,
}

impl Renderer<'_> {
    fn unicode(&self) -> bool {
        self.options.spelling == Spelling::Unicode
    }

    /// A number with its unit, glued: `4.7µF`, `25°C`, `1V/µs`.
    fn value(&self, v: Sci) -> String {
        match self.plan {
            Plan::Plain => v.to_string(),
            Plan::Named { unit, prefix } => {
                let (exponent, symbol) = self.named_prefix(unit, prefix, v);
                format!("{}{}{}", v.shift(-exponent), symbol, self.symbol(&unit.symbol))
            }
            Plan::Product(factors) => {
                let prefixed = self.product_prefix(factors, v);
                let shift = prefixed.map_or(0, |(_, _, ideal)| ideal);
                format!(
                    "{}{}",
                    v.shift(-shift),
                    self.product_unit(factors, prefixed.map(|(i, p, _)| (i, p)))
                )
            }
        }
    }

    /// The prefix exponent and its spelled symbol (empty for none).
    fn named_prefix(&self, unit: &UnitDef, choice: &PrefixChoice, v: Sci) -> (i32, String) {
        match choice {
            PrefixChoice::Fixed(None, _) => (0, String::new()),
            PrefixChoice::Fixed(Some(exp), symbol) => {
                let spelled = unit
                    .prefixes
                    .as_deref()
                    .and_then(|set| self.prefix_symbol(set, *exp));
                (*exp, spelled.or_else(|| symbol.clone()).unwrap_or_default())
            }
            PrefixChoice::Engineering { written } => {
                let Some(set) = unit.prefixes.as_deref() else {
                    return (0, String::new());
                };
                if let Some(exp) = *written {
                    let m = v.shift(-exp).abs();
                    let readable = m.cmp_value(&Sci::new(1, -1)) != Ordering::Less
                        && m.cmp_value(&Sci::new(1, 3)) == Ordering::Less;
                    if (readable || v.is_zero())
                        && let Some(symbol) = self.prefix_symbol(set, exp)
                    {
                        return (exp, symbol);
                    }
                }
                if v.is_zero() {
                    return (0, String::new());
                }
                let ideal = engineering(v);
                match self.prefix_symbol(set, ideal) {
                    Some(symbol) if ideal != 0 => (ideal, symbol),
                    _ => (0, String::new()),
                }
            }
        }
    }

    /// For a product unit: the factor that takes the prefix, the prefix exponent, and the power of ten it
    /// removes from the number. A large value prefers a smaller denominator (`V/µs`), a small one a smaller
    /// numerator (`mV/s`).
    fn product_prefix(&self, factors: &[Factor], v: Sci) -> Option<(usize, i32, i32)> {
        if v.is_zero() {
            return None;
        }
        let ideal = engineering(v);
        if ideal == 0 {
            return None;
        }
        let num = factors
            .iter()
            .position(|f| f.exp > 0)
            .filter(|i| factors[*i].exp == 1);
        let den = factors
            .iter()
            .position(|f| f.exp < 0)
            .filter(|i| factors[*i].exp == -1);
        let order = if ideal > 0 {
            [(den, -ideal), (num, ideal)]
        } else {
            [(num, ideal), (den, -ideal)]
        };
        order.into_iter().find_map(|(index, p)| {
            let i = index?;
            let set = factors[i].prefixes.as_deref()?;
            self.prefix_symbol(set, p)?;
            Some((i, p, ideal))
        })
    }

    /// `V/µs`, `Ω·m`, `kg·m^2/(s^3·A)`; only negative exponents (`m^-1`) when nothing is in the numerator.
    fn product_unit(&self, factors: &[Factor], prefixed: Option<(usize, i32)>) -> String {
        let sep = if self.unicode() { "\u{b7}" } else { "*" };
        let part = |i: usize, f: &Factor, exp: i8| {
            let prefix = match prefixed {
                Some((at, p)) if at == i => f
                    .prefixes
                    .as_deref()
                    .and_then(|set| self.prefix_symbol(set, p))
                    .unwrap_or_default(),
                _ => String::new(),
            };
            let power = if exp == 1 {
                String::new()
            } else {
                format!("^{exp}")
            };
            format!("{prefix}{}{power}", self.symbol(&f.symbol))
        };
        let numerator: Vec<String> = factors
            .iter()
            .enumerate()
            .filter(|(_, f)| f.exp > 0)
            .map(|(i, f)| part(i, f, f.exp))
            .collect();
        if numerator.is_empty() {
            let all: Vec<String> = factors
                .iter()
                .enumerate()
                .map(|(i, f)| part(i, f, f.exp))
                .collect();
            return all.join(sep);
        }
        let denominator: Vec<String> = factors
            .iter()
            .enumerate()
            .filter(|(_, f)| f.exp < 0)
            .map(|(i, f)| part(i, f, -f.exp))
            .collect();
        let mut text = numerator.join(sep);
        match denominator.len() {
            0 => {}
            1 => text = format!("{text}/{}", denominator[0]),
            _ => text = format!("{text}/({})", denominator.join(sep)),
        }
        text
    }

    /// A deviation symmetric around zero in a dimensionless unit the caller chose (`%`, `ppm`): `± 2%`
    /// instead of `-2% .. 2%`. Plain numbers keep the range form.
    fn symmetric_deviation(&self, lo: Sci, hi: Sci, digits: u32) -> Option<String> {
        let Plan::Named { unit, .. } = self.plan else {
            return None;
        };
        if !unit.dim.is_none() || unit.is_affine() || unit.log.is_some() || !lo.checked_add(hi)?.is_zero() {
            return None;
        }
        let pm = if self.unicode() { "\u{b1}" } else { "+-" };
        Some(format!("{pm} {}", self.value(hi.round_to_digits(digits))))
    }

    /// `±`-style tolerance around the shortest nominal strictly inside, if it is shorter than the longer bound
    /// and the percentages are short: up to two digits when symmetric (`± 2.5%`), one digit per side
    /// otherwise (`+5% -10%`). Not for plain numbers, ratios and units with an offset (`°C`).
    fn tolerance(&self, lo: Sci, hi: Sci) -> Option<String> {
        let bound_digits = lo.digits().max(hi.digits());
        let mid = lo.checked_add(hi)?.checked_mul(Sci::new(5, -1))?;
        let nominal = (1..bound_digits)
            .take_while(|d| *d <= self.options.max_digits.max(1))
            .map(|d| mid.round_to_digits(d))
            .find(|c| lo.cmp_value(c) == Ordering::Less && c.cmp_value(&hi) == Ordering::Less)?;
        self.tolerance_around(lo, hi, nominal)
    }

    /// `±`-style tolerance around `nominal` within `lo ..= hi`, with the limits of [`Self::tolerance`].
    fn tolerance_around(&self, lo: Sci, hi: Sci, nominal: Sci) -> Option<String> {
        match self.plan {
            Plan::Named { unit, .. } if !unit.is_affine() && unit.log.is_none() && !unit.dim.is_none() => {}
            Plan::Product(_) => {}
            _ => return None,
        }
        if nominal.is_zero()
            || lo.cmp_value(&nominal) == Ordering::Greater
            || nominal.cmp_value(&hi) == Ordering::Greater
        {
            return None;
        }
        let hundred = Sci::new(1, 2);
        let size = nominal.abs();
        let percent = |d: Sci| d.checked_mul(hundred)?.checked_div_within(size, 2);
        let plus = percent(hi.checked_sub(nominal)?)?;
        let minus = percent(nominal.checked_sub(lo)?)?;
        if plus.cmp_value(&hundred) != Ordering::Less || minus.cmp_value(&hundred) != Ordering::Less {
            return None;
        }
        let nominal = self.value(nominal);
        if plus == minus {
            let pm = if self.unicode() { "\u{b1}" } else { "+-" };
            Some(format!("{nominal} {pm} {plus}%"))
        } else if plus.digits() == 1 && minus.digits() == 1 {
            Some(format!("{nominal} +{plus}% -{minus}%"))
        } else {
            None
        }
    }

    /// A unit symbol in the chosen spelling ([`crate::units::STANDARD_SPELLINGS`]); other symbols stay as declared.
    fn symbol(&self, symbol: &str) -> String {
        match crate::units::spelling_of(symbol) {
            Some(pair) if pair.kind == crate::units::SpellingKind::Unit => {
                let spelled = if self.unicode() { pair.unicode } else { pair.ascii };
                spelled.to_owned()
            }
            _ => symbol.to_owned(),
        }
    }

    /// The symbol of the prefix with this exponent in `set`, in the chosen spelling: `µ` (U+00B5) or `u`.
    fn prefix_symbol(&self, set: &str, exponent: i32) -> Option<String> {
        let candidates: Vec<&str> = self
            .table
            .prefixes(set)
            .filter(|p| p.exponent == exponent)
            .map(|p| p.symbol.as_str())
            .collect();
        let pick = if self.unicode() {
            candidates
                .iter()
                .find(|s| **s == "\u{b5}")
                .or_else(|| candidates.iter().find(|s| !s.is_ascii()))
        } else {
            candidates.iter().find(|s| s.is_ascii())
        };
        pick.or_else(|| candidates.first()).map(|s| (*s).to_owned())
    }
}

/// The multiple of three at or below the leading digit's power of ten: the number then reads in `[1, 1000)`.
fn engineering(v: Sci) -> i32 {
    v.leading_exponent().div_euclid(3) * 3
}
