use core::cmp::Ordering;

use zap_base::diag::{Arg, Code, Diagnostic, Span, Value};

use crate::field::{FieldError, Origin, OriginKind, Prefer, Score, ValueSet};

#[cfg(test)]
mod tests;

/// The code of [`Conflict::to_diagnostic`].
pub const FIELD_CONFLICT: Code = Code("field.conflict");
/// The code of [`ReplacementConflict::to_diagnostic`].
pub const FIELD_REPLACED_TWICE: Code = Code("field.replaced_twice");

/// One *must* statement: a set and where it comes from.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Bound {
    pub set: ValueSet,
    pub origin: Origin,
}

impl Bound {
    /// The canonical order of statements: by origin, then by set, so two statements from one place
    /// (one loop, one relation) still have a fixed order.
    fn canonical_cmp(&self, other: &Bound) -> Ordering {
        self.origin
            .cmp(&other.origin)
            .then_with(|| self.set.canonical_cmp(&other.set))
    }

    /// The bound as a structured diagnostic argument: the set, its origin kind and reason.
    pub fn to_value(&self) -> Value {
        let mut fields = vec![
            Arg::new("set", set_value(&self.set)),
            Arg::new("origin", Value::text(self.origin.kind.name())),
        ];
        if let Some(reason) = &self.origin.reason {
            fields.push(Arg::new("reason", Value::text(reason.clone())));
        }
        Value::record(fields)
    }
}

/// A value set as a structured diagnostic value: a list of ranges with the dimension for quantities, the
/// atoms or booleans otherwise.
pub fn set_value(set: &ValueSet) -> Value {
    match set {
        ValueSet::Any => Value::text("any"),
        ValueSet::Empty => Value::List(Vec::new()),
        ValueSet::Quantity(q) => Value::record([
            Arg::new(
                "parts",
                Value::List(
                    q.parts()
                        .iter()
                        .map(|p| Value::range(p.lo_f64(), p.hi_f64()))
                        .collect(),
                ),
            ),
            Arg::new("dim", Value::text(crate::field::fmt_dim(q.dim()))),
        ]),
        ValueSet::Discrete(atoms) => {
            Value::List(atoms.atoms().iter().map(|a| Value::text(a.as_str())).collect())
        }
        ValueSet::Bool(b) => Value::List(
            [false, true]
                .into_iter()
                .filter(|v| b.has(*v))
                .map(Value::Bool)
                .collect(),
        ),
    }
}

/// One *prefer* statement. `depth` is the nesting depth of the scope that wrote it; the innermost wins.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct PreferStatement {
    pub prefer: Prefer,
    pub origin: Origin,
    pub depth: u32,
}

/// The only statements that replace instead of narrow (`docs/02-core.typ`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReplaceKind {
    Override,
    Transform,
    Waive,
}

impl ReplaceKind {
    /// The keyword as written in source.
    pub fn name(self) -> &'static str {
        match self {
            ReplaceKind::Override => "override",
            ReplaceKind::Transform => "transform",
            ReplaceKind::Waive => "waive",
        }
    }
}

/// A recorded replacement. What it set aside is [`Field::superseded`].
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Replacement {
    kind: ReplaceKind,
    bound: Bound,
}

impl Replacement {
    pub fn kind(&self) -> ReplaceKind {
        self.kind
    }
    pub fn bound(&self) -> &Bound {
        &self.bound
    }
}

/// What a *must* statement did to the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Narrowing {
    Unchanged,
    Narrowed,
    /// This statement made the field empty; [`Field::conflict`] names the statements involved.
    Emptied,
    /// A replacement is in force and this statement is not derived: it is recorded as superseded.
    Superseded,
}

/// Statements that together leave no value. The list is minimal (dropping any one leaves a value) and in
/// canonical order (by origin, then set), so it does not depend on the order the statements were made in.
#[derive(Clone, Debug)]
pub struct Conflict {
    pub statements: Vec<Bound>,
}

impl Conflict {
    /// The conflict as a diagnostic; the arguments are `field` (path) and `statements` (a list of bounds,
    /// see [`Bound::to_value`]).
    pub fn to_diagnostic(&self, field: &str) -> Diagnostic {
        let span = self.statements.first().map_or(Span::DETACHED, |b| b.origin.span);
        let mut diagnostic = Diagnostic::error(
            FIELD_CONFLICT,
            span,
            format!(
                "`{field}` has no possible value: {} statements contradict each other",
                self.statements.len()
            ),
        )
        .with_path(field)
        .with_arg("field", Value::path(field))
        .with_arg(
            "statements",
            Value::List(self.statements.iter().map(Bound::to_value).collect()),
        );
        for bound in &self.statements {
            diagnostic =
                diagnostic.with_label(bound.origin.span, format!("{} ({})", bound.set, bound.origin));
        }
        diagnostic.with_hint("loosen one of these statements, or `waive` it with a reason")
    }
}

/// More than one replacement of one field (two overrides, an override and a waive). The field keeps the
/// intersection of all of them, which does not depend on their order, but which one was meant is the
/// user's decision.
#[derive(Clone, Debug)]
pub struct ReplacementConflict {
    pub replacements: Vec<Replacement>,
}

impl ReplacementConflict {
    pub fn to_diagnostic(&self, field: &str) -> Diagnostic {
        let span = self
            .replacements
            .first()
            .map_or(Span::DETACHED, |r| r.bound.origin.span);
        let mut diagnostic = Diagnostic::error(
            FIELD_REPLACED_TWICE,
            span,
            format!("`{field}` is replaced {} times", self.replacements.len()),
        )
        .with_path(field)
        .with_arg("field", Value::path(field))
        .with_arg(
            "replacements",
            Value::List(self.replacements.iter().map(|r| r.bound.to_value()).collect()),
        );
        for replacement in &self.replacements {
            diagnostic = diagnostic.with_label(
                replacement.bound.origin.span,
                format!("{} to {}", replacement.kind.name(), replacement.bound.set),
            );
        }
        diagnostic.with_hint("keep one replacement per field")
    }
}

/// The preference that applies, after clipping to the hard set.
#[derive(Clone, Debug)]
pub struct EffectivePrefer {
    pub prefer: Prefer,
    pub origin: Origin,
    /// The written preference pointed outside *must* and was moved inside (a lint).
    pub clipped: bool,
}

/// A field: its kind (`top`), the *must* layer, every statement with its origin (accumulated, never
/// overwritten), the *prefer* statements and the replacements.
///
/// The hard set does not depend on the order of calls. Without a replacement it is `top` ∩ every statement.
/// With replacements (`override`, transforms, `waive`) it is `top` ∩ every replacement ∩ every *derived*
/// statement: a stated, default, policy or target statement is superseded whether it was made before or
/// after the replacement, while what the resolver derives from other fields still narrows.
/// Equal when every statement is (sets by their bits), so an unchanged field compares equal to itself.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Field {
    top: ValueSet,
    must: ValueSet,
    /// Every *must* statement, in call order.
    stated: Vec<Bound>,
    /// The bounds in force while replaced: the replacements' bounds, then the derived statements.
    in_force: Vec<Bound>,
    prefers: Vec<PreferStatement>,
    /// In canonical order of their bounds.
    replacements: Vec<Replacement>,
}

impl Field {
    /// A field of the kind `top`, e.g. [`ValueSet::quantity_any`] for a voltage, before any statement.
    pub fn new(top: ValueSet) -> Field {
        Field {
            must: top.clone(),
            top,
            stated: Vec::new(),
            in_force: Vec::new(),
            prefers: Vec::new(),
            replacements: Vec::new(),
        }
    }

    pub fn top(&self) -> &ValueSet {
        &self.top
    }
    /// The current hard set.
    pub fn value(&self) -> &ValueSet {
        &self.must
    }
    /// The statements in force: every statement, or while replaced the replacements and the derived
    /// statements (see [`Field`]).
    pub fn bounds(&self) -> &[Bound] {
        if self.replacements.is_empty() {
            &self.stated
        } else {
            &self.in_force
        }
    }
    /// Every *must* statement ever made, superseded or not, in call order.
    pub fn statements(&self) -> &[Bound] {
        &self.stated
    }
    /// The statements set aside by the replacements (empty when there is none).
    pub fn superseded(&self) -> Vec<&Bound> {
        if self.replacements.is_empty() {
            return Vec::new();
        }
        self.stated.iter().filter(|b| !is_derived(b)).collect()
    }
    /// Every place in the field.
    pub(crate) fn places(&self) -> impl Iterator<Item = Span> + '_ {
        let bounds = self.stated.iter().chain(&self.in_force);
        let replaced = self.replacements.iter().map(|r| &r.bound);
        let prefers = self.prefers.iter().map(|p| p.origin.span);
        bounds.chain(replaced).map(|b| b.origin.span).chain(prefers)
    }

    /// Moves every place; `None` once `to` has none for one.
    pub(crate) fn move_places(&mut self, to: &dyn Fn(Span) -> Option<Span>) -> Option<()> {
        let bounds = self.stated.iter_mut().chain(&mut self.in_force);
        let bounds = bounds.chain(self.replacements.iter_mut().map(|r| &mut r.bound));
        let origins = bounds.map(|b| &mut b.origin);
        for origin in origins.chain(self.prefers.iter_mut().map(|p| &mut p.origin)) {
            origin.span = to(origin.span)?;
        }
        Some(())
    }
    pub fn prefers(&self) -> &[PreferStatement] {
        &self.prefers
    }
    pub fn replacements(&self) -> &[Replacement] {
        &self.replacements
    }
    pub fn is_empty(&self) -> bool {
        self.must.is_empty()
    }

    /// Narrows by intersection and records the statement. A set of another kind than the field is a misuse
    /// (error); a contradiction is reported as [`Narrowing::Emptied`] and kept as data. While the field is
    /// replaced, a statement that is not derived is only recorded ([`Narrowing::Superseded`]).
    pub fn must(&mut self, set: ValueSet, origin: Origin) -> Result<Narrowing, FieldError> {
        // Only for the error of a set of another kind.
        self.top.is_subset(&set)?;
        let next = self.must.intersect(&set)?;
        let bound = Bound { set, origin };
        self.stated.push(bound.clone());
        if !self.replacements.is_empty() {
            if !is_derived(&bound) {
                return Ok(Narrowing::Superseded);
            }
            self.in_force.push(bound);
        }
        let was_empty = self.must.is_empty();
        let narrowing = if next.same(&self.must) {
            Narrowing::Unchanged
        } else if next.is_empty() && !was_empty {
            Narrowing::Emptied
        } else {
            Narrowing::Narrowed
        };
        self.must = next;
        Ok(narrowing)
    }

    /// `override`, a transform or `waive`: from now on the hard set is `top` ∩ the replacements ∩ the derived
    /// statements, whenever the other statements are made (see [`Field`]). A second replacement is kept
    /// (intersected) and reported by [`Field::replacement_conflict`].
    pub fn replace(&mut self, kind: ReplaceKind, set: ValueSet, origin: Origin) -> Result<(), FieldError> {
        self.top.intersect(&set)?;
        let bound = Bound { set, origin };
        let at = self
            .replacements
            .partition_point(|r| r.bound.canonical_cmp(&bound).then(r.kind.cmp(&kind)).is_le());
        self.replacements.insert(at, Replacement { kind, bound });
        self.in_force = self
            .replacements
            .iter()
            .map(|r| r.bound.clone())
            .chain(self.stated.iter().filter(|b| is_derived(b)).cloned())
            .collect();
        self.must = meet_all(&self.top, &self.in_force)?;
        Ok(())
    }

    /// When the field is replaced more than once: all replacements, in canonical order.
    pub fn replacement_conflict(&self) -> Option<ReplacementConflict> {
        (self.replacements.len() > 1).then(|| ReplacementConflict {
            replacements: self.replacements.clone(),
        })
    }

    /// When the field is empty: a minimal set of statements that contradict each other.
    pub fn conflict(&self) -> Option<Conflict> {
        if !self.must.is_empty() {
            return None;
        }
        let mut core = self.bounds().to_vec();
        core.sort_by(Bound::canonical_cmp);
        let mut i = 0;
        while i < core.len() {
            let mut trial = core.clone();
            trial.remove(i);
            if satisfiable(&self.top, &trial) {
                i += 1;
            } else {
                core = trial;
            }
        }
        Some(Conflict { statements: core })
    }

    pub fn prefer(&mut self, prefer: Prefer, origin: Origin, depth: u32) {
        self.prefers.push(PreferStatement {
            prefer,
            origin,
            depth,
        });
    }

    /// The innermost preference (greatest depth; among equals the first by origin, then by the written
    /// preference), clipped to *must*. Independent of the order of the `prefer` calls.
    pub fn effective_prefer(&self) -> Option<EffectivePrefer> {
        let best = self.prefers.iter().max_by(|a, b| {
            a.depth
                .cmp(&b.depth)
                .then_with(|| b.origin.cmp(&a.origin))
                // `Prefer` holds floats and has no order; its debug text is a fixed, total stand-in.
                .then_with(|| format!("{:?}", b.prefer).cmp(&format!("{:?}", a.prefer)))
        })?;
        Some(match best.prefer.clipped_to(&self.must) {
            Some(prefer) => EffectivePrefer {
                prefer,
                origin: best.origin.clone(),
                clipped: true,
            },
            None => EffectivePrefer {
                prefer: best.prefer.clone(),
                origin: best.origin.clone(),
                clipped: false,
            },
        })
    }

    /// The score of a candidate set against the effective preference (flat when there is none).
    pub fn score(&self, candidate: &ValueSet) -> Result<Score, FieldError> {
        match self.effective_prefer() {
            Some(effective) => effective.prefer.score(candidate, &self.must),
            None => Prefer::Any.score(candidate, &self.must),
        }
    }
}

fn is_derived(bound: &Bound) -> bool {
    bound.origin.kind == OriginKind::Derived
}

fn meet_all(top: &ValueSet, bounds: &[Bound]) -> Result<ValueSet, FieldError> {
    bounds
        .iter()
        .try_fold(top.clone(), |acc, bound| acc.intersect(&bound.set))
}

/// Statements are kind-checked on entry, so a failing intersection cannot happen here; it counts as
/// satisfiable, which keeps a conflict list from ever naming a statement that is not involved.
fn satisfiable(top: &ValueSet, bounds: &[Bound]) -> bool {
    !matches!(meet_all(top, bounds), Ok(set) if set.is_empty())
}
