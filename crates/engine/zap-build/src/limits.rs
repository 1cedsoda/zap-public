//! What is known of what a part bears and needs (spec section 10.8): what the source says of it with `limits(..)`, else what
//! its `PartId` and the statements about its supply pins let one conclude. A rule finds nothing on a pin that has no limits,
//! so a part without them has to say so.

use std::collections::BTreeMap;

use zap_base::diag::{Code, Diagnostic, Span};
use zap_lang::facts::release::Knowledge;
use zap_model::Path;
use zap_solvers::parts::{PartId, Source};

use crate::Build;

#[cfg(test)]
mod tests;

/// A part with supply pins of which nobody says what they bear (warning, in a release an error), once for each component.
pub const LIMITS_UNKNOWN: Code = Code("limits.unknown");

/// What is known of the limits of one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartLimits {
    pub known: Knowledge,
    /// The supply pins without any statement about their voltage, by name in the part.
    pub open: Vec<Path>,
    /// All its supply pins.
    pub supplies: Vec<Path>,
    /// The `limits(..)`; `None` where it is concluded.
    pub stated: Option<Span>,
}

impl PartLimits {
    /// Whether nobody can tell if the part survives its supply.
    pub fn is_missing(&self) -> bool {
        !self.supplies.is_empty() && (self.known == Knowledge::Unknown || !self.open.is_empty())
    }

    /// `datasheet: ds page 4`, `unknown`.
    pub fn text(&self) -> String {
        match self.known.source() {
            Some(source) => format!("{}: {source}", self.known.word()),
            None => self.known.word().to_owned(),
        }
    }
}

impl Build {
    /// What is known of the limits of the part at `path`. `None` for what is no part, and where neither a statement nor its
    /// `PartId` nor a supply pin gives a reason to ask.
    pub fn part_limits(&self, path: &Path) -> Option<PartLimits> {
        let of = &**self.elaborated();
        let def = &of.design.instance(path)?.def;
        if !of.design.component(def).is_some_and(|def| def.part) {
            return None;
        }
        let all = self.production().into_iter().flat_map(|p| &p.limits);
        // A module that uses a part may know more of it than the library it came from.
        let stated = all.filter(|l| l.subject == *path).max_by_key(|l| l.known.rank());

        // Pins that call themselves a supply; of a part that says it knows nothing, also those that are on one.
        let says_unknown = stated.is_some_and(|l| l.known == Knowledge::Unknown);
        let is_supply = |names: Option<&Vec<String>>| names.is_some_and(|n| n.iter().any(|m| m == "Supply"));
        let mut supplies: Vec<Path> = Vec::new();
        for (pin, names) in of.pin_meanings.iter() {
            if pin.starts_with(path) && pin != path && is_supply(Some(names)) {
                supplies.push(pin.clone());
            }
        }
        if says_unknown {
            for net in of.nets.iter().filter(|n| is_supply(of.meanings.get(&n.name))) {
                supplies.extend(net.pins.iter().filter(|p| p.starts_with(path)).cloned());
            }
        }
        supplies.sort();
        supplies.dedup();

        let is_told = |pin: &&Path| !of.specs.iter().any(|s| s.point == **pin && s.is_about_voltage());
        let below = |pin: &Path| pin.below(path).unwrap_or_else(|| pin.clone());
        let open: Vec<Path> = supplies.iter().filter(is_told).map(below).collect();
        let supplies: Vec<Path> = supplies.iter().map(below).collect();
        let known = match stated {
            // A limit that a program read and nobody confirmed is no limit to rely on, whatever it says of itself.
            _ if self.is_unconfirmed(path) => Knowledge::Unknown,
            Some(limits) => limits.known.clone(),
            None => match PartId::of(&of.design, path) {
                Some(part) if part.source == Source::Datasheet => Knowledge::Datasheet(part.datasheet),
                _ if !open.is_empty() => Knowledge::Unknown,
                _ => return None,
            },
        };
        Some(PartLimits {
            known,
            open,
            supplies,
            stated: stated.map(|l| l.span),
        })
    }

    /// `limits.unknown`, once for each component.
    pub(crate) fn unknown_limits(&self) -> Vec<Diagnostic> {
        let design = &self.elaborated().design;
        let is_release = self.production().is_some_and(|p| p.release);
        let mut of: BTreeMap<&str, (PartLimits, Vec<&Path>)> = BTreeMap::new();
        for (path, instance) in design.instances() {
            if !design.is_fitted(path) {
                continue;
            }
            // Told with the number of its facts ([`crate::datasheet::DATASHEET_UNCONFIRMED`]).
            if self.is_unconfirmed(path) {
                continue;
            }
            if let Some(limits) = self.part_limits(path).filter(PartLimits::is_missing) {
                of.entry(instance.type_name())
                    .or_insert((limits, Vec::new()))
                    .1
                    .push(path);
            }
        }
        let finding = |(component, (limits, paths)): (&str, (PartLimits, Vec<&Path>))| {
            let first = paths.first()?;
            let names = |all: &[Path]| {
                let all: Vec<String> = all.iter().map(|p| format!("`{p}`")).collect();
                all.join(", ")
            };
            let component = component.rsplit("::").next().unwrap_or(component);
            let example = limits.open.first().or(limits.supplies.first())?;
            let (what, hint) = match (&limits.known, limits.open.is_empty()) {
                (Knowledge::Unknown, false) => (
                    format!("nobody says what `{component}` bears at {}", names(&limits.open)),
                    format!(
                        "read it in the datasheet and state it with the page, `require({example}, voltage: <= 6V, level: abs_max, \
                         because: \"ds page 4\")`, then `limits(datasheet(\"ds page 4\"))`"
                    ),
                ),
                (Knowledge::Unknown, true) => (
                    format!(
                        "`{component}` states limits for {} and says that they are unknown",
                        names(&limits.supplies)
                    ),
                    "say where they are from: `limits(datasheet(\"ds page 4\"))`".to_owned(),
                ),
                (known, _) => (
                    format!(
                        "`{component}` has its limits from a {} and states none for {}",
                        known.word(),
                        names(&limits.open)
                    ),
                    format!(
                        "state them: `require({example}, voltage: <= 6V, level: abs_max, because: \"ds page 4\")`"
                    ),
                ),
            };
            let paths: Vec<Path> = paths.iter().map(|p| (*p).clone()).collect();
            let message = format!("{what}: {}", names(&paths));
            let at = design.instance(first).map_or(Span::DETACHED, |i| i.span);
            let mut found = match is_release {
                true => Diagnostic::error(LIMITS_UNKNOWN, at, message),
                false => Diagnostic::warning(LIMITS_UNKNOWN, at, message),
            };
            if let Some(span) = limits.stated {
                found = found.with_label(span, "said here");
            }
            Some(found.with_path(first.to_string()).with_hint(hint))
        };
        of.into_iter().filter_map(finding).collect()
    }
}
