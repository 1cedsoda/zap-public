//! What a schema packs into the name of a feature. "Max. operating pressure" is the quantity pressure at the position
//! max; "Rated operation current Ie at AC-15, 230 V" is a current as sold, under two conditions. Taken apart, features
//! that measure the same thing become the same.

use crate::axes::{Basis, Position};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    /// What is left: quantity and object, in lower case, in the order of the name.
    pub stem: Vec<String>,
    pub position: Option<Position>,
    pub basis: Option<Basis>,
    /// `supply` to `AC 50 Hz`, `at` to `AC-15, 230 V`, `standard` to `IEC 60947-2`.
    pub conditions: BTreeMap<&'static str, String>,
}

/// Words that say who promises a value or where it stands, and nothing else.
fn axis(word: &str) -> Option<(Option<Position>, Option<Basis>)> {
    Some(match word {
        "max." | "max" | "maximum" | "maximal" => (Some(Position::Max), None),
        "min." | "min" | "minimum" | "minimal" => (Some(Position::Min), None),
        "nominal" | "rated" => (Some(Position::Nominal), Some(Basis::Nominal)),
        "typical" => (Some(Position::Typ), Some(Basis::Typical)),
        // "Max. permitted delay" is the end of what can be set, "permitted cable diameter" what fits: a limit, but
        // not one basis.
        "permitted" | "permissible" | "allowed" | "admissible" => (None, None),
        _ => return None,
    })
}

const FILLER: [&str; 9] = ["of", "the", "in", "for", "with", "to", "a", "and", "approximate"];

/// A symbol that repeats the name: `Ie`, `Uimp`, `(Umax)`, `(Icw)`.
fn is_symbol(word: &str) -> bool {
    let w = word.trim_matches(['(', ')']);
    let Some(index) = w.strip_prefix(['I', 'U']) else {
        return false;
    };
    // No vowel, so `Inner` and `Upper` stay words.
    let consonants = !index.is_empty()
        && index
            .chars()
            .all(|c| c.is_ascii_lowercase() && !"aeiouy".contains(c));
    consonants || ["e", "i", "imp", "max"].contains(&index)
}

/// Kinds of conductor a clamp takes; each is stated as a feature of its own.
const CONDUCTORS: [&str; 6] = [
    "solid-core",
    "multi-wired",
    "fine-strand with cable end sleeve",
    "fine-strand without cable end sleeve",
    "solid (solid, stranded)",
    "flexible (fine-strand)",
];
/// Words as they are compared.
pub fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | '/' | ';' | ':'))
        .map(|w| w.trim_matches(['.', '"']).to_lowercase())
        .filter(|w| !w.is_empty() && !FILLER.contains(&w.as_str()))
        .collect()
}

/// Takes off the position and the basis only.
pub fn split_axes(name: &str) -> Parsed {
    let mut p = Parsed::default();
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut rest = Vec::new();
    for w in &words {
        match axis(&w.to_lowercase()) {
            // `nominal` beside `max.` is the basis, the position is the other word's.
            Some((position, basis)) => {
                if basis.is_none() || p.position.is_none() {
                    p.position = position.or(p.position);
                }
                p.basis = basis.or(p.basis);
            }
            None => rest.push(*w),
        }
    }
    // "Nominal" alone would leave nothing.
    if rest.is_empty() {
        p = Parsed::default();
        rest = words;
    }
    p.stem = tokens(&rest.join(" "));
    p
}

/// Takes off conditions, standards and symbols too.
pub fn split(name: &str) -> Parsed {
    let mut text = name.to_owned();
    let mut conditions = BTreeMap::new();
    for mark in [" according to ", " acc. to ", " acc. "] {
        if let Some((head, tail)) = text.clone().split_once(mark) {
            // `Icn according to IEC 60898-1 at 230 V, AC`: the load after the standard is a condition of its own.
            let (standard, load) = tail.split_once(" at ").unwrap_or((tail, ""));
            conditions.insert("standard", standard.trim().to_owned());
            text = if load.is_empty() {
                head.to_owned()
            } else {
                format!("{head} at {load}")
            };
        }
    }
    if let Some((head, tail)) = text.clone().split_once(" at ") {
        conditions.insert("at", tail.trim().to_owned());
        text = head.to_owned();
    }
    for c in CONDUCTORS {
        if let Some(head) = text.strip_suffix(c) {
            conditions.insert("conductor", c.to_owned());
            text = head.trim_end().to_owned();
            break;
        }
    }
    for supply in ["AC 50 Hz", "AC 60 Hz", "AC", "DC"] {
        if let Some(head) = text.strip_suffix(supply)
            && head.ends_with([' ', ','])
        {
            conditions.insert("supply", supply.to_owned());
            text = head.trim_end_matches([' ', ',']).to_owned();
            break;
        }
    }
    let kept: Vec<&str> = text.split_whitespace().filter(|w| !is_symbol(w)).collect();
    let mut p = split_axes(&kept.join(" "));
    p.conditions = conditions;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_apart_into_axes() {
        let p = split("Max. operating pressure");
        assert_eq!(p.stem, ["operating", "pressure"]);
        assert_eq!((p.position, p.basis), (Some(Position::Max), None));

        let p = split("Rated operation current Ie at AC-15, 230 V");
        assert_eq!(p.stem, ["operation", "current"]);
        assert_eq!(p.basis, Some(Basis::Nominal));
        assert_eq!(p.conditions["at"], "AC-15, 230 V");

        let p = split("Rated control supply voltage AC 50 Hz");
        assert_eq!(p.stem, ["control", "supply", "voltage"]);
        assert_eq!(p.conditions["supply"], "AC 50 Hz");

        let p = split("Rated short-circuit breaking capacity Icn according to IEC 60898-1 at 230 V, AC");
        assert_eq!(p.stem, ["short-circuit", "breaking", "capacity"]);
        assert_eq!(p.conditions["standard"], "IEC 60898-1");
        assert_eq!(p.conditions["at"], "230 V, AC");

        assert_eq!(
            split("Max. permitted off-delay time").position,
            Some(Position::Max)
        );
        assert_eq!(
            split("Diameter connection pin").stem,
            ["diameter", "connection", "pin"]
        );
    }
}
