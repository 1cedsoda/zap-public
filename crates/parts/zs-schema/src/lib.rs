//! Properties have a definition (`docs/parts/17-model-v2.typ`, "Properties have a definition"). A claim's
//! `property` is the id of a [`PropertyDef`] or a source's free attribute (`attr.<connection>.<raw>`),
//! nothing else. The definition says what a value means (its [`Basis`]), what form it has ([`Shape`]) and
//! when two values may be compared; [`Source`] maps a source's fields onto definitions.

mod migrate;
mod quantity;
mod registry;
mod source;

pub use migrate::{migrate_claim, migrate_property};
pub use quantity::{Kind, QUANTITIES, Quantity, quantity};
pub use registry::{DEFAULT_ORDER, REGISTRY};
pub use source::{
    DIGIKEY, ELEMENT14, Field, JLCPARTS, JLCPCB, KICAD, LIBREPCB, MOUSER, Mapped, SOURCES, Source, To, slug,
    source,
};

use std::collections::HashMap;
use std::sync::OnceLock;
use zs_model::{Condition, Route, Unit, Value};

/// Relative tolerance for values without a definition of their own (free attributes).
pub const DEFAULT_TOLERANCE: f64 = 0.02;

/// What kind of statement a value is. The same quantity under two bases is two properties: an operating
/// range never contradicts an absolute maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Basis {
    /// Beyond it the part may be damaged.
    AbsMax,
    /// Within it the part works as specified.
    Recommended,
    /// A limit the manufacturer tests or guarantees.
    Guaranteed,
    Typical,
    /// The value the part is sold as.
    Nominal,
}

impl Basis {
    pub fn suffix(self) -> &'static str {
        match self {
            Basis::AbsMax => "abs_max",
            Basis::Recommended => "recommended",
            Basis::Guaranteed => "guaranteed",
            Basis::Typical => "typical",
            Basis::Nominal => "nominal",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// One number the quantity must not exceed.
    UpperLimit,
    /// One number the quantity must not fall below.
    LowerLimit,
    /// Two ends, of which a source may state only one.
    Range,
    /// One number, or the band it lies in.
    Scalar,
    Text,
    Int,
    Json,
}

/// What "the same value" means where the shape alone does not say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Matching {
    /// By shape and tolerance.
    Value,
    /// Package names, by the package they name.
    Package,
    /// Manufacturer names, by their normalized form.
    Manufacturer,
    /// Part numbers, by their normalized form.
    Mpn,
    /// Free wording: two sources word it differently without contradicting each other.
    Prose,
    /// Many-valued: each claim adds a value (relations, locators, URLs).
    Many,
}

/// What a range inside another one of the same property means.
///
/// An outer range promises what the inner one excludes, so by default the two disagree. A datasheet of a
/// family is the exception: its range covers grades that each have a narrower one, and a distributor sells
/// one grade. That holds only in this direction. A distributor's range that reaches beyond the datasheet's
/// promises more than the manufacturer does, and a datasheet that states one range for the part leaves no
/// room for a narrower one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Nesting {
    Conflict,
    /// An imported range inside an extracted one that [`covers_grades`] refines it.
    GradeOfFamily,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropertyDef {
    /// `<quantity>.<basis>`, or a plain id for non-electrical facts.
    pub id: &'static str,
    pub quantity: &'static str,
    pub basis: Option<Basis>,
    pub shape: Shape,
    pub unit: Option<Unit>,
    /// Relative.
    pub tolerance: f64,
    /// Conditions without which two values cannot contradict each other (names in [`condition_unit`]).
    pub conditions: &'static [&'static str],
    /// Routes in order of preference.
    pub order: &'static [Route],
    /// The newest value wins regardless of route (stock, prices).
    pub newest_wins: bool,
    pub matching: Matching,
    /// The least value the quantity can have on this basis.
    pub floor: Option<f64>,
    pub nesting: Nesting,
}

impl PropertyDef {
    /// The value in this property's shape, or `None` if it is not one: another unit, a text where a
    /// quantity belongs, a single number where the source has to say which end of a range it is.
    /// Limits are magnitudes: a PNP's -45 V in one source is the 45 V of another.
    pub fn fit(&self, value: &Value) -> Option<Value> {
        let unit_ok = |u: &Unit| self.unit == Some(*u);
        match (self.shape, value) {
            (Shape::UpperLimit | Shape::LowerLimit, Value::Quantity { value: x, unit }) if unit_ok(unit) => {
                Some(Value::qty(x.abs(), *unit))
            }
            (Shape::Scalar, Value::Quantity { unit, .. }) if unit_ok(unit) => Some(value.clone()),
            (
                Shape::UpperLimit,
                Value::Range {
                    max: Some(x), unit, ..
                },
            )
            | (
                Shape::LowerLimit,
                Value::Range {
                    min: Some(x), unit, ..
                },
            ) if unit_ok(unit) => Some(Value::qty(*x, *unit)),
            (Shape::Range | Shape::Scalar, Value::Range { min, max, unit }) if unit_ok(unit) => {
                let ordered = match (min, max) {
                    (Some(a), Some(b)) => a <= b,
                    (None, None) => false,
                    _ => true,
                };
                let above = self.floor.is_none_or(|f| min.is_none_or(|a| a >= f));
                (ordered && above).then(|| value.clone())
            }
            (Shape::Text, Value::Text { .. })
            | (Shape::Int, Value::Int { .. })
            | (Shape::Json, Value::Json { .. }) => Some(value.clone()),
            _ => None,
        }
    }

    /// [`PropertyDef::fit`] for a source whose single number is the upper end of the range.
    pub fn fit_upper_end(&self, value: &Value) -> Option<Value> {
        match value {
            Value::Quantity { value: x, unit } if self.shape == Shape::Range && self.unit == Some(*unit) => {
                Some(Value::Range {
                    min: None,
                    max: Some(*x),
                    unit: *unit,
                })
            }
            _ => self.fit(value),
        }
    }

    /// Conditions a source names only by their unit (`current`) under the name this property gives them
    /// (`load_current`).
    pub fn name_conditions(&self, conditions: Vec<Condition>) -> Vec<Condition> {
        conditions
            .into_iter()
            .map(|mut c| {
                if let Value::Quantity { unit, .. } = &c.value
                    && GENERIC_CONDITIONS.contains(&c.name.as_str())
                    && let Some(name) = self.conditions.iter().find(|n| condition_unit(n) == Some(*unit))
                {
                    c.name = (*name).to_owned();
                }
                c
            })
            .collect()
    }

    /// Whether the conditions name everything the definition asks for.
    pub fn specified_by(&self, conditions: &[Condition]) -> bool {
        self.conditions
            .iter()
            .all(|n| conditions.iter().any(|c| c.name == *n))
    }
}

/// Condition names the value parsers derive from a unit alone.
const GENERIC_CONDITIONS: [&str; 2] = ["current", "voltage"];

const GRADES: &str = "grades";

/// The condition an extractor adds to a value whose datasheet states it once per grade without naming the
/// part.
pub fn several_grades() -> Condition {
    Condition {
        name: GRADES.into(),
        value: Value::text("several"),
    }
}

pub fn covers_grades(conditions: &[Condition]) -> bool {
    conditions.iter().any(|c| c.name == GRADES)
}
/// The unit of a condition a definition can ask for.
pub fn condition_unit(name: &str) -> Option<Unit> {
    Some(match name {
        "load_current" | "forward_current" | "pulse_current" | "zener_current" | "collector_current"
        | "drain_current" | "on_state_current" => Unit::Ampere,
        "reverse_voltage" | "gate_source_voltage" | "drain_source_voltage" | "voltage" => Unit::Volt,
        "frequency" => Unit::Hertz,
        "distance" => Unit::Metre,
        _ => return None,
    })
}

/// The definition of a registered property.
pub fn get(id: &str) -> Option<&'static PropertyDef> {
    static BY_ID: OnceLock<HashMap<&'static str, &'static PropertyDef>> = OnceLock::new();
    BY_ID
        .get_or_init(|| REGISTRY.iter().map(|d| (d.id, d)).collect())
        .get(id)
        .copied()
}

/// The id of a source's free attribute.
pub fn free(connection: &str, raw: &str) -> String {
    format!("attr.{connection}.{}", slug(raw))
}

/// The connection and raw name of a free attribute's id.
pub fn parse_free(id: &str) -> Option<(&str, &str)> {
    let (connection, raw) = id.strip_prefix("attr.")?.split_once('.')?;
    (!connection.is_empty() && !raw.is_empty()).then_some((connection, raw))
}

/// Whether a claim may carry this id.
pub fn is_known(id: &str) -> bool {
    get(id).is_some() || parse_free(id).is_some()
}

#[cfg(test)]
mod tests;
