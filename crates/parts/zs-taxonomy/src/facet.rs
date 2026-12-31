//! Filters for a set of parts, from the traits they have: over screws the thread, over regulators the output voltage,
//! over both only what both have. No page of filters per category is written anywhere.

use crate::axes::Position;
use crate::part::{Content, Part};
use crate::traits::Library;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Choice {
    /// Smallest and largest value found.
    Between(f64, f64),
    Words(BTreeSet<String>),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Facet {
    pub param: String,
    /// How many of the parts state it.
    pub stated: usize,
    pub choice: Choice,
}

/// The parameters every part of the set can have, with the values found.
pub fn facets(lib: &Library, parts: &[&Part]) -> Vec<Facet> {
    let mut common: Option<BTreeSet<String>> = None;
    for part in parts {
        let mine: BTreeSet<String> = part
            .traits(lib)
            .into_iter()
            .flat_map(|t| lib.params(t))
            .map(|(p, _)| p)
            .collect();
        common = Some(match common {
            None => mine,
            Some(c) => c.intersection(&mine).cloned().collect(),
        });
    }
    let mut out = Vec::new();
    for param in common.unwrap_or_default() {
        let mut stated = 0;
        let mut numbers: Vec<f64> = Vec::new();
        let mut words: BTreeMap<String, String> = BTreeMap::new();
        for part in parts {
            let mut any = false;
            for s in part.statements.iter().filter(|s| s.param == param) {
                match &s.content {
                    Content::Numbers(n) => {
                        numbers.extend(
                            n.at.iter()
                                .filter(|(p, _)| **p != Position::Step)
                                .map(|(_, v)| *v),
                        );
                        numbers.extend(&n.allowed);
                        numbers.extend(n.span.iter().flat_map(|s| [s.min, s.max]));
                    }
                    Content::Words(w) => {
                        words.extend(w.iter().map(|w| (w.to_lowercase(), w.clone())));
                    }
                    Content::Flag(f) => {
                        words.insert(f.to_string(), f.to_string());
                    }
                }
                any = true;
            }
            stated += usize::from(any);
        }
        // What no part states is no filter.
        if stated == 0 {
            continue;
        }
        let choice = if words.is_empty() {
            let min = numbers.iter().copied().fold(f64::INFINITY, f64::min);
            let max = numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            Choice::Between(min, max)
        } else {
            Choice::Words(words.into_values().collect())
        };
        out.push(Facet {
            param,
            stated,
            choice,
        });
    }
    out.sort_by(|a, b| b.stated.cmp(&a.stated).then_with(|| a.param.cmp(&b.param)));
    out
}
