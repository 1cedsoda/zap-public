//! What a target may state of a part beside its drawings: values that may be relied on, with the page they come from, and
//! the names of those that may not.

use crate::Engine;
use crate::util::{golden, package_statement, text, visible};
use zs_ir::{Facts, Rated};
use zs_model::{Claim, Id, Route, Value};
use zs_overlap::{Reduced, Status};
use zs_schema::Shape;
use zs_store::{Reads, must};
use zs_terms::Audience;

impl Engine {
    pub fn facts(&self, id: &Id, audience: &Audience) -> Facts {
        let p = &self.view();
        let claims = p.claims(id);
        let mut values = Vec::new();
        let mut left_out = Vec::new();
        for (property, reduced) in self.reduced(id, audience) {
            // Only quantities: a text or a count is no limit.
            let Some(shape) = zs_schema::get(&property)
                .filter(|d| d.unit.is_some())
                .map(|d| d.shape)
            else {
                continue;
            };
            let chosen = claims
                .iter()
                .find(|c| c.id == reduced.chosen && visible(c, audience));
            let Some(claim) = chosen else { continue };
            match doubt(&reduced, claim) {
                Some(doubt) => left_out.push(format!("{property} {}: {doubt}", reduced.value)),
                None => values.extend(rated(&property, shape, &reduced, claim)),
            }
        }
        let number = golden(p, id).map(|(_, number)| number);
        let shared_number = number.is_some_and(|number| {
            must(self.store.facts().named("mpn", &number))
                .iter()
                .any(|(key, other)| {
                    let same = key.value.split_once('/').is_some_and(|(_, n)| n == number);
                    same && p.resolve(other).is_some_and(|other| other != *id)
                })
        });
        Facts {
            id: id.to_string(),
            day: zs_model::now().format("%Y-%m-%d").to_string(),
            shared_number,
            category: text(p, id, "category").unwrap_or_default(),
            package: package_statement(p, id)
                .and_then(|s| s.resolved.chosen().cloned())
                .and_then(|outline| zs_gen::package(&outline)),
            values,
            left_out,
        }
    }
}

/// Why a value may not be relied on. A distributor's attribute alone is a weak source: it is retyped by hand and often is
/// that of a sibling. Copies of one source are one source.
fn doubt(reduced: &Reduced, claim: &Claim) -> Option<String> {
    if reduced.status == Status::Open {
        return Some("sources disagree".into());
    }
    let is_strong = matches!(claim.route, Route::Extract | Route::Review | Route::Grammar);
    (!is_strong && reduced.confirmations.len() < 2).then(|| format!("only {} states it", source_of(claim)))
}

fn source_of(claim: &Claim) -> &str {
    claim.upstream.as_deref().unwrap_or(&claim.source.connection)
}

fn rated(property: &str, shape: Shape, reduced: &Reduced, claim: &Claim) -> Option<Rated> {
    let (value, min, max, unit) = match (&reduced.value, shape) {
        (Value::Quantity { value, unit }, Shape::UpperLimit) => (None, None, Some(*value), unit),
        (Value::Quantity { value, unit }, Shape::LowerLimit) => (None, Some(*value), None, unit),
        (Value::Quantity { value, unit }, _) => (Some(*value), None, None, unit),
        (Value::Range { min, max, unit }, _) => (None, *min, *max, unit),
        _ => return None,
    };
    // A page counts only where it is one of the maker's own document.
    let is_maker = source_of(claim).starts_with("manufacturer");
    let anchor = claim.evidence.first().filter(|_| is_maker);
    let mut sources = reduced.confirmations.clone();
    if sources.is_empty() {
        sources.push(source_of(claim).to_owned());
    }
    Some(Rated {
        property: property.to_owned(),
        min,
        max,
        value,
        unit: unit.symbol().to_owned(),
        conditions: claim
            .conditions
            .iter()
            .map(|c| (c.name.clone(), c.value.to_string()))
            .collect(),
        page: anchor.map(|a| a.page),
        words: anchor.map(|a| a.text.clone()).unwrap_or_default(),
        sources,
    })
}
