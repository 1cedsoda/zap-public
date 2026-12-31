use core::fmt;
use std::collections::BTreeMap;

use crate::field::ValueSet;
use zap_base::num::Limits;
use zap_base::units::Dim;

#[cfg(test)]
mod tests;

/// A field of a [`crate::resolve::Network`], by position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldId(pub u32);

/// A relation of a [`crate::resolve::Network`], by position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelationId(pub u32);

/// One of the closed set of relations between fields (`docs/02-core.typ`, "Fields form one lattice"). Each
/// one narrows every field it mentions, forward and through its inverse, and nothing else can be added
/// without a compiler change.
///
/// A relation is built only through its constructors, which keep arithmetic in canonical form: one entry
/// per field with the combined coefficient or exponent, zero entries dropped. That is symbol identity: `x -
/// x` is exactly `0` and `x / x` exactly `1`, however wide `x` is, instead of an interval that grows with
/// `x`. Whether the fields' kinds and dimensions fit is checked by [`crate::resolve::Network::relate`].
#[derive(Clone, Debug, Hash)]
pub struct Relation {
    kind: Kind,
    /// A combined coefficient or exponent left the `i32` range; `relate` refuses the relation.
    overflow: bool,
}

#[derive(Clone, Debug, Hash)]
pub(crate) enum Kind {
    /// `a = b` for fields of any kind.
    Equal(FieldId, FieldId),
    /// `out = offset + Σ coefficient·term`; the offset has the dimension of `out`.
    Sum {
        out: FieldId,
        terms: Vec<(i32, FieldId)>,
        offset: Limits,
    },
    /// `out = scale · Π factor^exponent`; covers product, quotient and scaling by a constant of dimension
    /// `scale_dim`.
    Product {
        out: FieldId,
        factors: Vec<(i32, FieldId)>,
        scale: Limits,
        scale_dim: Dim,
    },
    Min {
        out: FieldId,
        args: Vec<FieldId>,
    },
    Max {
        out: FieldId,
        args: Vec<FieldId>,
    },
    /// `a <= b`.
    LessEq(FieldId, FieldId),
    /// Every value of `elem` lies in `set`: narrows `elem` only, since `set` is a requirement.
    Member {
        elem: FieldId,
        set: FieldId,
    },
}

/// One entry per field, coefficients added, zeros dropped, ordered by field; `true` when a sum left `i32`.
fn canonical(entries: impl IntoIterator<Item = (i32, FieldId)>) -> (Vec<(i32, FieldId)>, bool) {
    let mut combined: BTreeMap<FieldId, i64> = BTreeMap::new();
    for (coefficient, field) in entries {
        *combined.entry(field).or_insert(0) += i64::from(coefficient);
    }
    let mut overflow = false;
    let entries = combined
        .into_iter()
        .filter(|(_, c)| *c != 0)
        .filter_map(|(f, c)| match i32::try_from(c) {
            Ok(c) => Some((c, f)),
            Err(_) => {
                overflow = true;
                None
            }
        })
        .collect();
    (entries, overflow)
}

fn sorted(args: impl IntoIterator<Item = FieldId>) -> Vec<FieldId> {
    let mut args: Vec<FieldId> = args.into_iter().collect();
    args.sort();
    args.dedup();
    args
}

impl Relation {
    fn of(kind: Kind) -> Relation {
        Relation {
            kind,
            overflow: false,
        }
    }

    pub fn equal(a: FieldId, b: FieldId) -> Relation {
        Relation::of(Kind::Equal(a, b))
    }
    /// `out = Σ terms`.
    pub fn sum(out: FieldId, terms: impl IntoIterator<Item = FieldId>) -> Relation {
        Relation::linear(out, terms.into_iter().map(|t| (1, t)), Limits::point(0i64))
    }
    /// `out = a - b`.
    pub fn difference(out: FieldId, a: FieldId, b: FieldId) -> Relation {
        Relation::linear(out, [(1, a), (-1, b)], Limits::point(0i64))
    }
    /// `out = offset + Σ coefficient·term`, the offset in SI units of `out`.
    pub fn linear(
        out: FieldId,
        terms: impl IntoIterator<Item = (i32, FieldId)>,
        offset: impl Into<Limits>,
    ) -> Relation {
        let (terms, overflow) = canonical(terms);
        let offset = offset.into();
        Relation {
            kind: Kind::Sum { out, terms, offset },
            overflow,
        }
    }
    /// `out = Π factors`.
    pub fn product(out: FieldId, factors: impl IntoIterator<Item = FieldId>) -> Relation {
        Relation::monomial(out, factors.into_iter().map(|f| (1, f)), Limits::point(1i64))
    }
    /// `out = num / den`.
    pub fn quotient(out: FieldId, num: FieldId, den: FieldId) -> Relation {
        Relation::monomial(out, [(1, num), (-1, den)], Limits::point(1i64))
    }
    /// `out = k · input` for a dimensionless constant `k`.
    pub fn scale(out: FieldId, k: impl Into<Limits>, input: FieldId) -> Relation {
        Relation::monomial(out, [(1, input)], k)
    }
    /// `out = k · input` for a constant `k` of dimension `k_dim` (`i = v / 1kΩ` as `i = v · 1mS`).
    pub fn scale_by(out: FieldId, k: impl Into<Limits>, k_dim: Dim, input: FieldId) -> Relation {
        Relation::monomial_dim(out, [(1, input)], k, k_dim)
    }
    /// `out = scale · Π factor^exponent` with a dimensionless `scale`.
    pub fn monomial(
        out: FieldId,
        factors: impl IntoIterator<Item = (i32, FieldId)>,
        scale: impl Into<Limits>,
    ) -> Relation {
        Relation::monomial_dim(out, factors, scale, Dim::NONE)
    }
    /// `out = scale · Π factor^exponent` where `scale` (in SI units) has the dimension `scale_dim`.
    pub fn monomial_dim(
        out: FieldId,
        factors: impl IntoIterator<Item = (i32, FieldId)>,
        scale: impl Into<Limits>,
        scale_dim: Dim,
    ) -> Relation {
        let scale = scale.into();
        let (factors, overflow) = canonical(factors);
        Relation {
            kind: Kind::Product {
                out,
                factors,
                scale,
                scale_dim,
            },
            overflow,
        }
    }
    pub fn min(out: FieldId, args: impl IntoIterator<Item = FieldId>) -> Relation {
        Relation::of(Kind::Min {
            out,
            args: sorted(args),
        })
    }
    pub fn max(out: FieldId, args: impl IntoIterator<Item = FieldId>) -> Relation {
        Relation::of(Kind::Max {
            out,
            args: sorted(args),
        })
    }
    /// `a <= b`.
    pub fn le(a: FieldId, b: FieldId) -> Relation {
        Relation::of(Kind::LessEq(a, b))
    }
    /// `a >= b`, stored as `b <= a`.
    pub fn ge(a: FieldId, b: FieldId) -> Relation {
        Relation::of(Kind::LessEq(b, a))
    }
    /// `elem in set`.
    pub fn member(elem: FieldId, set: FieldId) -> Relation {
        Relation::of(Kind::Member { elem, set })
    }

    pub(crate) fn kind(&self) -> &Kind {
        &self.kind
    }
    /// Whether the constant of the relation, if it has one, is exact.
    pub(crate) fn is_exact(&self) -> bool {
        match &self.kind {
            Kind::Sum { offset: constant, .. } | Kind::Product { scale: constant, .. } => constant.is_exact(),
            _ => true,
        }
    }
    pub(crate) fn overflowed(&self) -> bool {
        self.overflow
    }

    /// The same relation over other fields (`map` gives each field's new id; `None` drops the relation),
    /// rebuilt through the constructors so it is canonical again for the new ids.
    pub fn map_fields(&self, mut map: impl FnMut(FieldId) -> Option<FieldId>) -> Option<Relation> {
        let mut entries = |list: &[(i32, FieldId)]| -> Option<Vec<(i32, FieldId)>> {
            list.iter().map(|(c, f)| Some((*c, map(*f)?))).collect()
        };
        let mapped = match &self.kind {
            Kind::Sum { out, terms, offset } => {
                let terms = entries(terms)?;
                Relation::linear(map(*out)?, terms, *offset)
            }
            Kind::Product {
                out,
                factors,
                scale,
                scale_dim,
            } => {
                let factors = entries(factors)?;
                Relation::monomial_dim(map(*out)?, factors, *scale, *scale_dim)
            }
            Kind::Equal(a, b) => Relation::equal(map(*a)?, map(*b)?),
            Kind::LessEq(a, b) => Relation::le(map(*a)?, map(*b)?),
            Kind::Member { elem, set } => Relation::member(map(*elem)?, map(*set)?),
            Kind::Min { out, args } => Relation::min(
                map(*out)?,
                args.iter().map(|a| map(*a)).collect::<Option<Vec<_>>>()?,
            ),
            Kind::Max { out, args } => Relation::max(
                map(*out)?,
                args.iter().map(|a| map(*a)).collect::<Option<Vec<_>>>()?,
            ),
        };
        Some(Relation {
            overflow: mapped.overflow || self.overflow,
            ..mapped
        })
    }

    /// The operator, e.g. `sum` or `<=`, for messages and structured diagnostics.
    pub fn operator(&self) -> &'static str {
        match self.kind {
            Kind::Equal(..) => "=",
            Kind::Sum { .. } => "sum",
            Kind::Product { .. } => "product",
            Kind::Min { .. } => "min",
            Kind::Max { .. } => "max",
            Kind::LessEq(..) => "<=",
            Kind::Member { .. } => "in",
        }
    }

    /// Every field the relation mentions, sorted and without duplicates.
    pub fn fields(&self) -> Vec<FieldId> {
        match &self.kind {
            Kind::Equal(a, b) | Kind::LessEq(a, b) => sorted([*a, *b]),
            Kind::Member { elem, set } => sorted([*elem, *set]),
            Kind::Sum { out, terms, .. } => sorted(core::iter::once(*out).chain(terms.iter().map(|t| t.1))),
            Kind::Product { out, factors, .. } => {
                sorted(core::iter::once(*out).chain(factors.iter().map(|f| f.1)))
            }
            Kind::Min { out, args } | Kind::Max { out, args } => {
                sorted(core::iter::once(*out).chain(args.iter().copied()))
            }
        }
    }

    /// A readable form with field names, e.g. ``"`vout` = `vin` * `t`"``. Operands are listed by name, so the
    /// text does not depend on the order the fields were added in.
    pub fn describe<'a>(&self, name: impl Fn(FieldId) -> &'a str) -> String {
        let n = |id: FieldId| format!("`{}`", name(id));
        let by_name = |list: &[(i32, FieldId)]| {
            let mut list = list.to_vec();
            list.sort_by(|a, b| name(a.1).cmp(name(b.1)));
            list
        };
        match &self.kind {
            Kind::Equal(a, b) => format!("{} = {}", n(*a), n(*b)),
            Kind::LessEq(a, b) => format!("{} <= {}", n(*a), n(*b)),
            Kind::Member { elem, set } => format!("{} in {}", n(*elem), n(*set)),
            Kind::Min { out, args } | Kind::Max { out, args } => {
                let op = if matches!(self.kind, Kind::Min { .. }) {
                    "min"
                } else {
                    "max"
                };
                let mut args: Vec<String> = args.iter().map(|a| n(*a)).collect();
                args.sort();
                format!("{} = {op}({})", n(*out), args.join(", "))
            }
            Kind::Sum { out, terms, offset } => {
                let mut text = String::new();
                for (coefficient, term) in by_name(terms) {
                    let magnitude = coefficient.unsigned_abs();
                    let sign = if coefficient < 0 { "-" } else { "+" };
                    if text.is_empty() {
                        if coefficient < 0 {
                            text.push('-');
                        }
                    } else {
                        text.push_str(&format!(" {sign} "));
                    }
                    if magnitude != 1 {
                        text.push_str(&format!("{magnitude}*"));
                    }
                    text.push_str(&n(term));
                }
                if *offset != Limits::point(0i64) || text.is_empty() {
                    if !text.is_empty() {
                        text.push_str(" + ");
                    }
                    text.push_str(&Constant(*offset, Dim::NONE).to_string());
                }
                format!("{} = {text}", n(*out))
            }
            Kind::Product {
                out,
                factors,
                scale,
                scale_dim,
            } => {
                let mut numerator = Vec::new();
                let mut denominator = Vec::new();
                if *scale != Limits::point(1i64) || !scale_dim.is_none() {
                    numerator.push(Constant(*scale, *scale_dim).to_string());
                }
                for (exponent, factor) in by_name(factors) {
                    let power = exponent.unsigned_abs();
                    let text = if power == 1 {
                        n(factor)
                    } else {
                        format!("{}^{power}", n(factor))
                    };
                    if exponent > 0 {
                        numerator.push(text)
                    } else {
                        denominator.push(text)
                    }
                }
                let mut text = if numerator.is_empty() {
                    "1".to_owned()
                } else {
                    numerator.join(" * ")
                };
                for d in denominator {
                    text.push_str(" / ");
                    text.push_str(&d);
                }
                format!("{} = {text}", n(*out))
            }
        }
    }
}

/// Prints a constant interval the way value sets print.
struct Constant(Limits, Dim);

impl fmt::Display for Constant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", ValueSet::quantity(self.1, self.0))
    }
}
