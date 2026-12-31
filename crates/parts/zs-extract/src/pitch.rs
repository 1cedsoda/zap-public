//! The lead pitch from the package drawing and its table of dimensions: the row or column of the letter `e`
//! (JEDEC's name for it), and a drawing's count of equal gaps (`14X 1.27` on a package of 16 leads).

use crate::layout::{self, union};
use crate::package::package_keys;
use crate::{Page, PageText};
use regex::Regex;
use std::sync::OnceLock;
use zs_identity::PackageName;

#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub mm: f64,
    pub page: u32,
    pub bbox: Option<[f32; 4]>,
    pub text: String,
    /// The page names the package.
    pub named: bool,
}

macro_rules! rx {
    ($pat:expr) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new($pat).expect("valid regex"))
    }};
}

/// Pitches in millimetres; an inch column of the same dimension lies below.
fn plausible(mm: f64) -> bool {
    (0.3..=5.6).contains(&mm)
}

fn numbers(text: &str) -> Vec<f64> {
    rx!(r"\d*\.\d+|\d+")
        .find_iter(text)
        .filter_map(|m| m.as_str().parse().ok())
        .collect()
}

/// The dimension a row of limits means: the only one, or the middle of minimum, nominal and maximum.
fn nominal(values: &[f64]) -> Option<f64> {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| plausible(*x)).take(3).collect();
    v.sort_by(f64::total_cmp);
    let (lo, hi) = (v.first()?, v.last()?);
    // Numbers further apart are no tolerance of one pitch.
    (hi - lo <= 0.15 * hi).then(|| match v.len() {
        2 => (((lo + hi) / 2.0) * 1000.0).round() / 1000.0,
        n => v[n / 2],
    })
}

/// `e | 0.65 BSC`: the letter's row in a table of dimensions.
fn rows(page: &Page, out: &mut Vec<Found>) {
    for r in layout::rows(page) {
        let cs = layout::cells(&r.words);
        for (i, c) in cs.iter().enumerate() {
            let text = c.text();
            let (own, rest) = match text.strip_prefix('e') {
                Some("") => (String::new(), &cs[i + 1..]),
                Some(t) if rx!(r"^\s+\d*\.\d+").is_match(t) => (t.to_owned(), &cs[i + 1..]),
                _ => continue,
            };
            // The values follow the letter; the next word starts another dimension.
            let mut values = numbers(&own);
            for o in rest {
                let t = o.text();
                if !rx!(r"(?i)^[\d.\s()/±+\-−–]*(?:bsc|typ|ref|basic|nom|mm)?[\d.\s()/±+\-−–]*(?:bsc|typ|ref|basic)?\.?$")
                    .is_match(&t)
                {
                    break;
                }
                values.extend(numbers(&t));
            }
            if let Some(mm) = nominal(&values) {
                out.push(Found {
                    mm,
                    page: page.number,
                    bbox: r.bbox(),
                    text: r.text(),
                    named: false,
                });
            }
        }
    }
}

/// `UNIT | A | A1 | b | D | E | e | HE` over a row of millimetres: the letter's column.
fn columns(page: &Page, out: &mut Vec<Found>) {
    let rows = layout::rows(page);
    for (i, r) in rows.iter().enumerate() {
        let letters = r
            .words
            .iter()
            .filter(|w| rx!(r"^[A-Zabcdehwvyzθ]\d?$").is_match(&w.text))
            .count();
        let Some(e) = r.words.iter().find(|w| w.text == "e") else {
            continue;
        };
        if letters < 5 {
            continue;
        }
        let x = (e.bbox[0] + e.bbox[2]) / 2.0;
        let value = rows[i + 1..]
            .iter()
            .take_while(|b| b.center() - r.center() < 60.0)
            .flat_map(|b| b.words.iter())
            .filter(|w| ((w.bbox[0] + w.bbox[2]) / 2.0 - x).abs() <= 8.0)
            .find_map(|w| Some((w, w.text.parse::<f64>().ok()?)));
        if let Some((w, mm)) = value.filter(|(_, mm)| plausible(*mm)) {
            out.push(Found {
                mm,
                page: page.number,
                bbox: union([e, w]),
                text: format!("e {}", w.text),
                named: false,
            });
        }
    }
}

/// `14X 1.27`: of `n` leads in two rows, `n - 2` gaps are alike; on four sides, `n - 4`.
fn gaps(page: &Page, n: u32, out: &mut Vec<Found>) {
    for r in layout::rows(page) {
        let text = r.text();
        for c in rx!(r"(?:^|[\s(])(\d{1,3})\s?[X×x]\s*\(?(\d?\.\d{1,3})\)?(?:\s|$)").captures_iter(&text) {
            let (Ok(k), Ok(mm)) = (c[1].parse::<u32>(), c[2].parse::<f64>()) else {
                continue;
            };
            if n >= 6 && (k + 2 == n || k + 4 == n && n >= 12) && plausible(mm) {
                out.push(Found {
                    mm,
                    page: page.number,
                    bbox: r.bbox(),
                    text: c[0].trim().to_owned(),
                    named: false,
                });
            }
        }
    }
}

/// `10 x 10 x 1.4 Pitch 0.5` in the line under `64-pin LQFP`.
fn captions(page: &Page, key: &PackageName, out: &mut Vec<Found>) {
    for l in &page.lines {
        let Some(c) = rx!(r"(?i)\bpitch\s+(\d?\.\d{1,3})\b").captures(&l.text) else {
            continue;
        };
        let above = page.lines.iter().any(|o| {
            let gap = l.bbox[1] - o.bbox[1];
            (2.0..26.0).contains(&gap)
                && o.bbox[0] < l.bbox[2]
                && l.bbox[0] < o.bbox[2]
                && package_keys(&o.text)
                    .iter()
                    .any(|(_, _, k)| k.family == key.family && k.terminals == key.terminals)
        });
        if let Some(mm) = c[1].parse().ok().filter(|mm| above && plausible(*mm)) {
            out.push(Found {
                mm,
                page: page.number,
                bbox: Some(l.bbox),
                text: l.text.clone(),
                named: true,
            });
        }
    }
}

/// The pitch the document's package drawings state for `key` (or, without one, for a part of `n` leads).
/// Drawings on pages that name the package decide; without such a page all drawings have to agree, since a
/// document covers several packages.
pub(crate) fn drawn(doc: &PageText, key: Option<&PackageName>, n: Option<u32>) -> Option<Found> {
    let mut all: Vec<Found> = Vec::new();
    for page in &doc.pages {
        let mut found = Vec::new();
        rows(page, &mut found);
        columns(page, &mut found);
        if let Some(n) = key.map(|k| k.terminals).or(n) {
            gaps(page, n, &mut found);
        }
        if found.is_empty() && key.is_none() {
            continue;
        }
        if let Some(k) = key {
            let named = !found.is_empty()
                && page.lines.iter().any(|l| {
                    package_keys(&l.text)
                        .iter()
                        .any(|(_, _, o)| o.family == k.family && o.terminals == k.terminals)
                });
            for f in &mut found {
                f.named = named;
            }
            captions(page, k, &mut found);
        }
        all.extend(found);
    }
    let one = |fs: Vec<&Found>| {
        let first = *fs.first()?;
        fs.iter()
            .all(|f| (f.mm - first.mm).abs() < 0.02)
            .then(|| first.clone())
    };
    let named: Vec<&Found> = all.iter().filter(|f| f.named).collect();
    if named.is_empty() {
        one(all.iter().collect())
    } else {
        one(named)
    }
}
