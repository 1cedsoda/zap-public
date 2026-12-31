//! Layer parameters with requirements, resolved to concrete layers (`docs/07-layout.typ`, "Layer
//! parameters").

use core::fmt;
use std::collections::BTreeMap;

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::Nm;
use zap_model::Path;

use crate::layers::{CopperUse, LayerKind, Side, Stackup, codes};

#[cfg(test)]
mod tests;

/// `layer ref: Copper { kind: Plane, adjacent_to: rf }`: a named layer a component's layout needs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayerParam {
    pub name: String,
    pub kind: LayerKind,
    pub requirements: Vec<Requirement>,
    /// If unsatisfiable, the geometry on it is dropped (reported) instead of being an error.
    pub optional: bool,
    /// Bound explicitly by the designer to the stackup layer of this name (`on { rf: L4 }`).
    pub explicit: Option<String>,
}

impl LayerParam {
    pub fn new(name: impl Into<String>, kind: LayerKind) -> LayerParam {
        LayerParam {
            name: name.into(),
            kind,
            requirements: Vec::new(),
            optional: false,
            explicit: None,
        }
    }

    pub fn copper(name: impl Into<String>) -> LayerParam {
        LayerParam::new(name, LayerKind::Copper)
    }

    pub fn require(mut self, requirement: Requirement) -> LayerParam {
        self.requirements.push(requirement);
        self
    }

    pub fn optional(mut self) -> LayerParam {
        self.optional = true;
        self
    }

    pub fn on(mut self, layer: impl Into<String>) -> LayerParam {
        self.explicit = Some(layer.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Requirement {
    /// `kind: Plane`: the copper layer's use.
    Use(CopperUse),
    /// `adjacent_to: rf`: the next layer of the same kind as the parameter `rf`.
    AdjacentTo(String),
    /// `require dielectric(self, other).thickness in min .. max` (inclusive).
    Dielectric { other: String, min: Nm, max: Nm },
}

impl Requirement {
    fn other(&self) -> Option<&str> {
        match self {
            Requirement::Use(_) => None,
            Requirement::AdjacentTo(other) | Requirement::Dielectric { other, .. } => Some(other),
        }
    }
}

impl fmt::Display for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Requirement::Use(u) => write!(f, "kind: {}", u.name()),
            Requirement::AdjacentTo(other) => write!(f, "adjacent_to: {other}"),
            Requirement::Dielectric { other, min, max } => write!(
                f,
                "dielectric to `{other}` in {}mm .. {}mm",
                mm_exact(*min),
                mm_exact(*max)
            ),
        }
    }
}

/// A length in millimeters, exactly: the nanometers as a decimal with trailing zeros dropped.
fn mm_exact(n: Nm) -> String {
    let sign = if n.0 < 0 { "-" } else { "" };
    let abs = n.0.unsigned_abs();
    let (whole, fraction) = (abs / 1_000_000, abs % 1_000_000);
    if fraction == 0 {
        return format!("{sign}{whole}");
    }
    let digits = format!("{fraction:06}");
    format!("{sign}{whole}.{}", digits.trim_end_matches('0'))
}

/// The outcome of [`resolve_params`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParamResolution {
    /// Parameter name to stackup layer index.
    pub layers: BTreeMap<String, usize>,
    /// Optional parameters that could not be satisfied; their geometry is dropped.
    pub dropped: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

/// More than this many candidate combinations is reported instead of searched.
const SEARCH_LIMIT: u64 = 1 << 20;

/// Resolves layer parameters for an instance mounted on `side`. Candidates are tried from the mounting side
/// inward (the antenna on `L1` takes `L2` as its reference plane), parameters in the given order, and the
/// first assignment that satisfies every requirement wins, so the result is deterministic. If no assignment
/// exists, the optional parameters are dropped and the rest is tried again; what still fails is a
/// `layers.unsatisfiable` error.
pub fn resolve_params(
    stackup: &Stackup,
    side: Side,
    params: &[LayerParam],
    instance: &Path,
) -> ParamResolution {
    let mut out = ParamResolution::default();
    let names: BTreeMap<&str, usize> = params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i))
        .collect();

    // Unary pass: candidates per parameter from its kind, explicit layer and use.
    let mut candidates: Vec<Option<Vec<usize>>> = Vec::with_capacity(params.len());
    for param in params {
        for requirement in &param.requirements {
            if let Some(other) = requirement.other()
                && !names.contains_key(other)
            {
                out.diagnostics.push(
                    Diagnostic::error(
                        codes::UNKNOWN_PARAM,
                        Span::DETACHED,
                        format!(
                            "layer parameter `{}` of `{instance}` refers to `{other}`, which is not a layer parameter",
                            param.name
                        ),
                    )
                    .with_path(instance.to_string()),
                );
            }
        }
        let mismatched = param.requirements.iter().find_map(|r| match r {
            Requirement::AdjacentTo(other) => names
                .get(other.as_str())
                .map(|&o| &params[o])
                .filter(|o| o.kind != param.kind),
            _ => None,
        });
        if let Some(other) = mismatched {
            out.diagnostics.push(
                Diagnostic::error(
                    codes::UNSATISFIABLE,
                    Span::DETACHED,
                    format!(
                        "layer parameter `{}` of `{instance}` asks to be adjacent to `{}`, but `adjacent_to` needs two layers of the same kind ({} and {})",
                        param.name,
                        other.name,
                        param.kind.name(),
                        other.kind.name()
                    ),
                )
                .with_path(instance.to_string()),
            );
            candidates.push(None);
            continue;
        }
        candidates.push(unary_candidates(
            stackup,
            side,
            param,
            instance,
            &mut out.diagnostics,
        ));
    }

    let mut active: Vec<usize> = Vec::new();
    for (i, param) in params.iter().enumerate() {
        match &candidates[i] {
            Some(list) if !list.is_empty() => active.push(i),
            Some(_) => report_failure(stackup, &[param], instance, &mut out),
            None => {}
        }
    }

    let found = search(
        stackup,
        params,
        &names,
        &candidates,
        &active,
        instance,
        &mut out.diagnostics,
    );
    let assignment = match found {
        Some(a) => Some(a),
        None => {
            let required: Vec<usize> = active.iter().copied().filter(|i| !params[*i].optional).collect();
            let optional: Vec<&LayerParam> = active
                .iter()
                .filter(|i| params[**i].optional)
                .map(|i| &params[*i])
                .collect();
            if optional.is_empty() {
                let failing: Vec<&LayerParam> = active.iter().map(|i| &params[*i]).collect();
                report_failure(stackup, &failing, instance, &mut out);
                None
            } else {
                match search(
                    stackup,
                    params,
                    &names,
                    &candidates,
                    &required,
                    instance,
                    &mut out.diagnostics,
                ) {
                    Some(a) => {
                        // Add the optional parameters back one at a time, in order, keeping each that
                        // still leaves a solution: only the conflicting ones are dropped.
                        let (mut kept, mut best) = (required.clone(), a);
                        let mut dropped: Vec<&LayerParam> = Vec::new();
                        for param in optional {
                            let Some(&o) = names.get(param.name.as_str()) else {
                                continue;
                            };
                            let mut trial = kept.clone();
                            trial.push(o);
                            trial.sort_unstable();
                            match search(
                                stackup,
                                params,
                                &names,
                                &candidates,
                                &trial,
                                instance,
                                &mut out.diagnostics,
                            ) {
                                Some(b) => (kept, best) = (trial, b),
                                None => dropped.push(param),
                            }
                        }
                        if !dropped.is_empty() {
                            report_failure(stackup, &dropped, instance, &mut out);
                        }
                        Some(best)
                    }
                    None => {
                        let failing: Vec<&LayerParam> = active.iter().map(|i| &params[*i]).collect();
                        report_failure(stackup, &failing, instance, &mut out);
                        None
                    }
                }
            }
        }
    };
    if let Some(assignment) = assignment {
        for (i, layer) in assignment {
            out.layers.insert(params[i].name.clone(), layer);
        }
    }
    out
}

fn unary_candidates(
    stackup: &Stackup,
    side: Side,
    param: &LayerParam,
    instance: &Path,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Vec<usize>> {
    let mut list = match &param.explicit {
        Some(name) => match stackup.index_of(name) {
            Some(index) => vec![index],
            None => {
                diagnostics.push(
                    Diagnostic::error(
                        codes::UNKNOWN_LAYER,
                        Span::DETACHED,
                        format!(
                            "layer parameter `{}` of `{instance}` is bound to `{name}`, which stackup `{}` does not have",
                            param.name, stackup.name
                        ),
                    )
                    .with_path(instance.to_string()),
                );
                return None;
            }
        },
        None => stackup.of_kind(param.kind),
    };
    if param.explicit.is_none() && side == Side::Bottom {
        list.reverse();
    }
    list.retain(|i| {
        stackup.layer(*i).is_some_and(|layer| {
            layer.kind == param.kind
                && param.requirements.iter().all(|r| match r {
                    Requirement::Use(u) => layer.copper_use == Some(*u),
                    _ => true,
                })
        })
    });
    Some(list)
}

/// Backtracking over `active` parameters in order; a binary requirement is checked as soon as both of its
/// parameters are assigned. Returns the first complete assignment, or `None`.
fn search(
    stackup: &Stackup,
    params: &[LayerParam],
    names: &BTreeMap<&str, usize>,
    candidates: &[Option<Vec<usize>>],
    active: &[usize],
    instance: &Path,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Vec<(usize, usize)>> {
    let size = active
        .iter()
        .map(|i| candidates[*i].as_ref().map_or(1, |c| c.len().max(1) as u64))
        .fold(1u64, u64::saturating_mul);
    if size > SEARCH_LIMIT {
        diagnostics.push(
            Diagnostic::error(
                codes::UNSATISFIABLE,
                Span::DETACHED,
                format!("`{instance}` has too many layer parameter combinations to search ({size})"),
            )
            .with_path(instance.to_string())
            .with_hint("bind some of the parameters explicitly"),
        );
        return None;
    }
    let mut assigned: BTreeMap<usize, usize> = BTreeMap::new();
    if step(stackup, params, names, candidates, active, 0, &mut assigned) {
        Some(
            active
                .iter()
                .filter_map(|i| assigned.get(i).map(|l| (*i, *l)))
                .collect(),
        )
    } else {
        None
    }
}

fn step(
    stackup: &Stackup,
    params: &[LayerParam],
    names: &BTreeMap<&str, usize>,
    candidates: &[Option<Vec<usize>>],
    active: &[usize],
    depth: usize,
    assigned: &mut BTreeMap<usize, usize>,
) -> bool {
    let Some(&current) = active.get(depth) else {
        return true;
    };
    let Some(list) = candidates[current].as_ref() else {
        return false;
    };
    for &layer in list {
        assigned.insert(current, layer);
        if consistent(stackup, params, names, active, assigned, current)
            && step(stackup, params, names, candidates, active, depth + 1, assigned)
        {
            return true;
        }
        assigned.remove(&current);
    }
    false
}

/// Checks every binary requirement between `current` and an already assigned parameter, both directions.
/// A requirement on a parameter outside `active` (unbound: it failed on its own, or was dropped) cannot be
/// checked and does not hold.
fn consistent(
    stackup: &Stackup,
    params: &[LayerParam],
    names: &BTreeMap<&str, usize>,
    active: &[usize],
    assigned: &BTreeMap<usize, usize>,
    current: usize,
) -> bool {
    let holds = |owner: usize, requirement: &Requirement| -> bool {
        let Some(other) = requirement.other().and_then(|n| names.get(n)) else {
            return true;
        };
        if !active.contains(other) {
            return false;
        }
        let (Some(a), Some(b)) = (assigned.get(&owner), assigned.get(other)) else {
            return true;
        };
        match requirement {
            Requirement::Use(_) => true,
            Requirement::AdjacentTo(_) => stackup.adjacent(*a, *b),
            Requirement::Dielectric { min, max, .. } => {
                let d = stackup.dielectric_between(*a, *b);
                a != b && *min <= d && d <= *max
            }
        }
    };
    for (owner, param) in params.iter().enumerate() {
        // The requirements of a parameter outside `active` are not part of this search: it is not bound.
        let involved = active.contains(&owner)
            && (owner == current
                || param
                    .requirements
                    .iter()
                    .any(|r| r.other().and_then(|n| names.get(n)) == Some(&current)));
        if involved && !param.requirements.iter().all(|r| holds(owner, r)) {
            return false;
        }
    }
    true
}

fn report_failure(stackup: &Stackup, failing: &[&LayerParam], instance: &Path, out: &mut ParamResolution) {
    let all_optional = failing.iter().all(|p| p.optional);
    let list = failing
        .iter()
        .map(|p| format!("`{}`", p.name))
        .collect::<Vec<_>>()
        .join(", ");
    let mut diagnostic = if all_optional {
        out.dropped.extend(failing.iter().map(|p| p.name.clone()));
        Diagnostic::warning(
            codes::OPTIONAL_DROPPED,
            Span::DETACHED,
            format!(
                "no layers of stackup `{}` satisfy the optional layer parameter(s) {list} of `{instance}`; their geometry is dropped",
                stackup.name
            ),
        )
    } else {
        Diagnostic::error(
            codes::UNSATISFIABLE,
            Span::DETACHED,
            format!(
                "no layers of stackup `{}` satisfy the layer parameter(s) {list} of `{instance}`",
                stackup.name
            ),
        )
    }
    .with_path(instance.to_string());
    for param in failing {
        let requirements = param
            .requirements
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let explicit = param
            .explicit
            .as_ref()
            .map(|l| format!(", bound to `{l}`"))
            .unwrap_or_default();
        diagnostic = diagnostic.with_hint(format!(
            "`{}`: {}{explicit} {{ {requirements} }}",
            param.name,
            param.kind.name()
        ));
    }
    out.diagnostics.push(diagnostic);
}
