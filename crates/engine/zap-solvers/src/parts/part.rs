//! What identifies a manufacturer part (level 3 of `docs/05-parts.typ`, "From requirement to reel") and
//! where its data comes from. In Zap a curated part states it as `part: PartId` (`std::parts`); a
//! family candidate carries the same data built from the family's numbering scheme.

use std::fmt;

use zap_model::{Design, Path, Value};

#[cfg(test)]
mod tests;

/// The parameter of a part that names the manufacturer part (`part: PartId`).
pub const PART_PARAM: &str = "part";
/// The parameter of a part with its pin-to-pad map (`pads: String`).
pub const PADS_PARAM: &str = "pads";

/// Where a part's data comes from (`std::parts::Source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// Every value was checked against the cited datasheet by a person.
    Datasheet,
    /// Written from memory or a secondary source; to be checked against the datasheet before ordering.
    Unverified,
}

impl Source {
    pub fn parse(name: &str) -> Option<Source> {
        match name {
            "Datasheet" => Some(Source::Datasheet),
            "Unverified" => Some(Source::Unverified),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Source::Datasheet => "Datasheet",
            Source::Unverified => "Unverified",
        }
    }
}

/// One orderable manufacturer part.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartId {
    pub manufacturer: String,
    /// The manufacturer part number. A family candidate whose scheme has codes the family cannot decide
    /// has `?` in place of one (an MLCC's thickness) and `*` for a remaining tail (design and packaging
    /// codes); it is not [`PartId::orderable`].
    pub mpn: String,
    /// Where the datasheet is (a URL), empty if unknown.
    pub datasheet: String,
    pub source: Source,
}

impl PartId {
    /// Reads a `std::parts::PartId` struct value. `None` if a field is missing or of another kind.
    pub fn from_value(value: &Value) -> Option<PartId> {
        let Value::Struct { fields, .. } = value else {
            return None;
        };
        let text = |name: &str| match fields.get(name) {
            Some(Value::Str(s)) => Some(s.clone()),
            _ => None,
        };
        let source = match fields.get("source") {
            Some(Value::Variant { variant, .. }) => Source::parse(variant.as_str())?,
            None => Source::Unverified,
            Some(_) => return None,
        };
        Some(PartId {
            manufacturer: text("manufacturer")?,
            mpn: text("mpn")?,
            datasheet: text("datasheet").unwrap_or_default(),
            source,
        })
    }

    /// The manufacturer part an instance names with its `part` parameter, if it is a curated part.
    pub fn of(design: &Design, instance: &Path) -> Option<PartId> {
        PartId::from_value(design.instance(instance)?.params.get(PART_PARAM)?)
    }

    /// Whether the number is complete, so it can be ordered as it is.
    pub fn orderable(&self) -> bool {
        !self.mpn.contains(['?', '*'])
    }
}

impl fmt::Display for PartId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.manufacturer, self.mpn)
    }
}
