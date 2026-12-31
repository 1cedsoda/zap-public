//! What a new lock changes against the previous one, as a class (`docs/06-production.typ`, "What may
//! change"): the same part from another offer, a drop-in part, a compatible part, or a breaking change.

use std::collections::BTreeMap;
use std::fmt;

use zap_model::field::ValueSet;

use crate::supply::lock::LockedPart;

/// How much a re-lock changed an instance's part, least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeClass {
    Unchanged,
    /// The same part, bought from another offer.
    Sourcing,
    /// Another part with the same footprint whose fields lie within the old part's: nothing to
    /// re-qualify.
    DropIn,
    /// Same footprint, fields changed, the checks hold with the new part.
    Compatible,
    /// Another footprint or package, or a check fails with the new part.
    Breaking,
}

impl ChangeClass {
    pub fn name(self) -> &'static str {
        match self {
            ChangeClass::Unchanged => "unchanged",
            ChangeClass::Sourcing => "sourcing",
            ChangeClass::DropIn => "drop-in",
            ChangeClass::Compatible => "compatible",
            ChangeClass::Breaking => "breaking",
        }
    }

    pub fn parse(text: &str) -> Option<ChangeClass> {
        [
            ChangeClass::Unchanged,
            ChangeClass::Sourcing,
            ChangeClass::DropIn,
            ChangeClass::Compatible,
            ChangeClass::Breaking,
        ]
        .into_iter()
        .find(|c| c.name() == text)
    }
}

impl fmt::Display for ChangeClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One instance's change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub class: ChangeClass,
    /// The part numbers before and after (empty for none).
    pub from: String,
    pub to: String,
    /// Why this class, in words.
    pub why: String,
}

/// The class of the change from `old` to `new`. `old_fields` and `new_fields` are the parts' own fields
/// when known (a family part regenerated from its family); `breaks` is what the new part breaks.
pub fn classify(
    old: &LockedPart,
    new: &LockedPart,
    old_fields: Option<&BTreeMap<String, ValueSet>>,
    new_fields: Option<&BTreeMap<String, ValueSet>>,
    breaks: &[String],
) -> (ChangeClass, String) {
    if old.mpn.eq_ignore_ascii_case(&new.mpn) && old.manufacturer == new.manufacturer {
        let key = |p: &LockedPart| p.offer.as_ref().map(|o| (o.distributor.clone(), o.sku.clone()));
        return match (key(old), key(new)) {
            (a, b) if a == b => (ChangeClass::Unchanged, String::new()),
            (_, Some((d, s))) => (ChangeClass::Sourcing, format!("now bought as {d} {s}")),
            (_, None) => (ChangeClass::Sourcing, "no offer now".to_owned()),
        };
    }
    if !old.footprint.is_empty() && !new.footprint.is_empty() && old.footprint != new.footprint {
        return (
            ChangeClass::Breaking,
            format!("footprint {} → {}", old.footprint, new.footprint),
        );
    }
    if !old.package.is_empty() && !new.package.is_empty() && old.package != new.package {
        return (
            ChangeClass::Breaking,
            format!("package {} → {}", old.package, new.package),
        );
    }
    if !breaks.is_empty() {
        return (ChangeClass::Breaking, format!("breaks {}", breaks.join("; ")));
    }
    if let (Some(old_f), Some(new_f)) = (old_fields, new_fields) {
        let outside: Vec<&str> = old_f
            .iter()
            .filter(|(name, set)| {
                !new_f
                    .get(*name)
                    .is_some_and(|n| n.is_subset(set).unwrap_or(false))
            })
            .map(|(name, _)| name.as_str())
            .collect();
        if outside.is_empty() {
            return (
                ChangeClass::DropIn,
                "same footprint, every field within the old part's".to_owned(),
            );
        }
        return (
            ChangeClass::Compatible,
            format!("same footprint, {} changed; the checks hold", outside.join(", ")),
        );
    }
    (
        ChangeClass::Compatible,
        "same footprint, fields unknown; the checks hold".to_owned(),
    )
}
