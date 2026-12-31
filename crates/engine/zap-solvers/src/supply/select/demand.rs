//! The demand of a design: per part instance the parts that satisfy its must layer, with their
//! preference scores and the locked choice to keep.

use std::fmt::Write as _;

use crate::parts::{Candidate, Catalog, select};
use zap_base::units::Dim;
use zap_model::field::ValueSet;
use zap_model::{Design, Path};

use super::{Line, LineCandidate, Pin};
use crate::supply::layers::{Draw, OfferId};
use crate::supply::lock::{Facts, LockedPart, PartOrigin, misfit};
use crate::supply::snapshot::{mpn_matches, same_manufacturer};

/// Every part instance's needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Demand {
    /// In path order.
    pub lines: Vec<Line>,
}

impl Demand {
    pub fn line(&self, path: &str) -> Option<&Line> {
        self.lines.iter().find(|l| l.path == path)
    }
}

/// What the instance at `path` needs on `boards` boards, with nothing locked.
pub(crate) fn line(
    design: &Design,
    path: &Path,
    facts: &Facts,
    catalog: &Catalog,
    boards: u64,
    draw: Option<Draw>,
) -> Line {
    let mut line = Line {
        path: path.to_string(),
        def: facts.def.clone(),
        boards,
        candidates: Vec::new(),
        draw,
        pinned: None,
        earlier: None,
        placed: None,
        excluded: Default::default(),
        note: String::new(),
        considered: 0,
        ruled_out: Default::default(),
    };
    if let Some(part) = &facts.curated {
        line.candidates.push(LineCandidate {
            part: part.clone(),
            family: String::new(),
            package: facts.package.clone().unwrap_or_default(),
            fields: Default::default(),
            scores: Default::default(),
            component: String::new(),
        });
        for second in &facts.substitutes {
            if second.barred().is_some() {
                line.excluded.insert(line.candidates.len());
            }
            line.candidates.push(LineCandidate {
                part: second.part.clone(),
                family: String::new(),
                package: facts.package.clone().unwrap_or_default(),
                fields: Default::default(),
                scores: Default::default(),
                component: second.component.clone(),
            });
        }
    } else if let Some(req) = &facts.requirement {
        let selection = select(catalog, req);
        line.considered = selection.considered;
        line.ruled_out = selection.ruled_out.clone();
        for candidate in &selection.matches {
            line.candidates.push(LineCandidate {
                part: candidate.part.clone(),
                family: candidate.family.clone(),
                package: candidate.package.clone(),
                fields: own_fields(candidate),
                scores: scores(design, path, candidate, req),
                component: String::new(),
            });
        }
        if line.candidates.is_empty() {
            let ruled: Vec<String> = selection
                .ruled_out
                .iter()
                .map(|(name, n)| format!("{name} ({n})"))
                .collect();
            line.note = if ruled.is_empty() {
                "no family part satisfies the instance".to_owned()
            } else {
                format!(
                    "no family part satisfies the instance; ruled out by {}",
                    ruled.join(", ")
                )
            };
        }
    } else {
        line.note = "no part: the instance states no `part` and no family covers it".to_owned();
    }
    line
}

/// The part of an earlier choice for the line if it still fits the instance.
pub(crate) fn pin_of(line: &Line, facts: &Facts, locked: &LockedPart, catalog: &Catalog) -> Option<Pin> {
    if locked.origin == PartOrigin::Open || locked.mpn.is_empty() || misfit(facts, locked, catalog).is_some()
    {
        return None;
    }
    let matches = |c: &LineCandidate| {
        c.family == locked.family
            && c.component == locked.component
            && (mpn_matches(&c.part.mpn, &locked.mpn) || c.part.mpn.eq_ignore_ascii_case(&locked.mpn))
    };
    // A second source may carry the curated part's number (a licensed or cloned part); the
    // manufacturer tells them apart.
    let at = line
        .candidates
        .iter()
        .position(|c| matches(c) && same_manufacturer(&c.part.manufacturer, &locked.manufacturer))
        .or_else(|| line.candidates.iter().position(matches));
    at.map(|candidate| Pin {
        candidate,
        mpn: locked.mpn.clone(),
        offer: locked.offer.as_ref().map(OfferId::from),
        own: locked.shelves.clone(),
    })
}

/// What the fields of an instance prefer, as text: selection reads it, and the hash of its facts does not have it.
pub(crate) fn wants(design: &Design, path: &Path) -> String {
    let mut out = String::new();
    for (field, value) in design.fields().range(path.clone()..) {
        if !field.starts_with(path) {
            break;
        }
        if field.parent().as_ref() == Some(path)
            && let (Some(name), Some(wish)) = (field.last(), value.effective_prefer())
        {
            let _ = writeln!(out, "{name} {:?}", wish.prefer);
        }
    }
    out
}

/// The candidate's fields under the instance's names, with the MLCC's DC bias loss as `bias_loss`.
pub(crate) fn own_fields(candidate: &Candidate) -> std::collections::BTreeMap<String, ValueSet> {
    let mut fields = candidate.fields.clone();
    if let Some(loss) = candidate.bias_loss {
        fields.insert("bias_loss".to_owned(), ValueSet::quantity(Dim::NONE, loss));
    }
    fields
}

/// The candidate's score against every field of the instance that states a preference and that the
/// candidate has data for.
fn scores(
    design: &Design,
    path: &Path,
    candidate: &Candidate,
    req: &crate::parts::Requirement,
) -> std::collections::BTreeMap<String, zap_model::field::Score> {
    let mut out = std::collections::BTreeMap::new();
    for (field_path, field) in design.fields().range(path.clone()..) {
        if !field_path.starts_with(path) {
            break;
        }
        if field_path.parent().as_ref() != Some(path) || field.effective_prefer().is_none() {
            continue;
        }
        let Some(name) = field_path.last().map(ToString::to_string) else {
            continue;
        };
        let own = if name == "c_eff" {
            candidate.c_eff(req)
        } else {
            candidate.fields.get(&name).cloned()
        };
        if let Some(Ok(score)) = own.map(|set| field.score(&set)) {
            out.insert(name, score);
        }
    }
    out
}
