use core::fmt;
use std::collections::BTreeMap;

use crate::field::{Atom, ValueSet};
use zap_base::num::{Decimal, Limits};
use zap_base::units::{Dim, Quantity};

#[cfg(test)]
mod tests;

/// A value in plain form (`docs/03-language.typ`, "The data model"): every notation of the language
/// desugars to one of these. Equality ([`Value::same`]) compares quantity bounds and decimals
/// structurally, so two values are equal exactly when they were written alike.
///
/// [`Display`](fmt::Display) is a debug rendering, not source text: quantities print in SI base units
/// (`3.3 m^2*kg*s^-3*A^-1`, not `3.3V`), tolerances as ratios, strings with Rust escapes. Source text is
/// produced by the formatter.
#[derive(Clone, Debug)]
pub enum Value {
    /// A count or index. There is no implicit conversion between integers and quantities.
    Int(i64),
    /// A dimensionless exact decimal as written (`0.5`, `25%` is `0.25`).
    Number(Decimal),
    /// Boxed: most values of a design are small, and two exact bounds are not.
    Quantity(Box<Quantity>),
    Bool(bool),
    Str(String),
    /// An enum variant, possibly carrying data (`Battery { cells: 2, .. }`).
    Variant {
        ty: String,
        variant: Atom,
        fields: BTreeMap<String, Value>,
    },
    Struct {
        ty: String,
        fields: BTreeMap<String, Value>,
    },
    List(Vec<Value>),
    Range(Box<Range>),
}

/// The kind of a value, as far as sets are concerned. A count (`Int`) is its own kind: the language has
/// no implicit conversion between integers and quantities, so a range or choice that mixes counts with
/// numbers or quantities has no set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Int,
    Number,
    Quantity,
    Bool,
    Str,
    Variant,
    Struct,
    List,
    Range,
}

/// `Range<T>` in its plain form (spec section 6): `Range { min, max, nominal }`, a union written with `|`, or
/// `Range::Any`. Every sugar reduces to it (`10kΩ ± 1%` is `{ min: 9.9kΩ, max: 10.1kΩ, nominal: 10kΩ }`).
/// The nominal is the intended value; it is no part of the set ([`Range::to_set`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Range {
    /// `Range { min, max, nominal }`: a `None` end is infinite, a `None` nominal is none.
    Span {
        min: Option<Value>,
        max: Option<Value>,
        nominal: Option<Value>,
    },
    /// `a | b`: the union of the sets of its members (values, or ranges as [`Value::Range`]).
    Union(Vec<Value>),
    Any,
}

impl Value {
    pub fn quantity(dim: Dim, si: impl Into<Limits>) -> Value {
        Value::Quantity(Box::new(Quantity { dim, si: si.into() }))
    }
    pub fn variant(ty: impl Into<String>, variant: impl Into<Atom>) -> Value {
        Value::Variant {
            ty: ty.into(),
            variant: variant.into(),
            fields: BTreeMap::new(),
        }
    }
    pub fn range(range: Range) -> Value {
        Value::Range(Box::new(range))
    }

    pub fn kind(&self) -> ValueKind {
        match self {
            Value::Int(_) => ValueKind::Int,
            Value::Number(_) => ValueKind::Number,
            Value::Quantity(_) => ValueKind::Quantity,
            Value::Bool(_) => ValueKind::Bool,
            Value::Str(_) => ValueKind::Str,
            Value::Variant { .. } => ValueKind::Variant,
            Value::Struct { .. } => ValueKind::Struct,
            Value::List(_) => ValueKind::List,
            Value::Range(_) => ValueKind::Range,
        }
    }

    /// The set of values this value stands for, when it has one: quantities and numbers become intervals,
    /// counts dimensionless intervals, booleans boolean sets, data-less variants atoms, ranges their
    /// bounds ([`Range::to_set`]). `None` for strings, structs, lists, variants with data and ranges
    /// without a set.
    pub fn to_set(&self) -> Option<ValueSet> {
        match self {
            Value::Int(i) => Some(ValueSet::quantity(Dim::NONE, Limits::point(*i))),
            Value::Number(d) => Some(ValueSet::exact(Dim::NONE, *d)),
            Value::Quantity(q) => Some(ValueSet::quantity(q.dim, q.si)),
            Value::Bool(b) => Some(ValueSet::boolean(*b)),
            Value::Variant { variant, fields, .. } if fields.is_empty() => {
                Some(ValueSet::atoms([variant.clone()]))
            }
            Value::Range(range) => range.to_set(),
            Value::Variant { .. } | Value::Str(_) | Value::Struct { .. } | Value::List(_) => None,
        }
    }

    /// Structural identity; see the type documentation.
    pub fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Quantity(a), Value::Quantity(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (
                Value::Variant {
                    ty: ta,
                    variant: va,
                    fields: fa,
                },
                Value::Variant {
                    ty: tb,
                    variant: vb,
                    fields: fb,
                },
            ) => ta == tb && va == vb && fields_same(fa, fb),
            (Value::Struct { ty: ta, fields: fa }, Value::Struct { ty: tb, fields: fb }) => {
                ta == tb && fields_same(fa, fb)
            }
            (Value::List(a), Value::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y)),
            (Value::Range(a), Value::Range(b)) => a == b,
            _ => false,
        }
    }
}

fn fields_same(a: &BTreeMap<String, Value>, b: &BTreeMap<String, Value>) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|((ka, va), (kb, vb))| ka == kb && va.same(vb))
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        self.same(other)
    }
}

/// The interval and dimension of a numeric value.
fn numeric(value: &Value) -> Option<(Dim, Limits)> {
    match value.to_set()? {
        ValueSet::Quantity(q) => Some((q.dim(), q.hull())),
        _ => None,
    }
}

/// Counts and non-counts are not mixed in one range (see [`ValueKind`]).
fn one_count_kind<'a>(values: impl IntoIterator<Item = &'a Value>) -> bool {
    let mut counts = values.into_iter().map(|v| v.kind() == ValueKind::Int);
    match counts.next() {
        Some(first) => counts.all(|c| c == first),
        None => true,
    }
}

/// An end of a range: `Some(None)` when it is missing (infinite), `None` when it is no number.
fn end(value: Option<&Value>) -> Option<Option<(Dim, Limits)>> {
    match value {
        None => Some(None),
        Some(v) => numeric(v).map(Some),
    }
}

impl Range {
    /// The bounds as a value set; `None` if the range mixes kinds (counts and numbers count as different
    /// kinds) or dimensions, or has no set form. A union of quantities (`1V | 5V`) is the exact union of its
    /// members, not their hull: a later `must(3V)` must not pass.
    pub fn to_set(&self) -> Option<ValueSet> {
        match self {
            Range::Span { min, max, .. } => {
                let ends: Vec<&Value> = min.iter().chain(max.iter()).collect();
                if !one_count_kind(ends.iter().copied()) {
                    return None;
                }
                let lo = end(min.as_ref())?;
                let hi = end(max.as_ref())?;
                let dim = match (lo, hi) {
                    (Some((a, _)), Some((b, _))) if a != b => return None,
                    (Some((d, _)), _) | (_, Some((d, _))) => d,
                    (None, None) => return Some(ValueSet::Any),
                };
                let lo = lo.and_then(|(_, set)| set.lower());
                let hi = hi.and_then(|(_, set)| set.upper());
                Some(ValueSet::quantity(dim, Limits::between(lo, hi)))
            }
            Range::Union(values) => {
                if !one_count_kind(values) {
                    return None;
                }
                let sets = values.iter().map(Value::to_set).collect::<Option<Vec<_>>>()?;
                let mut acc = ValueSet::Empty;
                for set in &sets {
                    acc = acc.union(set).ok()?;
                }
                Some(acc)
            }
            Range::Any => Some(ValueSet::Any),
        }
    }

    /// The single value `value`: a point whose nominal is itself.
    pub fn point(value: Value) -> Range {
        Range::Span {
            min: Some(value.clone()),
            max: Some(value.clone()),
            nominal: Some(value),
        }
    }

    /// The nominal, if the range has one.
    pub fn nominal(&self) -> Option<&Value> {
        match self {
            Range::Span { nominal, .. } => nominal.as_ref(),
            Range::Union(_) | Range::Any => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(i) => write!(f, "{i}"),
            Value::Number(d) => write!(f, "{d}"),
            Value::Quantity(q) => write!(f, "{}", ValueSet::quantity(q.dim, q.si)),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Str(s) => write!(f, "{s:?}"),
            Value::Variant { variant, fields, .. } => {
                write!(f, "{variant}")?;
                fmt_fields(f, fields)
            }
            Value::Struct { ty, fields } => {
                write!(f, "{ty}")?;
                fmt_fields(f, fields)
            }
            Value::List(values) => {
                f.write_str("[")?;
                for (i, value) in values.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{value}")?;
                }
                f.write_str("]")
            }
            Value::Range(range) => write!(f, "{range}"),
        }
    }
}

fn fmt_fields(f: &mut fmt::Formatter<'_>, fields: &BTreeMap<String, Value>) -> fmt::Result {
    if fields.is_empty() {
        return Ok(());
    }
    // Data without names is kept as `"0"`, `"1"`, …; the language writes it in parentheses.
    let unnamed: Option<Vec<&Value>> = (0..fields.len()).map(|i| fields.get(&i.to_string())).collect();
    if let Some(values) = unnamed {
        f.write_str("(")?;
        for (i, value) in values.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{value}")?;
        }
        return f.write_str(")");
    }
    f.write_str(" { ")?;
    for (i, (name, value)) in fields.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{name}: {value}")?;
    }
    f.write_str(" }")
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Range::Span { min, max, nominal } => {
                match (min, max) {
                    (Some(a), Some(b)) if a.same(b) => write!(f, "{a}")?,
                    (Some(a), Some(b)) => write!(f, "{a} .. {b}")?,
                    (Some(a), None) => write!(f, ">= {a}")?,
                    (None, Some(b)) => write!(f, "<= {b}")?,
                    (None, None) => f.write_str("any")?,
                }
                match (nominal, min) {
                    (Some(n), Some(a)) if max.as_ref().is_some_and(|b| a.same(b) && a.same(n)) => Ok(()),
                    (Some(n), _) => write!(f, " (nominal {n})"),
                    (None, _) => Ok(()),
                }
            }
            Range::Union(values) => {
                for (i, value) in values.iter().enumerate() {
                    if i > 0 {
                        f.write_str(" | ")?;
                    }
                    write!(f, "{value}")?;
                }
                Ok(())
            }
            Range::Any => f.write_str("any"),
        }
    }
}
