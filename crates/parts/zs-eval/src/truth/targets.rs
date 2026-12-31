//! What is asked: the hand-written targets of a set and the ratings asked per class of part.

use super::format::{Basis, Table, Target};
use super::norm;
use crate::split::stable;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use zs_extract::PageText;

/// Above this many pins only a sample is labelled.
pub const COMPLETE_UP_TO: usize = 100;
pub const SAMPLE: usize = 40;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub case: String,
    pub sha256: String,
    pub manufacturer: String,
    /// A class of `classes.toml`; empty where no rating is asked.
    #[serde(default)]
    pub class: String,
    /// A category of `taxonomy.toml`: which sections are asked.
    #[serde(default)]
    pub category: Option<String>,
    pub target: Target,
    /// Where the document itself names the part in the package; `select` insists on it.
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub text: String,
    /// The terminal numbers where they are not 1 to `terminals`: single ones and rows (`A1-A12`).
    #[serde(default)]
    pub numbering: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Targets {
    #[serde(default)]
    pub case: Vec<Case>,
}

pub type Asked = BTreeMap<String, Vec<Basis>>;

/// What a category asks besides ordering numbers and the outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    Pins,
    Ratings,
    /// Value tables and the part-number code.
    Table,
    Mechanical,
    Contacts,
    /// Bank, use and alternate functions of the pins.
    Functions,
}

/// Of taxonomy.toml; its quotas are read by whoever draws the sets.
#[derive(Clone, Debug, Deserialize)]
pub struct Category {
    pub asks: Vec<Ask>,
    #[serde(default)]
    pub classes: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Classes {
    pub class: BTreeMap<String, Asked>,
}

pub fn toml_file<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

impl Classes {
    pub fn load(root: &Path) -> Result<Classes, String> {
        toml_file(&root.join("data/truth/classes.toml"))
    }

    pub fn asked(&self, class: &str) -> Result<&Asked, String> {
        static NONE: Asked = Asked::new();
        if class.is_empty() {
            return Ok(&NONE);
        }
        self.class
            .get(class)
            .ok_or_else(|| format!("classes.toml has no class {class}"))
    }
}

impl Targets {
    /// The targets of all sets; a set without a file has none yet.
    pub fn load(root: &Path, sets: impl Iterator<Item = String>) -> Result<Targets, String> {
        let mut out = Targets::default();
        for set in sets {
            let path = root.join(format!("data/truth/{set}.toml"));
            if path.exists() {
                out.case.extend(toml_file::<Targets>(&path)?.case);
            }
        }
        Ok(out)
    }

    pub fn get(&self, case: &str) -> Option<&Case> {
        self.case.iter().find(|c| c.case == case)
    }
}

impl Case {
    pub fn numbers(&self) -> Result<Vec<String>, String> {
        let n = self.target.terminals as usize;
        if self.numbering.is_empty() {
            return Ok((1..=n).map(|i| i.to_string()).collect());
        }
        let mut out = Vec::new();
        for r in &self.numbering {
            let Some((from, to)) = r.split_once('-') else {
                out.push(r.clone());
                continue;
            };
            let cut = |s: &str| -> Option<(String, u32)> {
                let i = s.find(|c: char| c.is_ascii_digit())?;
                Some((s[..i].to_owned(), s[i..].parse().ok()?))
            };
            match (cut(from), cut(to)) {
                (Some((a, i)), Some((b, j))) if a == b && i <= j => {
                    out.extend((i..=j).map(|k| format!("{a}{k}")));
                }
                _ => return Err(format!("{}: numbering {r} is no row", self.case)),
            }
        }
        if out.len() != n {
            return Err(format!(
                "{}: the numbering has {} terminals, the target {n}",
                self.case,
                out.len()
            ));
        }
        Ok(out)
    }

    /// The pins to label when there are too many, drawn with the case id as the seed.
    pub fn sample(&self) -> Result<Option<Vec<String>>, String> {
        let all = self.numbers()?;
        Ok((all.len() > COMPLETE_UP_TO).then(|| sample(&all, &self.case)))
    }

    /// The target must stand in the document, not in a library: is the quoted text on the page?
    pub fn quoted_on_page(&self, doc: &PageText) -> bool {
        let Some(p) = doc.pages.iter().find(|p| p.number == self.page) else {
            return false;
        };
        let text: String = p.lines.iter().map(|l| norm::plain(&l.text)).collect();
        let parts = norm::quoted(&self.text);
        !parts.is_empty() && parts.iter().all(|q| text.contains(q))
    }
}

pub fn sample(numbers: &[String], seed: &str) -> Vec<String> {
    let mut order: Vec<usize> = (0..numbers.len()).collect();
    order.sort_by_key(|&i| (stable(&format!("{seed}|{}", numbers[i])), i));
    order.truncate(SAMPLE);
    order.sort_unstable();
    order.into_iter().map(|i| numbers[i].clone()).collect()
}

/// The cells to label or to score, of all tables of a case together: every one up to [`SAMPLE`], else those whose
/// `<case>|<name>` has the smallest hash.
pub fn draw(names: impl IntoIterator<Item = String>, case: &str) -> BTreeSet<String> {
    let mut all: Vec<(u32, String)> = names
        .into_iter()
        .map(|n| (stable(&format!("{case}|{n}")), n))
        .collect();
    if all.len() > SAMPLE {
        all.sort_unstable();
        all.truncate(SAMPLE);
    }
    all.into_iter().map(|x| x.1).collect()
}

/// `<table>|<page>|<row on that page>|<column>`, all counted from 1.
pub fn cell_name(table: &str, [page, row]: [u32; 2], column: usize) -> String {
    format!("{table}|{page}|{row}|{}", column + 1)
}

/// The cells of a table as far as its rows are listed: name, row, column. Where the pages of the rows are not
/// given they count through on page 0.
pub fn cells(t: &Table) -> impl Iterator<Item = (String, usize, usize)> + '_ {
    t.rows.iter().enumerate().flat_map(move |(i, r)| {
        let at = r.at.unwrap_or([0, i as u32 + 1]);
        (0..r.cells.len()).map(move |j| (cell_name(&t.id, at, j), i, j))
    })
}
