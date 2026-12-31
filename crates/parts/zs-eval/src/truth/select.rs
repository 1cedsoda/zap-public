//! Which documents are labelled: drawn in hash order within the strata of `data/truth/strata.toml`. The
//! strata are guessed by script, partly with the help of the silver label; that only sorts candidates and
//! never reaches a labeller. The target comes from the document (`targets`).

use super::norm;
use crate::docs::{Cache, Document};
use crate::eval::{Case, Truth};
use crate::label;
use crate::net::host;
use crate::split::{Split, base, stable};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use zs_extract::{Extractor, Hint, OrderingTable, PageText};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strata {
    pub exclude_hosts: Vec<String>,
    pub set: BTreeMap<String, Set>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Set {
    pub split: Split,
    pub seed: String,
    pub total: usize,
    pub max_pages: usize,
    pub per_manufacturer: usize,
    pub quota: Vec<Quota>,
}

/// At least `count` documents that meet every condition given.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quota {
    pub name: String,
    pub count: usize,
    #[serde(default)]
    pub part: Vec<Part>,
    #[serde(default)]
    pub pins: Vec<Pins>,
    pub several_packages: Option<bool>,
    pub family: Option<bool>,
    pub language: Option<String>,
    pub min_terminals: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    GullWingIc,
    NoLeadIc,
    OtherIc,
    BallGridOrLarge,
    Discrete,
    ModuleOrConnector,
    Passive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pins {
    Table,
    Drawing,
    Picture,
    Scan,
    /// Nothing to look for: the script knows no pin of the part.
    Unknown,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rejection {
    pub sha256: String,
    pub part: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rejected {
    #[serde(default)]
    pub document: Vec<Rejection>,
}

/// What an eye saw where the script guessed wrong.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correction {
    pub sha256: String,
    pub part: Option<Part>,
    pub pins: Option<Pins>,
    pub packages: Option<usize>,
    pub bases: Option<usize>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Corrected {
    #[serde(default)]
    pub document: Vec<Correction>,
}

impl Corrected {
    pub fn apply(&self, all: &mut [Candidate]) {
        for c in all {
            for x in self.document.iter().filter(|x| x.sha256 == c.doc.sha256) {
                c.part = x.part.unwrap_or(c.part);
                c.pins = x.pins.unwrap_or(c.pins);
                c.packages = x.packages.unwrap_or(c.packages);
                c.bases = x.bases.unwrap_or(c.bases);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub doc: Document,
    pub part: Part,
    pub pins: Pins,
    pub packages: usize,
    pub bases: usize,
    pub terminals: u32,
}

impl Quota {
    pub fn meets(&self, c: &Candidate) -> bool {
        (self.part.is_empty() || self.part.contains(&c.part))
            && (self.pins.is_empty() || self.pins.contains(&c.pins))
            && self.several_packages.is_none_or(|w| w == (c.packages > 1))
            && self.family.is_none_or(|w| w == (c.bases > 1))
            && self
                .language
                .as_ref()
                .is_none_or(|l| c.doc.language.as_ref() == Some(l))
            && self.min_terminals.is_none_or(|n| c.terminals >= n)
    }
}

pub fn excluded(url: &str, hosts: &[String]) -> bool {
    host(url).is_none_or(|h| hosts.iter().any(|x| h == *x || h.ends_with(&format!(".{x}"))))
}

/// The documents of a set that may be drawn at all.
pub fn eligible(cases: Vec<Case>, set: &Set, hosts: &[String], rejected: &Rejected) -> Vec<Case> {
    let out: BTreeSet<&str> = rejected.document.iter().map(|r| r.sha256.as_str()).collect();
    cases
        .into_iter()
        .filter(|c| {
            c.split == set.split
                && c.doc.pages <= set.max_pages
                && !excluded(&c.doc.url, hosts)
                && !out.contains(c.doc.sha256.as_str())
        })
        .collect()
}

pub fn candidates(cache: &Cache, cases: &[Case], jobs: usize) -> Result<Vec<Candidate>, String> {
    let (next, out) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                while let Some(c) = cases.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let got = cache.text(&c.doc.sha256).map(|t| candidate(c, &t));
                    out.lock().expect("candidates").push(got);
                }
            });
        }
    });
    out.into_inner().expect("candidates").into_iter().collect()
}

fn candidate(case: &Case, text: &PageText) -> Candidate {
    let (package, terminals, pins): (Option<String>, u32, Vec<(String, String)>) = match &case.truth {
        Truth::Silver(s) => (
            s.package.clone(),
            s.terminals,
            s.pins
                .iter()
                .filter(|p| p.len() > 1)
                .map(|p| (p[0].clone(), p[1].clone()))
                .collect(),
        ),
        Truth::Gold(g) => (Some(g.package.clone()), g.pins.len() as u32, g.pins.clone()),
        Truth::Values(_) => (None, 0, Vec::new()),
    };
    let hint = Hint::default();
    let rows = OrderingTable
        .extract(text, &hint)
        .map(|x| x.ordering)
        .unwrap_or_default();
    let packages: BTreeSet<&str> = rows
        .iter()
        .map(|r| r.package.as_str())
        .filter(|p| !p.is_empty())
        .collect();
    let bases: BTreeSet<String> = rows.iter().map(|r| base(&r.mpn)).collect();
    Candidate {
        part: part(case.id(), package.as_deref(), terminals),
        pins: where_pins(text, &pins),
        packages: packages.len(),
        bases: bases.len(),
        terminals,
        doc: case.doc.clone(),
    }
}

fn part(id: &str, package: Option<&str>, terminals: u32) -> Part {
    let library = id
        .strip_prefix("kicad:")
        .and_then(|i| i.split('/').next())
        .unwrap_or_default();
    let starts = |list: &[&str]| list.iter().any(|p| library.starts_with(p));
    if starts(&[
        "Converter_",
        "RF_Module",
        "RF_GPS",
        "RF_GSM",
        "MCU_Module",
        "Display_",
        "Connector",
    ]) {
        return Part::ModuleOrConnector;
    }
    if starts(&[
        "RF_Filter",
        "Filter",
        "Transformer",
        "Resistor",
        "Capacitor",
        "Crystal",
    ]) {
        return Part::Passive;
    }
    match label::kind(id, package) {
        "discrete" => Part::Discrete,
        _ if terminals > 64 => Part::BallGridOrLarge,
        "BGA" => Part::BallGridOrLarge,
        "no-lead IC" => Part::NoLeadIc,
        "gull-wing IC" => Part::GullWingIc,
        _ => Part::OtherIc,
    }
}

/// Where the text layer has the pins the library knows: each name within a line of its number. A column
/// of numbers is a table, numbers around a body are a drawing, neither is a picture.
fn where_pins(text: &PageText, pins: &[(String, String)]) -> Pins {
    let canon = |t: &str| -> String {
        norm::plain(t)
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '+' | '-'))
            .collect::<String>()
            .to_uppercase()
    };
    let words: usize = text
        .pages
        .iter()
        .flat_map(|p| &p.lines)
        .map(|l| l.words.len())
        .sum();
    if words < 20 * text.pages.len() {
        return Pins::Scan;
    }
    if pins.is_empty() {
        return Pins::Unknown;
    }
    let (mut most, mut column) = (0, 0);
    for page in &text.pages {
        let mut at: HashMap<String, Vec<[f32; 2]>> = HashMap::new();
        for w in page.lines.iter().flat_map(|l| &l.words) {
            let middle = [(w.bbox[0] + w.bbox[2]) / 2.0, (w.bbox[1] + w.bbox[3]) / 2.0];
            for t in w.text.split(['/', ',', '(', ')']) {
                at.entry(canon(t)).or_default().push(middle);
            }
        }
        let mut xs = Vec::new();
        for (number, name) in pins {
            let near = at.get(&canon(number)).and_then(|numbers| {
                numbers.iter().find(|n| {
                    name.split('/').map(&canon).any(|form| {
                        at.get(&form).is_some_and(|names| {
                            names
                                .iter()
                                .any(|m| (m[1] - n[1]).abs() < 12.0 && (m[0] - n[0]).abs() < 450.0)
                        })
                    })
                })
            });
            xs.extend(near.map(|n| n[0]));
        }
        if xs.len() > most {
            most = xs.len();
            column = xs
                .iter()
                .map(|x| xs.iter().filter(|y| (*x - **y).abs() < 6.0).count())
                .max()
                .unwrap_or(0);
        }
    }
    if most * 5 < pins.len() * 2 {
        Pins::Picture
    } else if column * 10 > most * 6 {
        Pins::Table
    } else {
        Pins::Drawing
    }
}

pub struct Drawn {
    pub candidate: Candidate,
    /// The quota it was drawn for; `None` to fill the set.
    pub quota: Option<String>,
    pub also: Vec<String>,
}

pub struct Draw {
    pub drawn: Vec<Drawn>,
    /// Quotas that could not be filled, with how many are there.
    pub short: Vec<(String, usize, usize)>,
}

pub fn order(set: &Set, all: &mut [Candidate]) {
    all.sort_by_cached_key(|c| {
        (
            stable(&format!("{}|{}", set.seed, c.doc.sha256)),
            c.doc.sha256.clone(),
        )
    });
}

pub fn draw(set: &Set, mut all: Vec<Candidate>) -> Draw {
    order(set, &mut all);
    let mut taken: Vec<(usize, Option<String>)> = Vec::new();
    let mut makers: BTreeMap<String, usize> = BTreeMap::new();
    let mut take = |i: usize, why: Option<String>, taken: &mut Vec<(usize, Option<String>)>| {
        let maker = makers.entry(all[i].doc.manufacturer.clone()).or_default();
        if *maker >= set.per_manufacturer || taken.len() >= set.total || taken.iter().any(|(t, _)| *t == i) {
            return false;
        }
        *maker += 1;
        taken.push((i, why));
        true
    };
    for q in &set.quota {
        let mut have = taken.iter().filter(|(i, _)| q.meets(&all[*i])).count();
        for (i, c) in all.iter().enumerate() {
            if have >= q.count {
                break;
            }
            if q.meets(c) && take(i, Some(q.name.clone()), &mut taken) {
                have += 1;
            }
        }
    }
    for i in 0..all.len() {
        take(i, None, &mut taken);
    }
    let short = set
        .quota
        .iter()
        .map(|q| {
            let have = taken.iter().filter(|(i, _)| q.meets(&all[*i])).count();
            (q.name.clone(), have, q.count)
        })
        .filter(|(_, have, want)| have < want)
        .collect();
    let drawn = taken
        .into_iter()
        .map(|(i, quota)| Drawn {
            also: set
                .quota
                .iter()
                .filter(|q| q.meets(&all[i]) && quota.as_ref() != Some(&q.name))
                .map(|q| q.name.clone())
                .collect(),
            candidate: all[i].clone(),
            quota,
        })
        .collect();
    Draw { drawn, short }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_extract::{Line, Page, Word};

    fn cand(sha: &str, maker: &str, part: Part, terminals: u32) -> Candidate {
        Candidate {
            doc: Document {
                sha256: sha.into(),
                url: format!("https://{maker}.com/{sha}.pdf"),
                manufacturer: maker.into(),
                language: None,
                revision: None,
                date: None,
                pages: 5,
                part: "kicad:X/Y".into(),
            },
            part,
            pins: Pins::Table,
            packages: 1,
            bases: 1,
            terminals,
        }
    }

    fn set(quota: Vec<Quota>, total: usize) -> Set {
        Set {
            split: Split::Dev,
            seed: "s".into(),
            total,
            max_pages: 120,
            per_manufacturer: 1,
            quota,
        }
    }

    fn shas(d: &Draw) -> Vec<String> {
        d.drawn.iter().map(|x| x.candidate.doc.sha256.clone()).collect()
    }

    #[test]
    fn quotas_are_filled_first_and_one_document_counts_for_several() {
        let mut all: Vec<Candidate> = (0..30)
            .map(|i| cand(&format!("d{i}"), &format!("m{i}"), Part::GullWingIc, 8))
            .collect();
        all.push(cand("big", "x", Part::BallGridOrLarge, 100));
        let large = Quota {
            name: "large".into(),
            count: 1,
            min_terminals: Some(65),
            ..Quota::default()
        };
        let grid = Quota {
            name: "grid".into(),
            count: 1,
            part: vec![Part::BallGridOrLarge],
            ..Quota::default()
        };
        let set = set(vec![large, grid], 4);
        let got = draw(&set, all.clone());
        assert_eq!(got.drawn.len(), 4);
        assert_eq!(got.drawn[0].quota.as_deref(), Some("large"));
        assert_eq!(got.drawn[0].also, ["grid"]);
        assert!(got.short.is_empty());
        // The order of the manifest does not matter.
        all.reverse();
        assert_eq!(shas(&got), shas(&draw(&set, all)));
    }

    #[test]
    fn a_maker_counts_once_and_a_short_stratum_is_reported() {
        let all = vec![
            cand("a", "m", Part::Discrete, 3),
            cand("b", "m", Part::Discrete, 3),
        ];
        let q = Quota {
            name: "discrete".into(),
            count: 2,
            part: vec![Part::Discrete],
            ..Quota::default()
        };
        let got = draw(&set(vec![q], 5), all);
        assert_eq!(got.drawn.len(), 1);
        assert_eq!(got.short, [("discrete".to_owned(), 1, 2)]);
    }

    #[test]
    fn paused_hosts_are_excluded_with_their_subdomains() {
        let hosts = ["lcsc.com".to_owned()];
        assert!(excluded("https://www.lcsc.com/a.pdf", &hosts));
        assert!(excluded("https://lcsc.com/a.pdf", &hosts));
        assert!(excluded("no url", &hosts));
        assert!(!excluded("https://notlcsc.com/a.pdf", &hosts));
    }

    #[test]
    fn held_out_rejected_and_long_documents_are_not_eligible() {
        let case = |sha: &str, split, pages| Case {
            doc: Document {
                pages,
                ..cand(sha, "m", Part::Discrete, 3).doc
            },
            split,
            truth: Truth::Silver(label::Silver {
                id: "kicad:X/Y".into(),
                manufacturer: "m".into(),
                mpn: "Y".into(),
                package: None,
                terminals: 3,
                pitch: None,
                pins: Vec::new(),
            }),
        };
        let cases = vec![
            case("ok", Split::Dev, 5),
            case("held", Split::HeldOut, 5),
            case("long", Split::Dev, 121),
            case("bad", Split::Dev, 5),
        ];
        let rejected = Rejected {
            document: vec![Rejection {
                sha256: "bad".into(),
                part: "Y".into(),
                reason: "reserved".into(),
            }],
        };
        let got = eligible(cases, &set(Vec::new(), 1), &[], &rejected);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].doc.sha256, "ok");
    }

    #[test]
    fn a_column_is_a_table_a_ring_a_drawing_and_silence_a_picture() {
        let doc = |at: &[(&str, f32, f32)]| PageText {
            pages: vec![Page {
                number: 1,
                width: 600.0,
                height: 800.0,
                lines: vec![Line {
                    text: String::new(),
                    bbox: [0.0; 4],
                    words: at
                        .iter()
                        .map(|&(t, x, y)| Word {
                            text: t.into(),
                            bbox: [x, y, x + 8.0, y + 8.0],
                        })
                        .chain((0..30).map(|i| Word {
                            text: "text".into(),
                            bbox: [i as f32, 700.0, i as f32, 700.0],
                        }))
                        .collect(),
                }],
            }],
            ocr: Vec::new(),
        };
        let pins: Vec<(String, String)> = [("1", "VCC"), ("2", "GND"), ("3", "OUT"), ("4", "IN")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .to_vec();
        let table = doc(&[
            ("1", 50.0, 100.0),
            ("VCC", 90.0, 100.0),
            ("2", 50.0, 120.0),
            ("GND", 90.0, 120.0),
            ("3", 50.0, 140.0),
            ("OUT", 90.0, 140.0),
            ("4", 50.0, 160.0),
            ("IN", 90.0, 160.0),
        ]);
        assert_eq!(where_pins(&table, &pins), Pins::Table);
        let drawing = doc(&[
            ("VCC", 50.0, 100.0),
            ("1", 90.0, 100.0),
            ("GND", 50.0, 120.0),
            ("2", 90.0, 120.0),
            ("3", 150.0, 120.0),
            ("OUT", 190.0, 120.0),
            ("4", 150.0, 100.0),
            ("IN", 190.0, 100.0),
        ]);
        assert_eq!(where_pins(&drawing, &pins), Pins::Drawing);
        assert_eq!(where_pins(&doc(&[]), &pins), Pins::Picture);
    }
}
