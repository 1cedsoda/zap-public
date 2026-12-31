//! Overlap (`docs/parts/05b-overlap.typ`): many sources say the same thing, some copy each other, some disagree.
//! [`compare`] says how two values relate; [`roots`] reduces claims to their independent origins;
//! [`Reliability`] scores routes against the gold set; [`reduce`] applies the [`Policy`] and returns the
//! current value with the reason and every open conflict. Nothing here deletes a claim.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zs_identity::{PackageName, Stated, resolve_name};
use zs_model::{Claim, Condition, Route, Value};
use zs_schema::{Matching, Nesting, Shape};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agreement {
    /// The same value within tolerance.
    Agree,
    /// One is a narrower statement of the other (a value inside a range, a subset).
    Refine,
    /// Different but not contradictory (overlapping ranges).
    Compatible,
    Conflict,
    /// Not comparable (different kinds or units).
    Incomparable,
}

fn close_within(tolerance: f64, a: f64, b: f64) -> bool {
    (a - b).abs() <= tolerance * a.abs().max(b.abs()).max(1e-15)
}

/// Two ranges of a [`Shape::Range`] property, end by end: a source that states other ends disagrees,
/// one that leaves an end out says less.
fn compare_ends(
    close: impl Fn(f64, f64) -> bool,
    a: (Option<f64>, Option<f64>),
    b: (Option<f64>, Option<f64>),
) -> Agreement {
    let end = |x: Option<f64>, y: Option<f64>| Some(close(x?, y?));
    let ends = [end(a.0, b.0), end(a.1, b.1)];
    if ends.contains(&Some(false)) {
        Agreement::Conflict
    } else if ends == [None, None] {
        Agreement::Compatible
    } else if a.0.is_some() == b.0.is_some() && a.1.is_some() == b.1.is_some() {
        Agreement::Agree
    } else {
        Agreement::Refine
    }
}

/// Text as compared: case, punctuation (ASCII and CJK such as `、`) and spacing do not count, so a copy
/// that only re-punctuated a list agrees with its source.
fn norm_text(s: &str) -> String {
    // Decimal points and signs carry meaning (`3.3`, `+5`); a full stop at a word's end does not.
    let spaced: String = s
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' || c == '+' {
                c
            } else {
                ' '
            }
        })
        .collect();
    spaced
        .split_whitespace()
        .map(|w| w.trim_matches('.'))
        .collect::<String>()
}

/// How `a` relates to `b` for property `property`, by its definition in `zs-schema` (package names compare
/// by their normalized key). Values under conditions compare through [`compare_claims`].
pub fn compare(property: &str, a: &Value, b: &Value) -> Agreement {
    use Value::*;
    let def = zs_schema::get(property);
    let matching = def.map_or(Matching::Value, |d| d.matching);
    if matching == Matching::Many {
        return if a == b {
            Agreement::Agree
        } else {
            Agreement::Compatible
        };
    }
    let tolerance = def.map_or(zs_schema::DEFAULT_TOLERANCE, |d| d.tolerance);
    let close = |a: f64, b: f64| close_within(tolerance, a, b);
    match (a, b) {
        (Quantity { value: x, unit: u }, Quantity { value: y, unit: v }) => {
            if u != v {
                Agreement::Incomparable
            } else if close(*x, *y) {
                Agreement::Agree
            } else {
                Agreement::Conflict
            }
        }
        (Quantity { value, unit }, Range { min, max, unit: ru })
        | (Range { min, max, unit: ru }, Quantity { value, unit }) => {
            if unit != ru {
                return Agreement::Incomparable;
            }
            let lo = min.unwrap_or(f64::MIN);
            let hi = max.unwrap_or(f64::MAX);
            if (lo..=hi).contains(value) || close(*value, lo) || close(*value, hi) {
                // A single maximum compared with a range's top is a statement of the same limit.
                if max.is_some_and(|m| close(m, *value)) || min.is_some_and(|m| close(m, *value)) {
                    Agreement::Agree
                } else {
                    Agreement::Refine
                }
            } else {
                Agreement::Conflict
            }
        }
        (
            Range {
                min: a0,
                max: a1,
                unit: u,
            },
            Range {
                min: b0,
                max: b1,
                unit: v,
            },
        ) => {
            if u != v {
                return Agreement::Incomparable;
            }
            if def.is_some_and(|d| d.shape == Shape::Range) {
                return compare_ends(close, (*a0, *a1), (*b0, *b1));
            }
            let (a0, a1) = (a0.unwrap_or(f64::MIN), a1.unwrap_or(f64::MAX));
            let (b0, b1) = (b0.unwrap_or(f64::MIN), b1.unwrap_or(f64::MAX));
            if close(a0, b0) && close(a1, b1) {
                Agreement::Agree
            } else if (a0 >= b0 && a1 <= b1) || (b0 >= a0 && b1 <= a1) {
                Agreement::Refine
            } else if a0 <= b1 && b0 <= a1 {
                Agreement::Compatible
            } else {
                Agreement::Conflict
            }
        }
        (Int { value: x }, Int { value: y }) => {
            if x == y {
                Agreement::Agree
            } else {
                Agreement::Conflict
            }
        }
        (Bool { value: x }, Bool { value: y }) => {
            if x == y {
                Agreement::Agree
            } else {
                Agreement::Conflict
            }
        }
        (Text { text: x }, Text { text: y }) => {
            if property.starts_with("package")
                && let Some(a) = same_package(x, y)
            {
                return a;
            }
            let same_name = match matching {
                Matching::Manufacturer => {
                    zs_identity::manufacturer_slug(x) == zs_identity::manufacturer_slug(y)
                }
                Matching::Mpn => zs_identity::mpn(x) == zs_identity::mpn(y),
                _ => false,
            };
            let (x, y) = (norm_text(x), norm_text(y));
            if same_name || x == y {
                Agreement::Agree
            } else if matching == Matching::Prose || x.contains(&y) || y.contains(&x) {
                Agreement::Compatible
            } else {
                Agreement::Conflict
            }
        }
        (Set { items }, other) | (other, Set { items }) => {
            if items
                .iter()
                .any(|i| compare(property, i, other) == Agreement::Agree)
            {
                Agreement::Refine
            } else {
                Agreement::Conflict
            }
        }
        _ => Agreement::Incomparable,
    }
}

/// Two package names by the outlines they can mean: a name that leaves the outline open does not contradict
/// one that states it. `None` when a side is no package name.
fn same_package(x: &str, y: &str) -> Option<Agreement> {
    let (a, b) = (
        resolve_name(x, &Stated::default()),
        resolve_name(y, &Stated::default()),
    );
    let same = match (a.chosen(), b.chosen()) {
        (Some(o), Some(u)) if o != u && a.compatible(&b) => return Some(Agreement::Compatible),
        (Some(o), Some(u)) => o == u,
        _ => {
            let same = PackageName::parse(x)?.name() == PackageName::parse(y)?.name();
            if !same && a.compatible(&b) {
                return Some(Agreement::Compatible);
            }
            same
        }
    };
    Some(if same {
        Agreement::Agree
    } else {
        Agreement::Conflict
    })
}

/// Whether two claims state a condition of the same name with different values.
fn other_conditions(a: &[Condition], b: &[Condition]) -> bool {
    a.iter().any(|x| {
        b.iter()
            .any(|y| x.name == y.name && compare("", &x.value, &y.value) != Agreement::Agree)
    })
}

/// Whether `inner` is the range of one grade and `family` the one a datasheet gives for all of them
/// ([`Nesting`] has the reason and why the reverse is a conflict).
fn grade_of_family(property: &str, inner: &Claim, family: &Claim) -> bool {
    let Some(def) = zs_schema::get(property).filter(|d| d.nesting == Nesting::GradeOfFamily) else {
        return false;
    };
    let (
        Value::Range {
            min: a0,
            max: a1,
            unit: u,
        },
        Value::Range {
            min: b0,
            max: b1,
            unit: v,
        },
    ) = (&inner.value, &family.value)
    else {
        return false;
    };
    let within = |a: Option<f64>, b: Option<f64>, inside: fn(f64, f64) -> bool| match (a, b) {
        (Some(a), Some(b)) => inside(a, b) || close_within(def.tolerance, a, b),
        _ => true,
    };
    u == v
        && inner.route == Route::Import
        && family.route == Route::Extract
        && zs_schema::covers_grades(&family.conditions)
        && within(*a0, *b0, |a, b| a >= b)
        && within(*a1, *b1, |a, b| a <= b)
}

/// How two claims relate as statements about `property`. Claims under different conditions are not
/// comparable (a dropout at 100 mA and one at 600 mA). A claim that leaves out a condition its definition
/// asks for can confirm another, but a difference between them proves nothing.
pub fn compare_claims(property: &str, a: &Claim, b: &Claim) -> Agreement {
    if other_conditions(&a.conditions, &b.conditions) {
        return Agreement::Incomparable;
    }
    let agreement = compare(property, &a.value, &b.value);
    let specified = zs_schema::get(property)
        .is_none_or(|d| d.specified_by(&a.conditions) && d.specified_by(&b.conditions));
    if agreement == Agreement::Conflict
        && (grade_of_family(property, a, b) || grade_of_family(property, b, a))
    {
        Agreement::Refine
    } else if agreement == Agreement::Conflict && !specified {
        Agreement::Compatible
    } else {
        agreement
    }
}

/// The independent origins behind a set of claims: a mirror and its upstream count once.
pub fn roots<'a>(claims: impl IntoIterator<Item = &'a Claim>) -> BTreeSet<String> {
    claims.into_iter().map(|c| c.root().to_owned()).collect()
}

/// Claims that state the same value from the same root: redundant copies, kept but counted once.
pub fn redundant<'a>(claims: &[&'a Claim]) -> Vec<(&'a Claim, &'a Claim)> {
    let mut out = Vec::new();
    for (i, a) in claims.iter().enumerate() {
        for b in &claims[i + 1..] {
            if a.root() == b.root()
                && a.source.connection != b.source.connection
                && compare_claims(&a.property, a, b) == Agreement::Agree
            {
                out.push((*a, *b));
            }
        }
    }
    out
}

/// Agreement counts per (connection, route, property) against the gold set (reviewed claims).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reliability {
    pub counts: BTreeMap<String, (u32, u32)>,
}

impl Reliability {
    pub fn key(c: &Claim) -> String {
        format!("{}/{:?}/{}", c.source.connection, c.route, c.property)
    }

    /// Score every non-review claim against the review claim of the same subject and property.
    pub fn measure<'a>(claims: impl IntoIterator<Item = &'a Claim>) -> Reliability {
        let mut by: BTreeMap<(String, String), Vec<&Claim>> = BTreeMap::new();
        for c in claims {
            by.entry((c.subject.0.clone(), c.property.clone()))
                .or_default()
                .push(c);
        }
        let mut r = Reliability::default();
        for list in by.values() {
            let own = |c: &&&Claim| c.route == Route::Review && c.upstream.is_none();
            let Some(gold) = list.iter().rev().find(own) else {
                continue;
            };
            for c in list.iter().filter(|c| c.route != Route::Review) {
                let e = r.counts.entry(Reliability::key(c)).or_insert((0, 0));
                e.1 += 1;
                if matches!(
                    compare_claims(&c.property, c, gold),
                    Agreement::Agree | Agreement::Refine
                ) {
                    e.0 += 1;
                }
            }
        }
        r
    }

    /// Laplace-smoothed agreement rate around a prior.
    pub fn score(&self, c: &Claim, prior: f32) -> f32 {
        let (ok, n) = self.counts.get(&Reliability::key(c)).copied().unwrap_or((0, 0));
        (ok as f32 + 2.0 * prior) / (n as f32 + 2.0)
    }
}

/// What an installation decides about its sources. The preference among routes belongs to the property and
/// stands in its definition (`zs-schema`); ties go to reliability, then to confidence, then to the newest
/// claim.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Policy {
    /// Prior trust per connection.
    pub trust: BTreeMap<String, f32>,
}

impl Default for Policy {
    fn default() -> Policy {
        let mut trust = BTreeMap::new();
        for (c, t) in [
            ("jlcpcb", 0.7),
            ("kicad", 0.85),
            ("librepcb", 0.85),
            ("jlcparts", 0.6),
            ("zapsourcing", 0.8),
        ] {
            trust.insert(c.to_owned(), t);
        }
        Policy { trust }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// One claim.
    Single,
    /// Several claims, all agree or refine.
    Agreed,
    /// Conflicting claims; the policy chose, and the conflict stays open for review.
    Open,
    /// A review claim decided it.
    Resolved,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reduced {
    pub property: String,
    pub value: Value,
    pub chosen: u64,
    pub status: Status,
    pub why: String,
    /// Pairs of claim ids that conflict.
    pub conflicts: Vec<(u64, u64)>,
    /// Independent roots that agree with the chosen value.
    pub confirmations: Vec<String>,
}

/// Reduce the claims about one property of one subject.
pub fn reduce(property: &str, claims: &[&Claim], policy: &Policy, rel: &Reliability) -> Option<Reduced> {
    if claims.is_empty() {
        return None;
    }
    let def = zs_schema::get(property);
    let order = def.map_or(zs_schema::DEFAULT_ORDER, |d| d.order);
    let rank = |r: Route| order.iter().position(|o| *o == r).unwrap_or(order.len());
    let mut sorted: Vec<&&Claim> = claims.iter().collect();
    let newest = def.is_some_and(|d| d.newest_wins);
    sorted.sort_by(|a, b| {
        if newest {
            return b.recorded.cmp(&a.recorded).then(b.id.cmp(&a.id));
        }
        let ra = rank(a.route);
        let rb = rank(b.route);
        let ta = rel.score(a, *policy.trust.get(&a.source.connection).unwrap_or(&0.5));
        let tb = rel.score(b, *policy.trust.get(&b.source.connection).unwrap_or(&0.5));
        // Of two reviews the one made here; one that came with a mirror names its installation.
        let foreign = |c: &Claim| c.route == Route::Review && c.upstream.is_some();
        ra.cmp(&rb)
            .then(foreign(a).cmp(&foreign(b)))
            .then(tb.partial_cmp(&ta).unwrap_or(std::cmp::Ordering::Equal))
            .then(
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(b.recorded.cmp(&a.recorded))
            .then(b.id.cmp(&a.id))
    });
    // The grade's own range says more about the part than the family's, whatever its route.
    let chosen = sorted
        .iter()
        .find(|c| {
            compare(property, &c.value, &sorted[0].value) == Agreement::Conflict
                && grade_of_family(property, c, sorted[0])
        })
        .unwrap_or(&sorted[0]);
    let mut conflicts = Vec::new();
    for (i, a) in claims.iter().enumerate() {
        for b in &claims[i + 1..] {
            if !newest && compare_claims(property, a, b) == Agreement::Conflict {
                conflicts.push((a.id, b.id));
            }
        }
    }
    let agreeing: Vec<&Claim> = claims
        .iter()
        .copied()
        .filter(|c| {
            matches!(
                compare_claims(property, c, chosen),
                Agreement::Agree | Agreement::Refine
            )
        })
        .collect();
    let confirmations: Vec<String> = roots(agreeing).into_iter().collect();
    // A reviewer settles what sources disagree about, not what another installation's reviewer says.
    let reviewers_disagree = chosen.route == Route::Review
        && claims.iter().any(|c| {
            c.route == Route::Review
                && c.root() != chosen.root()
                && compare_claims(property, c, chosen) == Agreement::Conflict
        });
    let status = if reviewers_disagree {
        Status::Open
    } else if chosen.route == Route::Review {
        Status::Resolved
    } else if claims.len() == 1 {
        Status::Single
    } else if conflicts.is_empty() || newest {
        Status::Agreed
    } else {
        Status::Open
    };
    let why = if newest {
        "newest value wins for this property".to_owned()
    } else {
        format!(
            "route {:?} ranks {} for {property}; {} independent root(s) agree",
            chosen.route,
            rank(chosen.route) + 1,
            confirmations.len()
        )
    };
    Some(Reduced {
        property: property.to_owned(),
        value: chosen.value.clone(),
        chosen: chosen.id,
        status,
        why,
        conflicts,
        confirmations,
    })
}

/// Reduce every property of a subject. `package` is reduced over every [`PACKAGE_PROPERTIES`] claim, so
/// a distributor's `package_text` competes with an extracted `package` instead of passing it by.
pub fn reduce_all(claims: &[&Claim], policy: &Policy, rel: &Reliability) -> BTreeMap<String, Reduced> {
    let mut by: BTreeMap<&str, Vec<&Claim>> = BTreeMap::new();
    for c in claims {
        by.entry(c.property.as_str()).or_default().push(c);
    }
    let mut out: BTreeMap<String, Reduced> = by
        .into_iter()
        .filter_map(|(p, cs)| reduce(p, &cs, policy, rel).map(|r| (p.to_owned(), r)))
        .collect();
    if out.contains_key("package")
        && let Some(r) = reduce_package(claims, policy, rel)
    {
        out.insert("package".to_owned(), r);
    }
    out
}

/// Properties that name the package of a part: the canonical statement and a distributor's text.
pub const PACKAGE_PROPERTIES: [&str; 2] = ["package", "package_text"];

/// The package of a subject from all its [`PACKAGE_PROPERTIES`] claims, under the `package` policy.
pub fn reduce_package(claims: &[&Claim], policy: &Policy, rel: &Reliability) -> Option<Reduced> {
    let named: Vec<&Claim> = claims
        .iter()
        .copied()
        .filter(|c| PACKAGE_PROPERTIES.contains(&c.property.as_str()))
        .collect();
    reduce("package", &named, policy, rel)
}

#[cfg(test)]
mod tests;
