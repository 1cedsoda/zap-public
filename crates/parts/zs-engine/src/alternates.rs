//! Parts that can stand in for another (`zs-alternates`), over the part world.

use crate::util::*;
use crate::view::{AlternateView, AlternatesView};
use crate::{Engine, Result, card};
use std::collections::BTreeMap;
use zs_alternates::{PartFacts, Rule, Stated};
use zs_derive::Reader;
use zs_identity::Outline;
use zs_model::{Id, Unit, Value};
use zs_overlap::{Policy, Reliability};
use zs_store::IndexQuery;
use zs_terms::Audience;

/// Parts of a category that are compared; each one means reading all its claims.
const COMPARED: usize = 500;

struct Facts {
    id: String,
    category: Option<String>,
    function: Option<String>,
    properties: BTreeMap<String, Stated>,
    outline: Option<Outline>,
    form: Option<String>,
    pins: Option<Vec<(String, String)>>,
}

/// What a part does within its category. The category alone puts NPN beside PNP and buck beside boost
/// converters; where the words do not settle it, there is no answer and nothing is compared.
fn function(category: &str, words: &str) -> Option<String> {
    let c = category.to_lowercase();
    let text = words.to_lowercase();
    let has = |w: &str| text.split(|c: char| !c.is_alphanumeric()).any(|t| t == w);
    let one = |a: bool, b: bool, x: &str, y: &str| match (a, b) {
        (true, false) => Some(x.to_owned()),
        (false, true) => Some(y.to_owned()),
        _ => None,
    };
    let array = ["array", "network"].iter().any(|w| c.contains(w));
    if c.contains("bipolar") || c.contains("bjt") {
        return one(has("npn"), has("pnp"), "npn", "pnp");
    }
    if c.contains("mosfet") {
        let channel =
            |l: &str| text.contains(&format!("{l}-channel")) || text.contains(&format!("{l} channel"));
        return one(channel("n"), channel("p"), "nmos", "pmos");
    }
    if c.contains("linear") && c.contains("regulator") || c.contains("(ldo)") {
        return Some("linear_regulator".into());
    }
    if c.contains("dc-dc") {
        let down = has("buck") || text.contains("step-down") || text.contains("step down");
        let up = has("boost") || text.contains("step-up") || text.contains("step up");
        return one(down, up, "buck", "boost");
    }
    if c.contains("esd") || c.contains("tvs") {
        return Some("protection".into());
    }
    if c.contains("oscillator") {
        return Some("oscillator".into());
    }
    if c.contains("crystal") {
        return Some("crystal".into());
    }
    if array {
        return None;
    }
    ["resistor", "capacitor", "inductor", "ferrite", "diode"]
        .iter()
        .find(|k| c.contains(*k))
        .map(|k| (*k).to_owned())
        .or_else(|| {
            c.split(|c: char| !c.is_alphanumeric())
                .any(|t| t == "led")
                .then(|| "led".into())
        })
}

impl Facts {
    fn of(e: &Engine, p: &Reader, id: &Id, policy: &Policy, rel: &Reliability) -> Facts {
        let claims = public_claims(p, id);
        let reduced = e.reduce_with(&refs(&claims), policy, rel);
        let said = |name: &str| {
            reduced
                .get(name)
                .and_then(|r| r.value.as_text().map(str::to_owned))
        };
        let category = said("category");
        let words = format!(
            "{} {}",
            category.as_deref().unwrap_or_default(),
            said("description").unwrap_or_default()
        );
        let outline = package_statement(p, id).and_then(|s| s.outline().cloned());
        let (rows, _) = card::pin_table(e, p, id);
        let bare = |name: &str| {
            let keep = |c: &char| c.is_alphanumeric() || "+-".contains(*c);
            name.chars().filter(keep).collect::<String>().to_uppercase()
        };
        let mut pins: Vec<(String, String)> =
            rows.iter().map(|r| (r.number.clone(), bare(&r.name))).collect();
        pins.sort();
        Facts {
            id: id.0.clone(),
            function: category.as_deref().and_then(|c| function(c, &words)),
            category,
            properties: reduced
                .into_iter()
                .map(|(name, r)| {
                    let conditions = claims
                        .iter()
                        .find(|c| c.id == r.chosen)
                        .map(|c| c.conditions.clone())
                        .unwrap_or_default();
                    let value = r.value;
                    (name, Stated { value, conditions })
                })
                .collect(),
            form: outline.as_ref().map(Outline::form),
            outline,
            pins: (!pins.is_empty()).then_some(pins),
        }
    }
}

impl PartFacts for Facts {
    fn id(&self) -> &str {
        &self.id
    }
    fn category(&self) -> Option<&str> {
        self.category.as_deref()
    }
    fn function(&self) -> Option<&str> {
        self.function.as_deref()
    }
    fn property(&self, id: &str) -> Option<Stated> {
        self.properties.get(id).cloned()
    }
    fn outline(&self) -> Option<&str> {
        self.form.as_deref()
    }
    fn dimensions(&self) -> Vec<(String, Value)> {
        let Some(o) = &self.outline else {
            return vec![];
        };
        let mm = |v: f64| Value::Quantity {
            value: v / 1000.0,
            unit: Unit::Metre,
        };
        let mut out = vec![
            ("body_x".to_owned(), mm(o.body.0)),
            ("body_y".to_owned(), mm(o.body.1)),
            ("lead_span".to_owned(), mm(o.lead_span)),
        ];
        out.extend(o.pitch.map(|p| ("pitch".to_owned(), mm(p))));
        out
    }
    fn pins(&self) -> Option<Vec<(String, String)>> {
        self.pins.clone()
    }
}

pub(crate) fn alternates(e: &Engine, part: &Id) -> Result<AlternatesView> {
    let p = &e.view();
    let id = e.resolve(part);
    let (policy, rel) = (e.policy(), e.reliability());
    let original = Facts::of(e, p, &id, &policy, &rel);
    let nothing = |why: &str| {
        Ok(AlternatesView {
            not_compared: Some(why.to_owned()),
            ..AlternatesView::default()
        })
    };
    let Some(category) = original.category.clone() else {
        return nothing("no source says what kind of part this is");
    };
    if original.function.is_none() {
        return nothing("the sources do not say precisely enough what this part does");
    }
    let page = e.indexed(&IndexQuery {
        category: Some(category),
        limit: COMPARED,
        ..IndexQuery::default()
    })?;
    let mut hits = BTreeMap::new();
    for hit in page.hits {
        let hit: crate::view::PartHit = serde_json::from_value(hit).map_err(err)?;
        hits.insert(hit.id.0.clone(), hit);
    }
    let others: Vec<Facts> = hits
        .values()
        .filter(|h| h.id != id)
        .map(|h| Facts::of(e, p, &h.id, &policy, &rel))
        .collect();
    let others: Vec<&dyn PartFacts> = others.iter().map(|f| f as &dyn PartFacts).collect();
    let found = zs_alternates::alternates(&original, &others, &Rule::all());
    let mut show = |list: Vec<zs_alternates::Alternate>| -> Vec<AlternateView> {
        list.into_iter()
            .filter_map(|a| {
                Some(AlternateView {
                    part: hits.remove(&a.part)?,
                    grade: a.grade,
                    differences: a.differences,
                })
            })
            .collect()
    };
    Ok(AlternatesView {
        alternates: show(found.alternates),
        rejected: show(found.rejected),
        compared: others.len(),
        of: page.total.saturating_sub(1),
        not_compared: None,
    })
}

impl Engine {
    /// Parts that can stand in for this one, each with every difference, best first.
    pub fn alternates(&self, part: &Id) -> Result<AlternatesView> {
        alternates(self, part)
    }

    /// The quality card of a part: what was checked, against what, with which numbers.
    pub fn quality_card(&self, part: &Id) -> zs_check::card::QualityCard {
        let id = self.resolve(part);
        self.card(&self.view(), &id, &self.reduced(&id, &Audience::Anyone))
    }
}

#[cfg(test)]
mod tests {
    use super::function;

    #[test]
    fn a_function_is_only_named_when_the_words_settle_it() {
        let f = |c: &str, d: &str| function(c, d);
        assert_eq!(f("Bipolar (BJT)", "NPN 40V 200mA").as_deref(), Some("npn"));
        assert_eq!(f("Bipolar (BJT)", "40V 200mA"), None);
        assert_eq!(f("MOSFETs", "P-Channel 30V").as_deref(), Some("pmos"));
        assert_eq!(f("DC-DC Converters", "Buck-Boost"), None);
        assert_eq!(f("DC-DC Converters", "step-down 3A").as_deref(), Some("buck"));
        assert_eq!(f("Resistor Networks & Arrays", "8x10k"), None);
        assert_eq!(f("Controlled Impedance", ""), None);
    }
}
