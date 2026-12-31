//! A number is never bare: it is one entry of a statement with separate axes. Who promises it ([`Basis`]), where it
//! stands ([`Position`]), what it belongs to (the subject: a node or a pair of its roles) and under which conditions
//! are four questions. zs-schema packs quantity and basis into one id and the position into the form of the value;
//! [`split`] and [`join`] go between the two.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zs_model::{Unit, Value};
use zs_schema::{PropertyDef, Shape};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    AbsMax,
    Recommended,
    Guaranteed,
    Typical,
    /// What the part is sold as.
    Nominal,
    /// A drawing or a construction fixes it; nobody tests it.
    ByDesign,
    /// We computed it.
    Derived,
}

impl Basis {
    pub fn parse(s: &str) -> Option<Basis> {
        Some(match s {
            "abs_max" => Basis::AbsMax,
            "recommended" => Basis::Recommended,
            "guaranteed" => Basis::Guaranteed,
            "typical" => Basis::Typical,
            "nominal" => Basis::Nominal,
            "by_design" => Basis::ByDesign,
            "derived" => Basis::Derived,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Basis::AbsMax => "abs_max",
            Basis::Recommended => "recommended",
            Basis::Guaranteed => "guaranteed",
            Basis::Typical => "typical",
            Basis::Nominal => "nominal",
            Basis::ByDesign => "by_design",
            Basis::Derived => "derived",
        }
    }
}

impl From<zs_schema::Basis> for Basis {
    fn from(b: zs_schema::Basis) -> Basis {
        match b {
            zs_schema::Basis::AbsMax => Basis::AbsMax,
            zs_schema::Basis::Recommended => Basis::Recommended,
            zs_schema::Basis::Guaranteed => Basis::Guaranteed,
            zs_schema::Basis::Typical => Basis::Typical,
            zs_schema::Basis::Nominal => Basis::Nominal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    Min,
    Typ,
    Nominal,
    Max,
    Step,
    /// A column headed "Value": the source does not say.
    Unspecified,
}

/// How far a value may lie from the nominal one: `±1 %` is relative, `±0.05 mm` is not.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tolerance {
    pub plus: f64,
    pub minus: f64,
    #[serde(default)]
    pub relative: bool,
}

/// What can be ordered of a series: no limit of any one part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub min: f64,
    pub max: f64,
    pub series: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Numbers {
    /// A position that is not here is unknown, not zero and not unlimited.
    pub at: BTreeMap<Position, f64>,
    pub tolerance: Option<Tolerance>,
    pub span: Option<Span>,
    pub allowed: Vec<f64>,
}

impl Numbers {
    pub fn one(position: Position, value: f64) -> Numbers {
        Numbers {
            at: BTreeMap::from([(position, value)]),
            ..Numbers::default()
        }
    }

    pub fn get(&self, p: Position) -> Option<f64> {
        self.at.get(&p).copied()
    }

    /// `min <= typ <= max`. A sheet of a P-channel part prints `min -1, typ -1.6, max -2.4`: there the positions
    /// go by magnitude, which is accepted when no value is positive.
    pub fn ordered(&self) -> bool {
        let row = |of: &dyn Fn(f64) -> f64| {
            [Position::Typ, Position::Nominal].iter().all(|mid| {
                let v: Vec<f64> = [Position::Min, *mid, Position::Max]
                    .iter()
                    .filter_map(|p| self.get(*p).map(of))
                    .collect();
                v.windows(2).all(|w| w[0] <= w[1])
            })
        };
        row(&|x| x) || (self.at.values().all(|x| *x <= 0.0) && row(&f64::abs))
    }

    /// Whether two statements on one subject, quantity and basis contradict each other. Only positions both state
    /// are compared.
    pub fn disagrees(&self, other: &Numbers, tolerance: f64) -> bool {
        self.at.iter().any(|(p, a)| {
            other.get(*p).is_some_and(|b| {
                let scale = a.abs().max(b.abs());
                (a - b).abs() > scale * tolerance
            })
        })
    }
}

/// A registry id taken apart.
#[derive(Clone, Debug, PartialEq)]
pub struct Axes {
    pub quantity: &'static str,
    pub basis: Basis,
    pub numbers: Numbers,
    pub unit: Unit,
}

/// The axes of a value under a registered property; `None` for properties that are not measurements.
pub fn split(def: &PropertyDef, value: &Value) -> Option<Axes> {
    let basis: Basis = def.basis?.into();
    let unit = def.unit?;
    let numbers = match def.fit(value)? {
        Value::Quantity { value: x, .. } => Numbers::one(
            match (def.shape, basis) {
                (Shape::UpperLimit, _) => Position::Max,
                (Shape::LowerLimit, _) => Position::Min,
                (_, Basis::Nominal) => Position::Nominal,
                (_, Basis::Typical) => Position::Typ,
                _ => Position::Unspecified,
            },
            x,
        ),
        Value::Range { min, max, .. } => Numbers {
            at: [(Position::Min, min), (Position::Max, max)]
                .into_iter()
                .filter_map(|(p, v)| v.map(|v| (p, v)))
                .collect(),
            ..Numbers::default()
        },
        _ => return None,
    };
    Some(Axes {
        quantity: def.quantity,
        basis,
        numbers,
        unit,
    })
}

/// The ids and values zs-schema has for a statement, and what it cannot say.
pub fn join(quantity: &str, basis: Basis, numbers: &Numbers) -> (Vec<(&'static str, Value)>, Vec<String>) {
    let id = format!("{quantity}.{}", basis.name());
    let mut lost = Vec::new();
    if numbers.tolerance.is_some() {
        lost.push("tolerance".to_owned());
    }
    if numbers.span.is_some() {
        lost.push("span".to_owned());
    }
    if !numbers.allowed.is_empty() {
        lost.push("allowed values".to_owned());
    }
    let Some(def) = zs_schema::get(&id) else {
        lost.push(format!("no property {id}"));
        return (Vec::new(), lost);
    };
    let Some(unit) = def.unit else {
        lost.push(format!("{id} is not a measurement"));
        return (Vec::new(), lost);
    };
    let (value, used): (Option<Value>, &[Position]) = match def.shape {
        Shape::UpperLimit => (
            numbers.get(Position::Max).map(|x| Value::qty(x, unit)),
            &[Position::Max],
        ),
        Shape::LowerLimit => (
            numbers.get(Position::Min).map(|x| Value::qty(x, unit)),
            &[Position::Min],
        ),
        Shape::Scalar | Shape::Range => {
            let single = [Position::Nominal, Position::Typ, Position::Unspecified]
                .iter()
                .find(|p| numbers.get(**p).is_some());
            let (min, max) = (numbers.get(Position::Min), numbers.get(Position::Max));
            match single {
                Some(p) if def.shape == Shape::Scalar => (
                    numbers.get(*p).map(|x| Value::qty(x, unit)),
                    std::slice::from_ref(p),
                ),
                _ if min.is_some() || max.is_some() => (
                    Some(Value::Range { min, max, unit }),
                    &[Position::Min, Position::Max],
                ),
                _ => (None, &[]),
            }
        }
        _ => (None, &[]),
    };
    for p in numbers.at.keys().filter(|p| !used.contains(p)) {
        lost.push(format!("{p:?} of {id}").to_lowercase());
    }
    (value.map(|v| (def.id, v)).into_iter().collect(), lost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_measured_property_goes_onto_the_axes_and_back() {
        let mut seen = 0;
        for def in zs_schema::REGISTRY {
            let (Some(_), Some(unit)) = (def.basis, def.unit) else {
                continue;
            };
            let range = |min, max| Value::Range { min, max, unit };
            let samples = match def.shape {
                Shape::UpperLimit | Shape::LowerLimit => vec![Value::qty(3.0, unit)],
                Shape::Scalar => vec![Value::qty(3.0, unit), range(Some(2.0), Some(4.0))],
                _ => vec![
                    range(Some(2.0), Some(4.0)),
                    range(None, Some(4.0)),
                    range(Some(2.0), None),
                ],
            };
            for v in samples {
                let a = split(def, &v).unwrap_or_else(|| panic!("{} has no axes", def.id));
                let (back, lost) = join(a.quantity, a.basis, &a.numbers);
                assert_eq!(back, vec![(def.id, v)], "{}", def.id);
                assert!(lost.is_empty(), "{}: {lost:?}", def.id);
            }
            seen += 1;
        }
        assert!(seen >= 48, "{seen}");
    }

    #[test]
    fn positions_are_ordered_also_for_a_p_channel_part() {
        let n = |v: &[(Position, f64)]| Numbers {
            at: v.iter().copied().collect(),
            ..Numbers::default()
        };
        use Position::*;
        assert!(n(&[(Min, 1.0), (Typ, 1.6), (Max, 2.4)]).ordered());
        assert!(n(&[(Min, -1.0), (Typ, -1.6), (Max, -2.4)]).ordered());
        assert!(n(&[(Min, -40.0), (Max, 85.0)]).ordered());
        assert!(!n(&[(Min, 2.0), (Max, 1.0)]).ordered());
        assert!(!n(&[(Min, 1.0), (Nominal, 3.0), (Max, 2.0)]).ordered());
    }

    #[test]
    fn what_the_packed_ids_cannot_hold_is_named() {
        let mut n = Numbers::one(Position::Typ, 0.25);
        n.at.insert(Position::Max, 0.4);
        let (v, lost) = join("dropout_voltage", Basis::Typical, &n);
        assert_eq!(v.len(), 1);
        assert_eq!(lost, ["max of dropout_voltage.typical"]);
    }
}
