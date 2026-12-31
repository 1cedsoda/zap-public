//! Which parts can stand in for another. An alternate has the same category and function and is nowhere
//! electrically worse; every difference is listed, and what is not known is listed as unknown instead of
//! being taken as equal. What "better" means follows from the property's definition ([`Rule::of`]). Parts
//! come in through [`PartFacts`], so this does not depend on how they are stored.

use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use zs_model::{Condition, Value};
use zs_schema::{Basis, PropertyDef, REGISTRY, Shape};

/// A value with the conditions it holds under.
#[derive(Clone, Debug, PartialEq)]
pub struct Stated {
    pub value: Value,
    pub conditions: Vec<Condition>,
}

pub trait PartFacts {
    fn id(&self) -> &str;
    fn category(&self) -> Option<&str>;
    /// What it does within its category (`ldo`, `buck`, `npn`).
    fn function(&self) -> Option<&str>;
    fn property(&self, id: &str) -> Option<Stated>;
    /// The canonical form of the outline: equal text means the same land pattern.
    fn outline(&self) -> Option<&str>;
    /// Named dimensions, to say in what two outlines differ.
    fn dimensions(&self) -> Vec<(String, Value)>;
    /// Terminal and what is on it. The same outline with another pinout does not fit the board.
    fn pins(&self) -> Option<Vec<(String, String)>>;
}

/// What "at least as good" means for a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Output current, voltage rating.
    HigherIsBetter,
    /// Dropout, on-resistance.
    LowerIsBetter,
    /// Output voltage, resistance.
    Equal,
    /// Supply and temperature ranges: the candidate's range contains the original's.
    Covers,
    /// Tolerance: the candidate's range lies inside the original's.
    Within,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub property: String,
    pub direction: Direction,
    /// Relative: 0.02 accepts two percent on the wrong side.
    pub tolerance: f64,
    /// Without these conditions, or under different ones, two values are not comparable.
    pub conditions: Vec<String>,
}

impl Rule {
    /// `None` for what is no electrical property (names, documents, stock).
    pub fn of(def: &PropertyDef) -> Option<Rule> {
        let direction = match (def.quantity, def.basis, def.shape) {
            // A rating is written as a nominal value but works as a limit.
            (
                "rated_voltage" | "rated_current" | "saturation_current" | "contact_current"
                | "contact_voltage",
                ..,
            ) => Direction::HigherIsBetter,
            // What a circuit is designed around, not a merit.
            ("wavelength" | "viewing_angle" | "melting_integral" | "gain" | "sensitivity", ..) => {
                Direction::Equal
            }
            ("luminous_intensity" | "luminous_flux" | "signal_to_noise_ratio", ..) => {
                Direction::HigherIsBetter
            }
            // A protection diode with a higher standoff also clamps higher.
            ("standoff_voltage", ..) => Direction::Equal,
            // The inductor was chosen for it.
            ("switching_frequency", ..) => Direction::Equal,
            ("temperature_coefficient", ..) => Direction::Equal,
            (_, Some(Basis::AbsMax | Basis::Recommended), Shape::UpperLimit) => Direction::HigherIsBetter,
            (_, Some(Basis::AbsMax | Basis::Recommended), Shape::Range) => Direction::Covers,
            // A guaranteed maximum bounds something unwanted: a resistance, a leakage, a drop.
            (_, Some(Basis::Guaranteed), Shape::UpperLimit) => Direction::LowerIsBetter,
            (_, Some(Basis::Guaranteed), Shape::LowerLimit) => Direction::HigherIsBetter,
            (_, Some(Basis::Guaranteed | Basis::Nominal), Shape::Range) => Direction::Within,
            (_, Some(Basis::Nominal), Shape::Scalar) => Direction::Equal,
            // The other registered typical values are losses: a drop, a capacitance, a thermal resistance.
            (_, Some(Basis::Typical), Shape::Scalar) => Direction::LowerIsBetter,
            _ => return None,
        };
        Some(Rule {
            property: def.id.to_owned(),
            direction,
            tolerance: def.tolerance,
            conditions: def.conditions.iter().map(|c| (*c).to_owned()).collect(),
        })
    }

    /// A rule for every electrical property of the registry.
    pub fn all() -> Vec<Rule> {
        REGISTRY.iter().filter_map(Rule::of).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Better,
    Worse,
    /// Differs in a way that has no better or worse (a dimension, a pin).
    Different,
    /// One side does not state it.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    /// A property id, `outline`, `outline.<dimension>` or `pin <terminal>`.
    pub subject: String,
    pub original: Option<Value>,
    pub candidate: Option<Value>,
    pub verdict: Verdict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    /// Same outline and pinout, every checked property known and at least as good.
    DropIn,
    /// Nothing speaks against it, but something is not known.
    Unproven,
    /// Electrically fine, needs another footprint or another routing.
    BoardChange,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alternate {
    pub part: String,
    pub grade: Grade,
    pub differences: Vec<Difference>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alternates {
    /// Best first.
    pub alternates: Vec<Alternate>,
    /// Same category and function, but worse in at least one property, with all differences.
    pub rejected: Vec<Alternate>,
}

pub fn alternates(original: &dyn PartFacts, parts: &[&dyn PartFacts], rules: &[Rule]) -> Alternates {
    let mut out = Alternates {
        alternates: vec![],
        rejected: vec![],
    };
    // Without both there is no telling what the part is for, and every guess would look like advice.
    let (Some(category), Some(function)) = (original.category(), original.function()) else {
        return out;
    };
    for p in parts {
        if p.id() == original.id() || p.category() != Some(category) || p.function() != Some(function) {
            continue;
        }
        let a = compare(original, *p, rules);
        if a.differences.iter().any(|d| d.verdict == Verdict::Worse) {
            out.rejected.push(a);
        } else {
            out.alternates.push(a);
        }
    }
    let count = |a: &Alternate, v: Verdict| a.differences.iter().filter(|d| d.verdict == v).count();
    for list in [&mut out.alternates, &mut out.rejected] {
        list.sort_by_cached_key(|a| {
            (
                a.grade,
                count(a, Verdict::Worse),
                count(a, Verdict::Unknown),
                count(a, Verdict::Different),
                Reverse(count(a, Verdict::Better)),
                a.part.clone(),
            )
        });
    }
    out
}

fn compare(original: &dyn PartFacts, candidate: &dyn PartFacts, rules: &[Rule]) -> Alternate {
    let mut differences: Vec<Difference> = rules
        .iter()
        .filter_map(|r| property(r, original, candidate))
        .collect();
    let board = [outline(original, candidate), pins(original, candidate)].concat();
    let changes_board = board.iter().any(|d| d.verdict == Verdict::Different);
    differences.extend(board);
    let unknown = differences.iter().any(|d| d.verdict == Verdict::Unknown);
    Alternate {
        part: candidate.id().to_owned(),
        grade: match (changes_board, unknown) {
            (true, _) => Grade::BoardChange,
            (false, true) => Grade::Unproven,
            (false, false) => Grade::DropIn,
        },
        differences,
    }
}

fn property(rule: &Rule, original: &dyn PartFacts, candidate: &dyn PartFacts) -> Option<Difference> {
    let a = original.property(&rule.property);
    let b = candidate.property(&rule.property);
    let verdict = match (&a, &b) {
        // A property the original does not state was never a requirement.
        (None, _) => return None,
        (Some(_), None) => Verdict::Unknown,
        (Some(a), Some(b)) => match judge(rule, &a.value, &b.value)? {
            _ if !comparable(rule, a, b) => Verdict::Unknown,
            v => v,
        },
    };
    Some(Difference {
        subject: rule.property.clone(),
        original: a.map(|s| s.value),
        candidate: b.map(|s| s.value),
        verdict,
    })
}

/// Both state every condition the rule needs, and no condition is stated with two values.
fn comparable(rule: &Rule, a: &Stated, b: &Stated) -> bool {
    let at = |s: &Stated, name: &str| {
        let c = s.conditions.iter().find(|c| c.name == name)?;
        Some(c.value.clone())
    };
    rule.conditions
        .iter()
        .all(|n| at(a, n).is_some() && at(b, n).is_some())
        && a.conditions
            .iter()
            .all(|c| at(b, &c.name).is_none_or(|v| v == c.value))
}
/// Lower and upper end; an open end is infinite.
fn ends(v: &Value) -> Option<(f64, f64)> {
    match v {
        Value::Range { min, max, .. } => {
            Some((min.unwrap_or(f64::NEG_INFINITY), max.unwrap_or(f64::INFINITY)))
        }
        v => v.as_f64().map(|x| (x, x)),
    }
}

fn unit(v: &Value) -> Option<zs_model::Unit> {
    match v {
        Value::Quantity { unit, .. } | Value::Range { unit, .. } => Some(*unit),
        _ => None,
    }
}

/// `None` when there is no difference to list.
fn judge(rule: &Rule, a: &Value, b: &Value) -> Option<Verdict> {
    if a == b {
        return None;
    }
    let (Some(x), Some(y)) = (ends(a), ends(b)) else {
        // Text and flags: only equality means anything, whatever the direction.
        return Some(match (ends(a), ends(b)) {
            (None, None) => Verdict::Worse,
            _ => Verdict::Unknown,
        });
    };
    if unit(a) != unit(b) {
        return Some(Verdict::Unknown);
    }
    let same = |p: f64, q: f64| p == q || (p - q).abs() <= rule.tolerance * p.abs().max(q.abs());
    if same(x.0, y.0) && same(x.1, y.1) {
        return None;
    }
    let good = match rule.direction {
        Direction::Equal => false,
        // A guaranteed value given as a range counts with its bad end.
        Direction::HigherIsBetter => y.0 > x.0 || same(x.0, y.0),
        Direction::LowerIsBetter => y.1 < x.1 || same(x.1, y.1),
        Direction::Within => (y.0 > x.0 || same(x.0, y.0)) && (y.1 < x.1 || same(x.1, y.1)),
        Direction::Covers => (y.0 < x.0 || same(x.0, y.0)) && (y.1 > x.1 || same(x.1, y.1)),
    };
    Some(if good { Verdict::Better } else { Verdict::Worse })
}

fn outline(original: &dyn PartFacts, candidate: &dyn PartFacts) -> Vec<Difference> {
    let (a, b) = (original.outline(), candidate.outline());
    if a.is_some() && a == b {
        return vec![];
    }
    let verdict = if a.is_none() || b.is_none() {
        Verdict::Unknown
    } else {
        Verdict::Different
    };
    let mut out = vec![Difference {
        subject: "outline".into(),
        original: a.map(Value::text),
        candidate: b.map(Value::text),
        verdict,
    }];
    if verdict == Verdict::Different {
        let theirs = candidate.dimensions();
        for (name, mine) in original.dimensions() {
            let other = theirs.iter().find(|(n, _)| *n == name).map(|(_, v)| v);
            if other != Some(&mine) {
                out.push(Difference {
                    subject: format!("outline.{name}"),
                    original: Some(mine),
                    candidate: other.cloned(),
                    verdict: if other.is_some() {
                        Verdict::Different
                    } else {
                        Verdict::Unknown
                    },
                });
            }
        }
    }
    out
}

fn pins(original: &dyn PartFacts, candidate: &dyn PartFacts) -> Vec<Difference> {
    let (Some(a), Some(b)) = (original.pins(), candidate.pins()) else {
        return vec![Difference {
            subject: "pins".into(),
            original: None,
            candidate: None,
            verdict: Verdict::Unknown,
        }];
    };
    let on = |pins: &[(String, String)], t: &str| pins.iter().find(|(n, _)| n == t).map(|(_, f)| f.clone());
    let mut terminals: Vec<&String> = a.iter().chain(&b).map(|(t, _)| t).collect();
    terminals.sort();
    terminals.dedup();
    terminals
        .into_iter()
        .filter_map(|t| {
            let (x, y) = (on(&a, t), on(&b, t));
            (x != y).then(|| Difference {
                subject: format!("pin {t}"),
                original: x.map(Value::text),
                candidate: y.map(Value::text),
                verdict: Verdict::Different,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
