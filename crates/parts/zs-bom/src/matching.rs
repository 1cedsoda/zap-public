//! Which part a line means. Exact only when the list names the number and nothing speaks against it;
//! everything weaker is a proposal with its reason.

use crate::parse::BomLine;
use serde::{Deserialize, Serialize};
use zs_identity::{base_mpn, manufacturer_slug, mpn};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Candidate {
    /// The id the caller knows the part by.
    pub part: String,
    pub mpn: String,
    pub manufacturer: String,
}

pub trait Catalogue {
    /// Parts whose number equals or resembles this one (same number up to packaging suffixes). The
    /// matching decides; the catalogue only has to be generous.
    fn by_number(&self, number: &str) -> Vec<Candidate>;
    /// The part behind a distributor's own number.
    fn by_sku(&self, connection: &str, sku: &str) -> Option<Candidate>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doubt {
    /// Several manufacturers use the number and the list names none.
    SeveralManufacturers,
    /// The list names another manufacturer.
    OtherManufacturer,
    /// Equal up to a packaging suffix.
    PackagingSuffix,
    /// The number was read from the value column.
    FromValue,
    /// The number and the distributor number name different parts.
    SkuDisagrees,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "match", rename_all = "snake_case")]
pub enum Match {
    Exact {
        part: Candidate,
    },
    /// Best first.
    Probable {
        parts: Vec<Candidate>,
        doubt: Doubt,
    },
    None,
}

impl Match {
    pub fn best(&self) -> Option<&Candidate> {
        match self {
            Match::Exact { part } => Some(part),
            Match::Probable { parts, .. } => parts.first(),
            Match::None => None,
        }
    }
}

pub fn match_line(line: &BomLine, catalogue: &dyn Catalogue) -> Match {
    let by_sku = line
        .skus
        .iter()
        .find_map(|(connection, sku)| catalogue.by_sku(connection, sku));
    let by_number = match &line.mpn {
        Some(n) => number(n, line.manufacturer.as_deref(), catalogue),
        None => Match::None,
    };
    match (by_number, by_sku) {
        (Match::Exact { part }, Some(s)) if s.part != part.part => Match::Probable {
            parts: vec![part, s],
            doubt: Doubt::SkuDisagrees,
        },
        (m @ Match::Exact { .. }, _) => m,
        // The distributor number settles what the part number left open, if it is one of the proposals.
        (Match::Probable { parts, .. }, Some(s)) if parts.iter().any(|p| p.part == s.part) => {
            Match::Exact { part: s }
        }
        (Match::Probable { mut parts, .. }, Some(s)) => {
            parts.push(s);
            Match::Probable {
                parts,
                doubt: Doubt::SkuDisagrees,
            }
        }
        (m @ Match::Probable { .. }, None) => m,
        (Match::None, Some(s)) if line.mpn.is_none() => Match::Exact { part: s },
        (Match::None, Some(s)) => Match::Probable {
            parts: vec![s],
            doubt: Doubt::SkuDisagrees,
        },
        (Match::None, None) => value(line, catalogue),
    }
}

/// A value like `NE555DR` is often the part number; `10k` finds nothing in a catalogue of numbers.
fn value(line: &BomLine, catalogue: &dyn Catalogue) -> Match {
    let Some(v) = line.value.as_deref().filter(|_| line.mpn.is_none()) else {
        return Match::None;
    };
    match number(v, line.manufacturer.as_deref(), catalogue) {
        Match::Exact { part } => Match::Probable {
            parts: vec![part],
            doubt: Doubt::FromValue,
        },
        other => other,
    }
}

fn number(text: &str, manufacturer: Option<&str>, catalogue: &dyn Catalogue) -> Match {
    let wanted = mpn(text);
    if wanted.is_empty() {
        return Match::None;
    }
    let mut found = catalogue.by_number(text);
    found.sort();
    found.dedup_by(|a, b| a.part == b.part);
    let equal: Vec<Candidate> = found.iter().filter(|c| mpn(&c.mpn) == wanted).cloned().collect();
    let maker = manufacturer.map(manufacturer_slug);
    let made_by = |c: &Candidate| maker.as_ref() == Some(&manufacturer_slug(&c.manufacturer));
    if !equal.is_empty() {
        let mine: Vec<&Candidate> = equal.iter().filter(|c| made_by(c)).collect();
        return match (mine.as_slice(), &maker, equal.as_slice()) {
            ([one], _, _) => Match::Exact { part: (*one).clone() },
            (_, None, [one]) => Match::Exact { part: one.clone() },
            ([], Some(_), _) => Match::Probable {
                parts: equal,
                doubt: Doubt::OtherManufacturer,
            },
            _ => Match::Probable {
                parts: equal,
                doubt: Doubt::SeveralManufacturers,
            },
        };
    }
    let base = base_mpn(text);
    let mut near: Vec<Candidate> = found.into_iter().filter(|c| base_mpn(&c.mpn) == base).collect();
    near.sort_by_key(|c| !made_by(c));
    if near.is_empty() {
        Match::None
    } else {
        Match::Probable {
            parts: near,
            doubt: Doubt::PackagingSuffix,
        }
    }
}
