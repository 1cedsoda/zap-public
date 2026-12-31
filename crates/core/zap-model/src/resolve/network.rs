use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::Design;
use crate::field::{Bound as Statement, Field, FieldError, Origin, OriginKind, SetKind, ValueSet, set_value};
use zap_base::diag::{Code, Diagnostic, Label, Span, Value};
use zap_base::num::{Bound, Limits};
use zap_base::units::Dim;

use crate::resolve::relation::Kind;
use crate::resolve::{FieldId, Relation, RelationId, ResolveError};

#[cfg(test)]
mod tests;

/// Steps (relation evaluations) allowed by default before propagation gives up with "could not decide".
pub const DEFAULT_BUDGET: u64 = 100_000;

/// A field has no possible value (error).
pub const CONTRADICTION: Code = Code("resolve.contradiction");
/// The step budget ran out before the fixpoint (warning).
pub const UNDECIDED: Code = Code("resolve.undecided");
/// Two fields a design unifies hold different kinds or dimensions; the equality is left out (error).
pub const INCOMPATIBLE_FIELDS: Code = Code("resolve.incompatible_fields");

/// Follows the relation in a derivation whose exact result has no room.
const ROUNDED: &str = ", rounded outward because the exact result does not fit 128 bits";
/// Narrowings of one field that are applied whatever their size, on top of one for every relation that
/// mentions it. Outside a loop a field never needs more, so there every narrowing is applied exactly.
const EXACT_STEPS: usize = 64;

/// Past [`EXACT_STEPS`] the field is in a loop that creeps towards a limit, and a narrowing smaller than this
/// fraction of the magnitude of the bounds is not applied; it would otherwise run until the budget ends. The
/// same holds from the start for a move between approximate bounds, which may be nothing but the noise of
/// float arithmetic. Bounds are never rounded: skipping keeps the result sound, only slightly wider. Which
/// steps are skipped depends on the order relations run in, which is why that order is canonical (by field
/// names and structure, see [`Network::propagate`]) and never the order relations or fields were added in.
const RELATIVE_STEP: f64 = 1e-9;

#[derive(Clone, Debug)]
struct Slot {
    name: String,
    field: Field,
}

#[derive(Clone, Debug)]
struct Entry {
    relation: Relation,
    span: Span,
}

/// Fields and the relations between them: the input of propagation (`docs/04-fields.typ`, "The resolver").
#[derive(Clone, Debug, Default)]
pub struct Network {
    slots: Vec<Slot>,
    names: BTreeMap<String, FieldId>,
    relations: Vec<Entry>,
    /// Problems found while building the network (incompatible unified fields), reported with the result.
    findings: Vec<Diagnostic>,
}

/// One narrowing step, kept so any result can be explained.
#[derive(Clone, Debug)]
pub struct Event {
    pub field: FieldId,
    /// The set of the field after this step.
    pub set: ValueSet,
    pub cause: Cause,
    /// The latest events of the fields the relation read, ascending.
    pub inputs: Vec<EventId>,
    /// The inputs are exact but the result, which does not fit 128 bits, is an outward-rounded enclosure.
    pub rounded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventId(pub u32);

#[derive(Clone, Debug)]
pub enum Cause {
    /// The statements the field had before propagation.
    Stated(Vec<Origin>),
    /// Bounds an earlier propagation of this network derived; they are not statements.
    Earlier(Vec<Origin>),
    Relation(RelationId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing narrows any more.
    Fixpoint,
    /// The field has no possible value; see the diagnostic for the derivation.
    Contradiction(FieldId),
    /// The step budget ran out before the fixpoint; the sets are sound but may be wider than necessary.
    Undecided,
}

/// What propagation did: the outcome, every narrowing with its causes, and the findings.
#[derive(Clone, Debug)]
pub struct Resolution {
    pub outcome: Outcome,
    pub steps: u64,
    pub events: Vec<Event>,
    pub diagnostics: Vec<Diagnostic>,
    latest: Vec<Option<EventId>>,
}

impl Resolution {
    /// The latest narrowing of a field.
    pub fn latest(&self, field: FieldId) -> Option<EventId> {
        self.latest.get(field.0 as usize).copied().flatten()
    }
    pub fn event(&self, id: EventId) -> Option<&Event> {
        self.events.get(id.0 as usize)
    }
    /// Every event `id` depends on, itself included, in the order they happened.
    pub fn chain(&self, id: EventId) -> Vec<EventId> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![id];
        while let Some(next) = stack.pop() {
            if seen.insert(next)
                && let Some(event) = self.event(next)
            {
                stack.extend(event.inputs.iter().copied());
            }
        }
        seen.into_iter().collect()
    }

    fn push(&mut self, event: Event) -> Result<EventId, ResolveError> {
        let id = EventId(id32(self.events.len(), "events")?);
        if let Some(cell) = self.latest.get_mut(event.field.0 as usize) {
            *cell = Some(id);
        }
        self.events.push(event);
        Ok(id)
    }
}

fn field_error(error: FieldError) -> ResolveError {
    ResolveError::field_statement(error)
}

fn id32(n: usize, what: &str) -> Result<u32, ResolveError> {
    u32::try_from(n).map_err(|_| ResolveError::too_many(what.to_owned()))
}

fn times(coefficient: i32, x: &Limits) -> Limits {
    match coefficient {
        1 => *x,
        -1 => x.neg(),
        c => Limits::point(i64::from(c)).mul(x),
    }
}

fn divided(x: &Limits, coefficient: i32) -> Limits {
    match coefficient {
        1 => *x,
        -1 => x.neg(),
        c => x.div(&Limits::point(i64::from(c))),
    }
}

fn magnitude(set: &Limits) -> f64 {
    [set.lower(), set.upper()]
        .into_iter()
        .flatten()
        .map(|b| b.to_f64().abs())
        .fold(0.0, f64::max)
}

fn bound_moved(old: Option<Bound>, new: Option<Bound>, whole: &Limits, in_loop: bool) -> bool {
    let (Some(old), Some(new)) = (old, new) else {
        return old.is_some() != new.is_some();
    };
    if old == new {
        return false;
    }
    if !in_loop && old.is_exact() && new.is_exact() {
        return true;
    }
    (new.to_f64() - old.to_f64()).abs() > RELATIVE_STEP * magnitude(whole).max(f64::MIN_POSITIVE)
}

/// Whether `new ⊆ old` is worth recording.
fn significant(old: &ValueSet, new: &ValueSet, in_loop: bool) -> bool {
    if new.is_empty() {
        return !old.is_empty();
    }
    match (old, new) {
        (ValueSet::Quantity(o), ValueSet::Quantity(n)) => {
            if o.parts().len() != n.parts().len() {
                return true;
            }
            let hull = o.hull();
            o.parts().iter().zip(n.parts()).any(|(a, b)| {
                bound_moved(a.lower(), b.lower(), &hull, in_loop)
                    || bound_moved(a.upper(), b.upper(), &hull, in_loop)
            })
        }
        _ => !old.same(new),
    }
}

/// A constant of a relation in the canonical order of sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Constant(Limits);

impl Ord for Constant {
    fn cmp(&self, other: &Constant) -> core::cmp::Ordering {
        self.0.canonical_cmp(&other.0)
    }
}
impl PartialOrd for Constant {
    fn partial_cmp(&self, other: &Constant) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// The canonical position of a relation: by kind, then the names of its fields with their coefficients,
/// then its constant. It never mentions ids, so it does not depend on the order of `add_field`/`relate`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key<'a> {
    rank: u8,
    out: Option<&'a str>,
    operands: Vec<(&'a str, i32)>,
    constant: Constant,
    dim: Dim,
}

fn sorted_operands(mut list: Vec<(&str, i32)>) -> Vec<(&str, i32)> {
    list.sort();
    list
}

/// The dimensions of a relation's fields, as far as they are known.
enum Shape {
    Unknown,
    Known(Dim),
}

impl Network {
    pub fn new() -> Network {
        Network::default()
    }

    /// A new field of kind `top` (e.g. [`ValueSet::quantity_any`]), before any statement.
    pub fn add_field(&mut self, name: impl Into<String>, top: ValueSet) -> Result<FieldId, ResolveError> {
        self.insert(name.into(), Field::new(top))
    }

    /// Adds a field with the statements it already has.
    pub fn insert(&mut self, name: String, field: Field) -> Result<FieldId, ResolveError> {
        if self.names.contains_key(&name) {
            return Err(ResolveError::duplicate_field(name));
        }
        let id = FieldId(id32(self.slots.len(), "fields")?);
        self.names.insert(name.clone(), id);
        self.slots.push(Slot { name, field });
        Ok(id)
    }

    /// The fields of an elaborated design, named by path, with an equality for every pair of unified
    /// fields (connected interfaces, same-named fields of joined nets). A pair whose kinds or dimensions
    /// differ (two libraries using `current` for different things) is left out and reported as
    /// [`INCOMPATIBLE_FIELDS`] in the resolution, so the rest of the design still resolves.
    pub fn from_design(design: &Design) -> Result<Network, ResolveError> {
        let mut network = Network::new();
        for (path, field) in design.fields() {
            network.insert(path.to_string(), crate::field::Field::clone(field))?;
        }
        for link in design.field_equalities() {
            let a = network.require(&link.a.to_string())?;
            let b = network.require(&link.b.to_string())?;
            let relation = Relation::equal(a, b);
            match network.check(&relation) {
                Ok(()) => {
                    network.relate(relation, link.span)?;
                }
                Err(_) => {
                    let diagnostic = network.incompatible(a, b, link.span);
                    network.findings.push(diagnostic);
                }
            }
        }
        Ok(network)
    }

    pub fn id(&self, name: &str) -> Option<FieldId> {
        self.names.get(name).copied()
    }

    fn require(&self, name: &str) -> Result<FieldId, ResolveError> {
        self.id(name)
            .ok_or_else(|| ResolveError::unknown_field_name(name.to_owned()))
    }

    fn slot(&self, id: FieldId) -> Result<&Slot, ResolveError> {
        self.slots
            .get(id.0 as usize)
            .ok_or_else(|| ResolveError::unknown_field(id.0))
    }

    /// The name of a field; `None` for an id of another network.
    pub fn name(&self, id: FieldId) -> Option<&str> {
        self.slots.get(id.0 as usize).map(|s| s.name.as_str())
    }
    /// For ids checked on entry (every id inside a relation or event of this network).
    fn name_of(&self, id: FieldId) -> &str {
        self.name(id).unwrap_or_default()
    }
    pub fn field(&self, id: FieldId) -> Option<&Field> {
        self.slots.get(id.0 as usize).map(|s| &s.field)
    }
    pub fn value(&self, id: FieldId) -> Option<&ValueSet> {
        self.field(id).map(Field::value)
    }
    pub fn relation(&self, id: RelationId) -> Option<&Relation> {
        self.relations.get(id.0 as usize).map(|e| &e.relation)
    }
    pub fn field_count(&self) -> usize {
        self.slots.len()
    }
    /// Problems found while building the network; [`Network::propagate`] reports them too.
    pub fn findings(&self) -> &[Diagnostic] {
        &self.findings
    }

    /// A *must* statement on a field.
    pub fn must(&mut self, id: FieldId, set: ValueSet, origin: Origin) -> Result<(), ResolveError> {
        let slot = self
            .slots
            .get_mut(id.0 as usize)
            .ok_or_else(|| ResolveError::unknown_field(id.0))?;
        slot.field.must(set, origin).map_err(field_error)?;
        Ok(())
    }

    /// Adds a relation after checking it at the boundary: its fields belong to this network, `=` and `in`
    /// relate fields of one kind, `<=`, sums, `min` and `max` relate quantities of one dimension, and a
    /// product's dimension is the product of its factors' (and its constant's). A misfit is an error here,
    /// not a failure in the middle of propagation.
    pub fn relate(&mut self, relation: Relation, span: Span) -> Result<RelationId, ResolveError> {
        for field in relation.fields() {
            self.slot(field)?;
        }
        self.check(&relation)?;
        let id = RelationId(id32(self.relations.len(), "relations")?);
        self.relations.push(Entry { relation, span });
        Ok(id)
    }

    fn check(&self, relation: &Relation) -> Result<(), ResolveError> {
        let describe = || relation.describe(|f| self.name_of(f));
        if relation.overflowed() {
            return Err(ResolveError::coefficient_overflow(describe()));
        }
        let dimension = || ResolveError::dimension_mismatch(describe());
        match relation.kind() {
            Kind::Equal(a, b) | Kind::Member { elem: a, set: b } => {
                let (ka, kb) = (self.kind_of(*a)?, self.kind_of(*b)?);
                let unknown = |k: SetKind| matches!(k, SetKind::Any | SetKind::Empty);
                if unknown(ka) || unknown(kb) || ka == kb {
                    Ok(())
                } else if matches!((ka, kb), (SetKind::Quantity(_), SetKind::Quantity(_))) {
                    Err(dimension())
                } else {
                    Err(ResolveError::kind_mismatch(describe()))
                }
            }
            Kind::LessEq(a, b) => self.one_dim([*a, *b], dimension),
            Kind::Sum { out, terms, .. } => {
                self.one_dim(core::iter::once(*out).chain(terms.iter().map(|t| t.1)), dimension)
            }
            Kind::Min { out, args } | Kind::Max { out, args } => {
                self.one_dim(core::iter::once(*out).chain(args.iter().copied()), dimension)
            }
            Kind::Product {
                out,
                factors,
                scale_dim,
                ..
            } => {
                let mut product = Some(*scale_dim);
                for (exponent, factor) in factors {
                    match self.numeric_dim(*factor)? {
                        Shape::Known(dim) => {
                            let power = i8::try_from(*exponent).ok().and_then(|e| dim.checked_powi(e));
                            product = product.zip(power).and_then(|(p, d)| p.checked_mul(d));
                            if product.is_none() {
                                return Err(dimension());
                            }
                        }
                        Shape::Unknown => return Ok(()),
                    }
                }
                match (self.numeric_dim(*out)?, product) {
                    (Shape::Known(out), Some(product)) if out != product => Err(dimension()),
                    _ => Ok(()),
                }
            }
        }
    }

    /// `Ok` when the fields are quantities (or of unknown kind) and every known dimension is the same;
    /// `mismatch()` otherwise.
    fn one_dim(
        &self,
        ids: impl IntoIterator<Item = FieldId>,
        mismatch: impl Fn() -> ResolveError,
    ) -> Result<(), ResolveError> {
        let mut seen: Option<Dim> = None;
        for id in ids {
            if let Shape::Known(dim) = self.numeric_dim(id)? {
                match seen {
                    Some(first) if first != dim => return Err(mismatch()),
                    _ => seen = Some(dim),
                }
            }
        }
        Ok(())
    }

    /// The declared kind of a field: its top, or its current set when the top is `Any`.
    fn kind_of(&self, id: FieldId) -> Result<SetKind, ResolveError> {
        let field = &self.slot(id)?.field;
        Ok(match field.top().kind() {
            SetKind::Any => field.value().kind(),
            kind => kind,
        })
    }

    fn numeric_dim(&self, id: FieldId) -> Result<Shape, ResolveError> {
        match self.kind_of(id)? {
            SetKind::Quantity(dim) => Ok(Shape::Known(dim)),
            SetKind::Any | SetKind::Empty => Ok(Shape::Unknown),
            SetKind::Discrete | SetKind::Bool => Err(ResolveError::not_numeric(self.name_of(id).to_owned())),
        }
    }

    /// The relation in words, with field names.
    pub fn describe(&self, id: RelationId) -> String {
        self.relation(id)
            .map_or_else(String::new, |r| r.describe(|f| self.name_of(f)))
    }

    fn limits(&self, id: FieldId) -> Result<Limits, ResolveError> {
        let slot = self.slot(id)?;
        slot.field
            .value()
            .hull()
            .ok_or_else(|| ResolveError::not_numeric(slot.name.clone()))
    }

    fn dim(&self, id: FieldId) -> Dim {
        self.field(id)
            .and_then(|f| f.top().dim().or_else(|| f.value().dim()))
            .unwrap_or(Dim::NONE)
    }

    fn set(&self, id: FieldId, limits: Limits) -> (FieldId, ValueSet) {
        (id, ValueSet::quantity(self.dim(id), limits))
    }

    fn current(&self, id: FieldId) -> Result<ValueSet, ResolveError> {
        Ok(self.slot(id)?.field.value().clone())
    }

    /// Terms or factors in the order of their names: approximate sums and products round and exact ones may
    /// leave 128 bits on the way, so the order of the operations must not follow the ids.
    fn by_name(&self, list: &[(i32, FieldId)]) -> Vec<(i32, FieldId)> {
        let mut list = list.to_vec();
        list.sort_by(|a, b| self.name_of(a.1).cmp(self.name_of(b.1)));
        list
    }

    /// What one relation says about each of its fields, from the current sets: the forward direction for
    /// its result and the inverse narrowing for every operand that has one; in the order of field names.
    fn evaluate(&self, relation: &Relation) -> Result<Vec<(FieldId, ValueSet)>, ResolveError> {
        let mut out = Vec::new();
        match relation.kind() {
            Kind::Equal(a, b) => {
                out.push((*a, self.current(*b)?));
                out.push((*b, self.current(*a)?));
            }
            Kind::Member { elem, set } => out.push((*elem, self.current(*set)?)),
            Kind::LessEq(a, b) => {
                let (x, y) = (self.limits(*a)?, self.limits(*b)?);
                out.push(self.set(*a, Limits::between(None, y.upper())));
                out.push(self.set(*b, Limits::between(x.lower(), None)));
            }
            Kind::Sum {
                out: result,
                terms,
                offset,
            } => {
                let terms = self.by_name(terms);
                let total = self.limits(*result)?;
                let parts = terms
                    .iter()
                    .map(|(c, f)| Ok(times(*c, &self.limits(*f)?)))
                    .collect::<Result<Vec<Limits>, ResolveError>>()?;
                let forward = parts.iter().fold(*offset, |acc, p| acc.add(p));
                out.push(self.set(*result, forward));
                for (j, (coefficient, field)) in terms.iter().enumerate() {
                    let rest = parts
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != j)
                        .fold(*offset, |acc, (_, p)| acc.add(p));
                    out.push(self.set(*field, divided(&total.sub(&rest), *coefficient)));
                }
            }
            Kind::Product {
                out: result,
                factors,
                scale,
                ..
            } => {
                let factors = self.by_name(factors);
                let total = self.limits(*result)?;
                let parts = factors
                    .iter()
                    .map(|(e, f)| Ok(self.limits(*f)?.powi(*e)))
                    .collect::<Result<Vec<Limits>, ResolveError>>()?;
                let forward = parts.iter().fold(*scale, |acc, p| acc.mul(p));
                out.push(self.set(*result, forward));
                for (j, (exponent, field)) in factors.iter().enumerate() {
                    let rest = parts
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != j)
                        .fold(*scale, |acc, (_, p)| acc.mul(p));
                    // Higher powers have no single-valued inverse; leaving them unnarrowed stays sound.
                    match exponent {
                        1 => out.push(self.set(*field, total.div(&rest))),
                        -1 => out.push(self.set(*field, rest.div(&total))),
                        _ => {}
                    }
                }
            }
            Kind::Min { out: result, args } | Kind::Max { out: result, args } => {
                let is_min = matches!(relation.kind(), Kind::Min { .. });
                let total = self.limits(*result)?;
                let ivs = args
                    .iter()
                    .map(|a| self.limits(*a))
                    .collect::<Result<Vec<Limits>, ResolveError>>()?;
                if let Some((first, others)) = ivs.split_first() {
                    let step = if is_min { Limits::min } else { Limits::max };
                    out.push(self.set(*result, others.iter().fold(*first, |acc, iv| step(&acc, iv))));
                }
                for arg in args {
                    let bound = if is_min {
                        Limits::between(total.lower(), None)
                    } else {
                        Limits::between(None, total.upper())
                    };
                    out.push(self.set(*arg, bound));
                }
            }
        }
        out.sort_by(|a, b| self.name_of(a.0).cmp(self.name_of(b.0)));
        Ok(out)
    }

    fn key(&self, relation: &Relation) -> Key<'_> {
        let name = |f: &FieldId| self.name_of(*f);
        let zero = Constant(Limits::point(0i64));
        match relation.kind() {
            Kind::Equal(a, b) => Key {
                rank: 0,
                out: None,
                operands: sorted_operands(vec![(name(a), 0), (name(b), 0)]),
                constant: zero,
                dim: Dim::NONE,
            },
            Kind::LessEq(a, b) => Key {
                rank: 1,
                out: Some(name(a)),
                operands: vec![(name(b), 0)],
                constant: zero,
                dim: Dim::NONE,
            },
            Kind::Member { elem, set } => Key {
                rank: 2,
                out: Some(name(elem)),
                operands: vec![(name(set), 0)],
                constant: zero,
                dim: Dim::NONE,
            },
            Kind::Sum { out, terms, offset } => Key {
                rank: 3,
                out: Some(name(out)),
                operands: sorted_operands(terms.iter().map(|(c, f)| (name(f), *c)).collect()),
                constant: Constant(*offset),
                dim: Dim::NONE,
            },
            Kind::Product {
                out,
                factors,
                scale,
                scale_dim,
            } => Key {
                rank: 4,
                out: Some(name(out)),
                operands: sorted_operands(factors.iter().map(|(e, f)| (name(f), *e)).collect()),
                constant: Constant(*scale),
                dim: *scale_dim,
            },
            Kind::Min { out, args } | Kind::Max { out, args } => Key {
                rank: if matches!(relation.kind(), Kind::Min { .. }) {
                    5
                } else {
                    6
                },
                out: Some(name(out)),
                operands: sorted_operands(args.iter().map(|f| (name(f), 0)).collect()),
                constant: zero,
                dim: Dim::NONE,
            },
        }
    }

    /// Relation indices in canonical order: by [`Key`], then span, then the order they were added in (which
    /// only separates identical relations, whose narrowings are identical).
    fn canonical_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.relations.len()).collect();
        order.sort_by_cached_key(|&r| {
            let entry = &self.relations[r];
            (self.key(&entry.relation), entry.span, r)
        });
        order
    }

    /// Narrows every field by every relation until nothing changes, a field becomes empty, or `budget`
    /// relation evaluations have been made.
    ///
    /// The result depends on the fields' names, statements and relations, not on the order they were added
    /// in: fields are visited by name, relations in a canonical order by name and structure (then first in
    /// first out), and arithmetic combines operands by name. So the same design gives bit-identical sets
    /// however its source is ordered, on every run and platform.
    pub fn propagate(&mut self, budget: u64) -> Result<Resolution, ResolveError> {
        let order = self.canonical_order();
        let mut watchers: Vec<Vec<usize>> = vec![Vec::new(); self.slots.len()];
        for &r in &order {
            for field in self.relations[r].relation.fields() {
                if let Some(list) = watchers.get_mut(field.0 as usize) {
                    list.push(r);
                }
            }
        }
        let by_name: Vec<FieldId> = self.names.values().copied().collect();

        let mut resolution = Resolution {
            outcome: Outcome::Fixpoint,
            steps: 0,
            events: Vec::new(),
            diagnostics: self.findings.clone(),
            latest: vec![None; self.slots.len()],
        };
        for &field in &by_name {
            let Some(slot) = self.slots.get(field.0 as usize) else {
                continue;
            };
            let (earlier, stated): (Vec<&Statement>, Vec<&Statement>) = slot
                .field
                .bounds()
                .iter()
                .partition(|b| b.origin.kind == OriginKind::Derived);
            let set = slot.field.value().clone();
            let mut inputs = Vec::new();
            if !stated.is_empty() {
                let id = resolution.push(Event {
                    field,
                    set: set.clone(),
                    cause: Cause::Stated(stated.iter().map(|b| b.origin.clone()).collect()),
                    inputs: Vec::new(),
                    rounded: false,
                })?;
                inputs.push(id);
            }
            if !earlier.is_empty() {
                resolution.push(Event {
                    field,
                    set,
                    cause: Cause::Earlier(earlier.iter().map(|b| b.origin.clone()).collect()),
                    inputs,
                    rounded: false,
                })?;
            }
        }

        let empty: Vec<FieldId> = by_name
            .iter()
            .copied()
            .filter(|f| self.field(*f).is_some_and(Field::is_empty))
            .collect();
        if let Some(&first) = empty.first() {
            resolution.outcome = Outcome::Contradiction(first);
            for field in empty {
                let diagnostic = self.contradiction(field, &resolution);
                resolution.diagnostics.push(diagnostic);
            }
            return Ok(resolution);
        }

        let mut rank = vec![0usize; self.relations.len()];
        for (position, &r) in order.iter().enumerate() {
            rank[r] = position;
        }
        let mut queue: VecDeque<usize> = order.iter().copied().collect();
        let mut queued = vec![true; self.relations.len()];
        let mut narrowings = vec![0usize; self.slots.len()];
        while let Some(r) = queue.pop_front() {
            if resolution.steps >= budget {
                queue.push_front(r);
                resolution.outcome = Outcome::Undecided;
                let diagnostic = self.undecided(&queue, &rank, resolution.steps);
                resolution.diagnostics.push(diagnostic);
                return Ok(resolution);
            }
            queued[r] = false;
            resolution.steps += 1;
            let (relation, span) = match self.relations.get(r) {
                Some(entry) => (&entry.relation, entry.span),
                None => continue,
            };
            let relation_id = RelationId(id32(r, "relations")?);
            let proposals = self.evaluate(relation)?;
            let mut inputs: Vec<EventId> = relation
                .fields()
                .iter()
                .filter_map(|f| resolution.latest(*f))
                .collect();
            inputs.sort();
            let exact_inputs = relation.is_exact()
                && relation
                    .fields()
                    .iter()
                    .all(|f| self.value(*f).is_none_or(ValueSet::is_exact));
            let mut because: Option<String> = None;
            for (target, set) in proposals {
                let current = self.slot(target)?.field.value();
                if current.is_subset(&set).map_err(field_error)? {
                    continue;
                }
                let next = current.intersect(&set).map_err(field_error)?;
                let at = target.0 as usize;
                let steps = narrowings.get(at).copied().unwrap_or(0);
                let in_loop = steps >= EXACT_STEPS + watchers.get(at).map_or(0, Vec::len);
                if !significant(current, &next, in_loop) {
                    continue;
                }
                if let Some(steps) = narrowings.get_mut(at) {
                    *steps += 1;
                }
                let rounded = exact_inputs && !set.is_exact();
                let mut reason = because
                    .get_or_insert_with(|| relation.describe(|f| self.name_of(f)))
                    .clone();
                if rounded {
                    reason.push_str(ROUNDED);
                }
                let slot = self
                    .slots
                    .get_mut(target.0 as usize)
                    .ok_or_else(|| ResolveError::unknown_field(target.0))?;
                slot.field
                    .must(set, Origin::derived(span).because(reason))
                    .map_err(field_error)?;
                resolution.push(Event {
                    field: target,
                    set: next.clone(),
                    cause: Cause::Relation(relation_id),
                    inputs: inputs.clone(),
                    rounded,
                })?;
                if next.is_empty() {
                    resolution.outcome = Outcome::Contradiction(target);
                    let diagnostic = self.contradiction(target, &resolution);
                    resolution.diagnostics.push(diagnostic);
                    return Ok(resolution);
                }
                for &w in watchers.get(target.0 as usize).map_or(&[][..], Vec::as_slice) {
                    if !queued[w] {
                        queued[w] = true;
                        queue.push_back(w);
                    }
                }
            }
        }
        Ok(resolution)
    }

    fn event_span(&self, event: &Event) -> Span {
        match &event.cause {
            Cause::Stated(origins) | Cause::Earlier(origins) => {
                origins.first().map_or(Span::DETACHED, |o| o.span)
            }
            Cause::Relation(r) => self
                .relations
                .get(r.0 as usize)
                .map_or(Span::DETACHED, |e| e.span),
        }
    }

    fn event_message(&self, event: &Event) -> String {
        let name = self.name_of(event.field);
        let set = if event.set.is_exact() {
            event.set.to_string()
        } else {
            format!("{} (approximate)", event.set)
        };
        let list = |origins: &[Origin]| -> String {
            origins
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        match &event.cause {
            Cause::Stated(origins) => format!("`{name}` is {} ({})", set, list(origins)),
            Cause::Earlier(origins) => {
                format!("`{name}` was narrowed to {} before ({})", set, list(origins))
            }
            Cause::Relation(r) => format!(
                "`{name}` narrowed to {set} by {}{}",
                self.describe(*r),
                if event.rounded { ROUNDED } else { "" }
            ),
        }
    }

    /// The empty field as a diagnostic: the statements that contradict each other as labels and as the
    /// `statements` argument, the field path as `field`, and the derivation of every one of them, earliest
    /// first, as the trace.
    fn contradiction(&self, field: FieldId, resolution: &Resolution) -> Diagnostic {
        let name = self.name_of(field).to_owned();
        let chain = resolution
            .latest(field)
            .map(|e| resolution.chain(e))
            .unwrap_or_default();
        let last = chain.last().and_then(|e| resolution.event(*e));
        let span = last.map_or(Span::DETACHED, |e| self.event_span(e));
        let mut diagnostic =
            Diagnostic::error(CONTRADICTION, span, format!("`{name}` has no possible value"))
                .with_path(name.clone())
                .with_arg("field", Value::path(name.clone()))
                .with_hint("loosen one of the statements in the derivation, or `waive` it with a reason");
        if let Some(conflict) = self.field(field).and_then(Field::conflict) {
            diagnostic = diagnostic.with_arg(
                "statements",
                Value::List(conflict.statements.iter().map(Statement::to_value).collect()),
            );
            for bound in &conflict.statements {
                diagnostic =
                    diagnostic.with_label(bound.origin.span, format!("{} ({})", bound.set, bound.origin));
            }
        }
        diagnostic.trace = chain
            .iter()
            .filter_map(|e| resolution.event(*e))
            .map(|e| Label {
                span: self.event_span(e),
                message: self.event_message(e),
            })
            .collect();
        diagnostic
    }

    fn incompatible(&self, a: FieldId, b: FieldId, span: Span) -> Diagnostic {
        let (name_a, name_b) = (self.name_of(a).to_owned(), self.name_of(b).to_owned());
        let top = |id: FieldId| self.field(id).map_or(ValueSet::Any, |f| f.top().clone());
        Diagnostic::error(
            INCOMPATIBLE_FIELDS,
            span,
            format!("`{name_a}` and `{name_b}` are joined but hold different kinds of values"),
        )
        .with_arg("a", Value::path(name_a))
        .with_arg("b", Value::path(name_b))
        .with_arg("a_kind", set_value(&top(a)))
        .with_arg("b_kind", set_value(&top(b)))
        .with_hint("rename one of the fields, or connect through an adapter that converts between them")
    }

    fn undecided(&self, pending: &VecDeque<usize>, rank: &[usize], steps: u64) -> Diagnostic {
        let mut pending: Vec<usize> = pending.iter().copied().collect();
        pending.sort_by_key(|r| rank.get(*r).copied().unwrap_or(usize::MAX));
        let mut diagnostic = Diagnostic::warning(
            UNDECIDED,
            Span::DETACHED,
            format!(
                "could not decide: propagation stopped after {steps} steps with {} relations pending",
                pending.len()
            ),
        )
        .with_arg("steps", Value::Int(i64::try_from(steps).unwrap_or(i64::MAX)))
        .with_hint("bound the fields of a loop explicitly, or raise the step budget");
        for r in pending {
            if let Some(entry) = self.relations.get(r) {
                diagnostic = diagnostic.with_label(entry.span, entry.relation.describe(|f| self.name_of(f)));
            }
        }
        diagnostic
    }
}
