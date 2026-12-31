//! Reading what a user typed into a quantity field: the value forms of spec sections 2.4 and 5.3 that a
//! single field can hold, printed back by `zap_base::units::format_range`.

use zap_base::num::{Decimal, Limits};
use zap_base::units::{Dim, DisplayOptions, Quantity, ResolvedUnit, UnitTable, format_dim, format_range};

/// Why a quantity field's text is not a value.
#[inception::error]
pub enum QuantityError {
    #[code("kit.quantity.empty")]
    #[description("Enter a value.")]
    Empty,
    #[code("kit.quantity.number")]
    #[description("Expected a number.")]
    Number { text: String },
    #[code("kit.quantity.unit")]
    #[description("The unit is not known.")]
    Unit { unit: String },
    #[code("kit.quantity.dimension")]
    #[description("The value has the wrong kind of unit.")]
    Dimension { expected: String, found: String },
    #[code("kit.quantity.syntax")]
    #[description("Could not read the value.")]
    Syntax { rest: String },
    #[code("kit.quantity.order")]
    #[description("The lower bound is above the upper bound.")]
    Order,
    #[code("kit.quantity.tolerance")]
    #[description("A tolerance is at least 0, and a relative minus side is below 100%.")]
    Tolerance,
}

impl QuantityError {
    /// A one-line message for the field's error state.
    pub fn message(&self) -> gpui::SharedString {
        match self.kind() {
            QuantityErrorKind::Empty => t!("quantity-empty"),
            QuantityErrorKind::Number { text } => t!("quantity-number", text = text),
            QuantityErrorKind::Unit { unit } => t!("quantity-unit", unit = unit),
            QuantityErrorKind::Dimension { expected, found } => {
                t!("quantity-dimension", expected = expected, found = found)
            }
            QuantityErrorKind::Syntax { rest } => t!("quantity-syntax", rest = rest),
            QuantityErrorKind::Order => t!("quantity-order"),
            QuantityErrorKind::Tolerance => t!("quantity-tolerance"),
        }
    }
}

/// What a quantity field accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuantitySpec {
    /// The dimension the value must have; `None` accepts any.
    pub dim: Option<Dim>,
    /// The unit assumed for bare numbers and bare prefixes (`10k` in a resistance field is `10kΩ`).
    pub unit: Option<String>,
}

impl QuantitySpec {
    pub fn any() -> QuantitySpec {
        QuantitySpec {
            dim: None,
            unit: None,
        }
    }

    /// A field for `dim` with `unit` as the default unit.
    pub fn of(dim: Dim, unit: &str) -> QuantitySpec {
        QuantitySpec {
            dim: Some(dim),
            unit: Some(unit.to_owned()),
        }
    }
}

/// A parsed field value: the set it denotes, its nominal (for tolerances) and the unit it was written in.
#[derive(Clone, Debug)]
pub struct ParsedQuantity {
    pub quantity: Quantity,
    pub nominal: Option<Quantity>,
    pub written: Option<ResolvedUnit>,
}

impl ParsedQuantity {
    /// The canonical text of the value (`10kΩ ± 1%`).
    pub fn display(&self, table: &UnitTable, options: &DisplayOptions) -> String {
        format_range(
            &self.quantity,
            self.nominal.as_ref(),
            table,
            self.written.as_ref(),
            options,
        )
    }
}

/// Reads `text`: `10kΩ`, `10k` (with a default unit), `10kΩ ± 1%`, `10kΩ +- 500Ω`, `10kΩ +5% -10%`,
/// `4.5V .. 5.5V`, `>= 100nF`, `<= 3A`, in Unicode or ASCII spelling.
pub fn parse_quantity(
    text: &str,
    table: &UnitTable,
    spec: &QuantitySpec,
) -> Result<ParsedQuantity, QuantityError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(QuantityError::empty());
    }
    let parsed = if let Some(rest) = text.strip_prefix(">=").or_else(|| text.strip_prefix('≥')) {
        let (value, written) = whole_value(rest, table, spec)?;
        ParsedQuantity {
            quantity: Quantity::new(value.dim, Limits::between(value.si.lower(), None)),
            nominal: None,
            written,
        }
    } else if let Some(rest) = text.strip_prefix("<=").or_else(|| text.strip_prefix('≤')) {
        let (value, written) = whole_value(rest, table, spec)?;
        ParsedQuantity {
            quantity: Quantity::new(value.dim, Limits::between(None, value.si.upper())),
            nominal: None,
            written,
        }
    } else if let Some((a, b)) = text.split_once("..") {
        let (lo, written) = whole_value(a, table, spec)?;
        let (hi, _) = whole_value(b, table, spec)?;
        if lo.dim != hi.dim {
            return Err(dimension_error(table, lo.dim, hi.dim));
        }
        if hi.si.all_lt(&lo.si) {
            return Err(QuantityError::order());
        }
        ParsedQuantity {
            quantity: Quantity {
                dim: lo.dim,
                si: lo.si.hull(&hi.si),
            },
            nominal: None,
            written,
        }
    } else {
        let (nominal, written, rest) = value(text, table, spec)?;
        let rest = rest.trim();
        if rest.is_empty() {
            ParsedQuantity {
                quantity: nominal,
                nominal: None,
                written,
            }
        } else {
            let (minus, plus) = tolerance(rest, table)?;
            let quantity = apply_tolerance(&nominal, &minus, &plus, table)?;
            ParsedQuantity {
                quantity,
                nominal: Some(nominal),
                written,
            }
        }
    };
    if let Some(dim) = spec.dim
        && parsed.quantity.dim != dim
    {
        return Err(dimension_error(table, dim, parsed.quantity.dim));
    }
    Ok(parsed)
}

fn dimension_error(table: &UnitTable, expected: Dim, found: Dim) -> QuantityError {
    let options = DisplayOptions::default();
    QuantityError::dimension(
        format_dim(expected, table, &options),
        format_dim(found, table, &options),
    )
}

/// A value that must use up all of `text`.
fn whole_value(
    text: &str,
    table: &UnitTable,
    spec: &QuantitySpec,
) -> Result<(Quantity, Option<ResolvedUnit>), QuantityError> {
    let (q, written, rest) = value(text.trim(), table, spec)?;
    if !rest.trim().is_empty() {
        return Err(QuantityError::syntax(rest.trim().to_owned()));
    }
    Ok((q, written))
}

/// A number and its unit suffix at the start of `text`; returns the rest.
fn value<'t>(
    text: &'t str,
    table: &UnitTable,
    spec: &QuantitySpec,
) -> Result<(Quantity, Option<ResolvedUnit>, &'t str), QuantityError> {
    let (number, rest) = split_number(text)?;
    let (suffix, rest) = split_suffix(rest);
    let (quantity, written) = with_unit(number, suffix, table, spec)?;
    Ok((quantity, written, rest))
}

fn with_unit(
    number: Decimal,
    suffix: &str,
    table: &UnitTable,
    spec: &QuantitySpec,
) -> Result<(Quantity, Option<ResolvedUnit>), QuantityError> {
    let wanted = |r: &ResolvedUnit| spec.dim.is_none_or(|d| d == r.unit.dim);
    let direct = if suffix.is_empty() {
        None
    } else {
        table.resolve(suffix).ok()
    };
    let with_default = spec
        .unit
        .as_ref()
        .and_then(|unit| table.resolve(&format!("{suffix}{unit}")).ok());
    let resolved = match (direct, with_default) {
        (Some(d), _) if wanted(&d) => Some(d),
        (_, Some(d)) if wanted(&d) => Some(d),
        (Some(d), _) => Some(d),
        (None, Some(d)) => Some(d),
        (None, None) if suffix.is_empty() => None,
        (None, None) => return Err(QuantityError::unit(suffix.to_owned())),
    };
    Ok(match resolved {
        Some(r) => (Quantity::new(r.unit.dim, r.to_si(number)), Some(r)),
        None => (Quantity::new(Dim::NONE, Limits::point(number)), None),
    })
}

/// One side of a tolerance: relative (a ratio) or absolute (same dimension as the nominal).
#[derive(Clone, Copy, Debug)]
enum Side {
    Relative(Limits),
    Absolute(Quantity),
}

fn tolerance(text: &str, table: &UnitTable) -> Result<(Side, Side), QuantityError> {
    for symmetric in ["±", "+-", "+/-"] {
        if let Some(rest) = text.strip_prefix(symmetric) {
            let side = side(rest.trim(), table)?;
            return Ok((side, side));
        }
    }
    // `+a -b` or `-b +a`.
    let mut plus = None;
    let mut minus = None;
    let mut rest = text;
    while !rest.is_empty() {
        let (sign, after) = match rest.chars().next() {
            Some('+') => ('+', &rest[1..]),
            Some('-') => ('-', &rest[1..]),
            _ => return Err(QuantityError::syntax(rest.to_owned())),
        };
        let end = after
            .trim_start()
            .find(['+', '-'])
            .map(|i| i + (after.len() - after.trim_start().len()));
        let (part, next) = match end {
            // A sign inside an exponent (`1e-3`) is not a separator.
            Some(i) if i > 0 && !after[..i].trim_end().ends_with(['e', 'E']) => after.split_at(i),
            _ => (after, ""),
        };
        let side = side(part.trim(), table)?;
        match sign {
            '+' if plus.is_none() => plus = Some(side),
            '-' if minus.is_none() => minus = Some(side),
            _ => return Err(QuantityError::syntax(rest.to_owned())),
        }
        rest = next.trim();
    }
    match (minus, plus) {
        (Some(m), Some(p)) => Ok((m, p)),
        _ => Err(QuantityError::syntax(text.to_owned())),
    }
}

fn side(text: &str, table: &UnitTable) -> Result<Side, QuantityError> {
    let (number, rest) = split_number(text)?;
    let (suffix, rest) = split_suffix(rest);
    if !rest.trim().is_empty() {
        return Err(QuantityError::syntax(rest.trim().to_owned()));
    }
    let (q, _) = with_unit(number, suffix, table, &QuantitySpec::any())?;
    if q.si.all_lt(&Limits::point(0i64)) {
        return Err(QuantityError::tolerance());
    }
    Ok(if q.dim == Dim::NONE {
        Side::Relative(q.si)
    } else {
        Side::Absolute(q)
    })
}

fn apply_tolerance(
    nominal: &Quantity,
    minus: &Side,
    plus: &Side,
    table: &UnitTable,
) -> Result<Quantity, QuantityError> {
    let one = Limits::point(1i64);
    let n = nominal.si;
    let bound = |side: &Side, up: bool| -> Result<Limits, QuantityError> {
        match side {
            Side::Relative(r) => {
                if !up && !r.all_lt(&one) {
                    return Err(QuantityError::tolerance());
                }
                let factor = if up { one.add(r) } else { one.sub(r) };
                Ok(n.mul(&factor))
            }
            Side::Absolute(q) => {
                if q.dim != nominal.dim {
                    return Err(dimension_error(table, nominal.dim, q.dim));
                }
                Ok(if up { n.add(&q.si) } else { n.sub(&q.si) })
            }
        }
    };
    let lo = bound(minus, false)?;
    let hi = bound(plus, true)?;
    Ok(Quantity {
        dim: nominal.dim,
        si: lo.hull(&hi),
    })
}

/// Splits a leading decimal number (`-4.7`, `1e-3`, `.5`) off `text`.
fn split_number(text: &str) -> Result<(Decimal, &str), QuantityError> {
    let bytes = text.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end = 1;
    }
    let digits_start = end;
    while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.' || bytes[end] == b'_') {
        end += 1;
    }
    if end == digits_start {
        let word: String = text.chars().take_while(|c| !c.is_whitespace()).collect();
        return Err(QuantityError::number(word));
    }
    // An exponent only when digits follow (`1e3`), so `1e` stays a number with unit `e`.
    if end < bytes.len() && matches!(bytes[end], b'e' | b'E') {
        let mut k = end + 1;
        if k < bytes.len() && matches!(bytes[k], b'+' | b'-') {
            k += 1;
        }
        let exp_digits = k;
        while k < bytes.len() && bytes[k].is_ascii_digit() {
            k += 1;
        }
        if k > exp_digits {
            end = k;
        }
    }
    let literal: String = text[..end].chars().filter(|&c| c != '_').collect();
    let number = Decimal::parse(&literal).map_err(|_| QuantityError::number(text[..end].to_owned()))?;
    Ok((number, &text[end..]))
}

/// Splits a unit suffix (letters, `µ`, `Ω`, `°`, `%`, `/`) off `text`; whitespace before it is allowed.
fn split_suffix(text: &str) -> (&str, &str) {
    let trimmed = text.trim_start();
    let end = trimmed
        .char_indices()
        .find(|&(_, c)| {
            !(c.is_alphabetic() || matches!(c, '%' | '°' | 'µ' | '\u{3a9}' | '\u{2126}' | '/' | '²' | '³'))
        })
        .map_or(trimmed.len(), |(i, _)| i);
    (&trimmed[..end], &trimmed[end..])
}
