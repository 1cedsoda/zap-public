use core::cmp::Ordering;
use core::fmt;
use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::num::{Bound, Decimal, Limits};
use zap_base::units::Dim;

use crate::field::FieldError;

#[cfg(test)]
mod tests;

/// One variant of an enum field, by name (`Supply`, `V3_3`). Atoms order by name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Atom(String);

impl Atom {
    pub fn new(name: impl Into<String>) -> Atom {
        Atom(name.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Atom {
    fn from(name: &str) -> Atom {
        Atom(name.to_owned())
    }
}

impl fmt::Display for Atom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A non-empty set of booleans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoolSet {
    False,
    True,
    Both,
}

impl BoolSet {
    pub fn has(self, value: bool) -> bool {
        match self {
            BoolSet::False => !value,
            BoolSet::True => value,
            BoolSet::Both => true,
        }
    }
    /// `None` when neither value is allowed.
    pub fn from_flags(allows_false: bool, allows_true: bool) -> Option<BoolSet> {
        match (allows_false, allows_true) {
            (true, true) => Some(BoolSet::Both),
            (true, false) => Some(BoolSet::False),
            (false, true) => Some(BoolSet::True),
            (false, false) => None,
        }
    }
}

/// The kind of a value set; two sets combine only when their kinds agree (`Any` and `Empty` combine with
/// everything).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SetKind {
    Any,
    Empty,
    Quantity(Dim),
    Discrete,
    Bool,
}

/// A non-empty union of closed intervals of one dimension, in SI units.
///
/// Invariant (kept by every constructor): the parts are non-empty, sorted ascending and separated by gaps
/// (touching or overlapping parts are merged). So each set of reals has exactly one representation, and
/// `3.3V | 5V` is two parts, not the hull `3.3V .. 5V`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct QuantitySet {
    dim: Dim,
    /// Shared, since sets are copied far more often than made: into bounds, events and results.
    parts: Arc<[Limits]>,
}

impl QuantitySet {
    /// `None` when every part is empty.
    fn new(dim: Dim, parts: impl IntoIterator<Item = Limits>) -> Option<QuantitySet> {
        let parts = Limits::disjoint(parts);
        (!parts.is_empty()).then(|| QuantitySet {
            dim,
            parts: parts.into(),
        })
    }

    pub fn dim(&self) -> Dim {
        self.dim
    }
    /// The disjoint parts, ascending; never empty.
    pub fn parts(&self) -> &[Limits] {
        &self.parts
    }
    /// The smallest single interval containing every part.
    pub fn hull(&self) -> Limits {
        match &*self.parts {
            [one] => *one,
            parts => parts.iter().fold(Limits::EMPTY, |acc, part| acc.hull(part)),
        }
    }
    pub fn contains(&self, x: impl Into<Bound>) -> bool {
        self.contains_limits(&Limits::point(x))
    }
    /// Whether every bound is exact.
    pub fn is_exact(&self) -> bool {
        self.parts.iter().all(Limits::is_exact)
    }
    /// `other ⊆ self` for one interval: it must lie inside a single part, since parts are separated by gaps.
    pub fn contains_limits(&self, other: &Limits) -> bool {
        other.is_empty() || self.parts.iter().any(|part| part.contains_limits(other))
    }
    /// The point of the set closest to `x` (`x` itself when contained); a tie goes to the lower part.
    pub fn nearest(&self, x: Bound) -> Bound {
        let point = Limits::point(x);
        let mut best: Option<(Bound, Limits)> = None;
        for part in self.parts.iter() {
            let candidate = if part.contains_limits(&point) {
                return x;
            } else if point.all_lt(part) {
                part.lower()
            } else {
                part.upper()
            };
            let Some(candidate) = candidate else { continue };
            let distance = Limits::point(candidate.sub(&x)).abs();
            if best.as_ref().is_none_or(|(_, nearest)| distance.all_lt(nearest)) {
                best = Some((candidate, distance));
            }
        }
        best.map_or(x, |(candidate, _)| candidate)
    }

    fn intersect(&self, other: &QuantitySet) -> Option<QuantitySet> {
        if let ([a], [b]) = (&*self.parts, &*other.parts) {
            let both = a.intersect(b);
            return (!both.is_empty()).then(|| QuantitySet {
                dim: self.dim,
                parts: Arc::new([both]),
            });
        }
        let pieces = self
            .parts
            .iter()
            .flat_map(|a| other.parts.iter().map(move |b| a.intersect(b)));
        QuantitySet::new(self.dim, pieces)
    }
    fn union(&self, other: &QuantitySet) -> Option<QuantitySet> {
        QuantitySet::new(self.dim, self.parts.iter().chain(other.parts.iter()).copied())
    }
    fn is_subset(&self, other: &QuantitySet) -> bool {
        self.parts.iter().all(|part| other.contains_limits(part))
    }
    fn canonical_cmp(&self, other: &QuantitySet) -> Ordering {
        let pairwise = self
            .parts
            .iter()
            .zip(other.parts.iter())
            .fold(Ordering::Equal, |order, (a, b)| {
                order.then_with(|| a.canonical_cmp(b))
            });
        self.dim
            .cmp(&other.dim)
            .then(pairwise)
            .then(self.parts.len().cmp(&other.parts.len()))
    }
}

/// A non-empty set of enum atoms.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AtomSet(BTreeSet<Atom>);

impl AtomSet {
    pub fn atoms(&self) -> &BTreeSet<Atom> {
        &self.0
    }
    pub fn contains(&self, atom: &Atom) -> bool {
        self.0.contains(atom)
    }
}

/// The set of values a field may take: the *must* layer.
///
/// Sets form a lattice under [`ValueSet::intersect`] (meet) and [`ValueSet::union`] (join) with
/// [`ValueSet::Any`] as top and [`ValueSet::Empty`] as bottom. A quantity set is a union of ranges in
/// SI units with its dimension ([`QuantitySet`]), exact wherever its bounds are ([`Limits`]); a discrete set is a finite set of enum atoms.
/// The payloads can only be built through the constructors, which turn every empty set into `Empty`;
/// equality ([`ValueSet::same`], `==`) compares bounds as [`Bound`] does.
#[derive(Clone, Debug)]
pub enum ValueSet {
    Any,
    Empty,
    Quantity(QuantitySet),
    Discrete(AtomSet),
    Bool(BoolSet),
}

impl ValueSet {
    pub const ANY_BOOL: ValueSet = ValueSet::Bool(BoolSet::Both);

    /// The values between two bounds. Exact bounds stay exact; an [`zap_base::num::Interval`] contributes the
    /// values of its two floats.
    pub fn quantity(dim: Dim, si: impl Into<Limits>) -> ValueSet {
        let si = si.into();
        if si.is_empty() {
            return ValueSet::Empty;
        }
        ValueSet::Quantity(QuantitySet {
            dim,
            parts: Arc::new([si]),
        })
    }
    /// The union of the given intervals (`3.3V | 5V`); empty parts are dropped, overlapping ones merged.
    pub fn quantity_parts<L: Into<Limits>>(dim: Dim, parts: impl IntoIterator<Item = L>) -> ValueSet {
        match QuantitySet::new(dim, parts.into_iter().map(Into::into)) {
            Some(set) => ValueSet::Quantity(set),
            None => ValueSet::Empty,
        }
    }
    /// Every value of the dimension: the declared kind of a quantity field before any statement.
    pub fn quantity_any(dim: Dim) -> ValueSet {
        ValueSet::quantity(dim, Limits::ENTIRE)
    }

    /// The decimal `si` in SI units.
    pub fn exact(dim: Dim, si: Decimal) -> ValueSet {
        ValueSet::quantity(dim, Limits::point(si))
    }

    /// The decimal range `lo ..= hi`; empty when `lo > hi`.
    pub fn exact_between(dim: Dim, lo: Decimal, hi: Decimal) -> ValueSet {
        ValueSet::quantity(dim, Limits::new(lo, hi))
    }
    pub fn atoms<A: Into<Atom>>(atoms: impl IntoIterator<Item = A>) -> ValueSet {
        ValueSet::from_atoms(atoms.into_iter().map(Into::into).collect())
    }
    pub fn from_atoms(atoms: BTreeSet<Atom>) -> ValueSet {
        if atoms.is_empty() {
            ValueSet::Empty
        } else {
            ValueSet::Discrete(AtomSet(atoms))
        }
    }
    pub fn boolean(value: bool) -> ValueSet {
        ValueSet::Bool(if value { BoolSet::True } else { BoolSet::False })
    }

    pub fn kind(&self) -> SetKind {
        match self {
            ValueSet::Any => SetKind::Any,
            ValueSet::Empty => SetKind::Empty,
            ValueSet::Quantity(q) => SetKind::Quantity(q.dim),
            ValueSet::Discrete(_) => SetKind::Discrete,
            ValueSet::Bool(_) => SetKind::Bool,
        }
    }
    pub fn kind_name(&self) -> &'static str {
        match self.kind() {
            SetKind::Any => "any",
            SetKind::Empty => "empty",
            SetKind::Quantity(_) => "quantity",
            SetKind::Discrete => "enum",
            SetKind::Bool => "bool",
        }
    }
    pub fn is_empty(&self) -> bool {
        matches!(self, ValueSet::Empty)
    }
    pub fn is_any(&self) -> bool {
        matches!(self, ValueSet::Any)
    }
    /// The hull of a quantity set: `Any` is the entire line and `Empty` the empty interval; `None` for
    /// discrete and boolean sets. The hull may contain values the set excludes; see [`ValueSet::parts`].
    pub fn hull(&self) -> Option<Limits> {
        match self {
            ValueSet::Any => Some(Limits::ENTIRE),
            ValueSet::Empty => Some(Limits::EMPTY),
            ValueSet::Quantity(q) => Some(q.hull()),
            ValueSet::Discrete(_) | ValueSet::Bool(_) => None,
        }
    }
    /// The disjoint intervals of a quantity set, ascending: `[ENTIRE]` for `Any`, none for `Empty`; `None`
    /// for discrete and boolean sets.
    pub fn parts(&self) -> Option<Vec<Limits>> {
        match self {
            ValueSet::Any => Some(vec![Limits::ENTIRE]),
            ValueSet::Empty => Some(Vec::new()),
            ValueSet::Quantity(q) => Some(q.parts.to_vec()),
            ValueSet::Discrete(_) | ValueSet::Bool(_) => None,
        }
    }
    /// Whether no bound of the set is approximate; discrete and boolean sets are exact.
    pub fn is_exact(&self) -> bool {
        match self {
            ValueSet::Quantity(q) => q.is_exact(),
            _ => true,
        }
    }
    pub fn dim(&self) -> Option<Dim> {
        match self {
            ValueSet::Quantity(q) => Some(q.dim),
            _ => None,
        }
    }

    fn mismatch(&self, other: &ValueSet) -> FieldError {
        match (self.kind(), other.kind()) {
            (SetKind::Quantity(a), SetKind::Quantity(b)) => FieldError::dim_mismatch(fmt_dim(a), fmt_dim(b)),
            _ => FieldError::kind_mismatch(self.kind_name().to_owned(), other.kind_name().to_owned()),
        }
    }

    /// The meet: values allowed by both. Commutative, associative and idempotent; `Any` is its identity and
    /// `Empty` absorbs. Sets of different kinds (or dimensions) are a misuse and return an error.
    pub fn intersect(&self, other: &ValueSet) -> Result<ValueSet, FieldError> {
        match (self, other) {
            (ValueSet::Empty, _) | (_, ValueSet::Empty) => Ok(ValueSet::Empty),
            (ValueSet::Any, x) | (x, ValueSet::Any) => Ok(x.clone()),
            (ValueSet::Quantity(p), ValueSet::Quantity(q)) if p.dim == q.dim => {
                Ok(p.intersect(q).map_or(ValueSet::Empty, ValueSet::Quantity))
            }
            (ValueSet::Discrete(p), ValueSet::Discrete(q)) => {
                Ok(ValueSet::from_atoms(p.0.intersection(&q.0).cloned().collect()))
            }
            (ValueSet::Bool(p), ValueSet::Bool(q)) => Ok(
                match BoolSet::from_flags(p.has(false) && q.has(false), p.has(true) && q.has(true)) {
                    Some(set) => ValueSet::Bool(set),
                    None => ValueSet::Empty,
                },
            ),
            _ => Err(self.mismatch(other)),
        }
    }

    /// The join: values allowed by either; the exact union, not the hull. Combines what several sources
    /// *provide* and builds choices such as `3.3V | 5V`.
    pub fn union(&self, other: &ValueSet) -> Result<ValueSet, FieldError> {
        match (self, other) {
            (ValueSet::Empty, x) | (x, ValueSet::Empty) => Ok(x.clone()),
            (ValueSet::Any, _) | (_, ValueSet::Any) => Ok(ValueSet::Any),
            (ValueSet::Quantity(p), ValueSet::Quantity(q)) if p.dim == q.dim => {
                Ok(p.union(q).map_or(ValueSet::Empty, ValueSet::Quantity))
            }
            (ValueSet::Discrete(p), ValueSet::Discrete(q)) => {
                Ok(ValueSet::from_atoms(p.0.union(&q.0).cloned().collect()))
            }
            (ValueSet::Bool(p), ValueSet::Bool(q)) => Ok(
                match BoolSet::from_flags(p.has(false) || q.has(false), p.has(true) || q.has(true)) {
                    Some(set) => ValueSet::Bool(set),
                    None => ValueSet::Empty,
                },
            ),
            _ => Err(self.mismatch(other)),
        }
    }

    /// `self ⊆ other`: everything `self` allows, `other` allows too (provided within required).
    pub fn is_subset(&self, other: &ValueSet) -> Result<bool, FieldError> {
        match (self, other) {
            (ValueSet::Empty, _) | (_, ValueSet::Any) => Ok(true),
            (ValueSet::Any, _) | (_, ValueSet::Empty) => Ok(false),
            (ValueSet::Quantity(p), ValueSet::Quantity(q)) if p.dim == q.dim => Ok(p.is_subset(q)),
            (ValueSet::Discrete(p), ValueSet::Discrete(q)) => Ok(p.0.is_subset(&q.0)),
            (ValueSet::Bool(p), ValueSet::Bool(q)) => {
                Ok((!p.has(false) || q.has(false)) && (!p.has(true) || q.has(true)))
            }
            _ => Err(self.mismatch(other)),
        }
    }

    /// Structural identity, bounds compared as [`Bound`] does.
    pub fn same(&self, other: &ValueSet) -> bool {
        match (self, other) {
            (ValueSet::Any, ValueSet::Any) | (ValueSet::Empty, ValueSet::Empty) => true,
            (ValueSet::Quantity(p), ValueSet::Quantity(q)) => p == q,
            (ValueSet::Discrete(p), ValueSet::Discrete(q)) => p == q,
            (ValueSet::Bool(p), ValueSet::Bool(q)) => p == q,
            _ => false,
        }
    }

    /// A total order on sets, equal exactly when [`ValueSet::same`]: by kind, then dimension, then bounds.
    /// It means nothing beyond being fixed; it breaks ties in canonical listings.
    pub fn canonical_cmp(&self, other: &ValueSet) -> Ordering {
        let rank = |set: &ValueSet| match set {
            ValueSet::Any => 0u8,
            ValueSet::Empty => 1,
            ValueSet::Quantity(_) => 2,
            ValueSet::Discrete(_) => 3,
            ValueSet::Bool(_) => 4,
        };
        match (self, other) {
            (ValueSet::Quantity(p), ValueSet::Quantity(q)) => p.canonical_cmp(q),
            (ValueSet::Discrete(p), ValueSet::Discrete(q)) => p.cmp(q),
            (ValueSet::Bool(p), ValueSet::Bool(q)) => p.cmp(q),
            _ => rank(self).cmp(&rank(other)),
        }
    }

    #[cfg(test)]
    pub(crate) fn point(dim: Dim, si: f64) -> ValueSet {
        ValueSet::quantity(dim, Limits::point(si))
    }
    #[cfg(test)]
    pub(crate) fn between(dim: Dim, lo: f64, hi: f64) -> ValueSet {
        ValueSet::quantity(dim, Limits::new(lo, hi))
    }
    #[cfg(test)]
    pub(crate) fn at_least(dim: Dim, lo: f64) -> ValueSet {
        ValueSet::quantity(dim, Limits::at_least(lo))
    }
    #[cfg(test)]
    pub(crate) fn at_most(dim: Dim, hi: f64) -> ValueSet {
        ValueSet::quantity(dim, Limits::at_most(hi))
    }
}

/// Consistent with `==` ([`ValueSet::same`]): the payloads.
impl core::hash::Hash for ValueSet {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        core::mem::discriminant(self).hash(state);
        match self {
            ValueSet::Any | ValueSet::Empty => {}
            ValueSet::Quantity(q) => q.hash(state),
            ValueSet::Discrete(a) => a.hash(state),
            ValueSet::Bool(b) => b.hash(state),
        }
    }
}

impl Eq for ValueSet {}
impl PartialEq for ValueSet {
    fn eq(&self, other: &ValueSet) -> bool {
        self.same(other)
    }
}

impl fmt::Display for ValueSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValueSet::Any => f.write_str("any"),
            ValueSet::Empty => f.write_str("empty"),
            ValueSet::Quantity(q) => {
                for (i, part) in q.parts.iter().enumerate() {
                    if i > 0 {
                        f.write_str(" | ")?;
                    }
                    let quantity = zap_base::units::Quantity {
                        dim: q.dim,
                        si: *part,
                    };
                    f.write_str(&zap_base::units::format_quantity(
                        &quantity,
                        display_table(),
                        None,
                        &zap_base::units::DisplayOptions::default(),
                    ))?;
                }
                Ok(())
            }
            ValueSet::Discrete(atoms) => {
                for (i, atom) in atoms.0.iter().enumerate() {
                    if i > 0 {
                        f.write_str(" | ")?;
                    }
                    write!(f, "{atom}")?;
                }
                Ok(())
            }
            ValueSet::Bool(BoolSet::False) => f.write_str("false"),
            ValueSet::Bool(BoolSet::True) => f.write_str("true"),
            ValueSet::Bool(BoolSet::Both) => f.write_str("false | true"),
        }
    }
}

/// Display has no project at hand, so it reads quantities with the built-in SI table; views that know the
/// project's table and spelling call [`zap_base::units::format_quantity`] themselves.
fn display_table() -> &'static zap_base::units::UnitTable {
    static TABLE: std::sync::OnceLock<zap_base::units::UnitTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(zap_base::units::UnitTable::standard)
}

const BASE_SYMBOLS: [&str; zap_base::units::BASE_COUNT] = ["m", "kg", "s", "A", "K", "mol", "cd", "deg"];

/// A dimension in the symbols of the coherent base units, e.g. `m^2*kg*s^-3*A^-1` for voltage and `1` for none.
pub fn fmt_dim(dim: Dim) -> String {
    let mut out = String::new();
    for (symbol, exp) in BASE_SYMBOLS.iter().zip(dim.exponents.iter()) {
        if *exp == 0 {
            continue;
        }
        if !out.is_empty() {
            out.push('*');
        }
        out.push_str(symbol);
        if *exp != 1 {
            out.push('^');
            out.push_str(&exp.to_string());
        }
    }
    if out.is_empty() {
        out.push('1');
    }
    out
}
