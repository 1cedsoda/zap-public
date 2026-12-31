//! `train-synthetic`: 3000 sheets to train on, more varied than the evaluation sets and never mixed with them
//! (`docs/parts/18-evaluation.typ`, "A larger and more varied training set").
//!
//! Style, class, language, length and damage are five shuffled lists, each from a stream of its own, so that none
//! tells anything about another. Two styles are kept for `synthetic-unseen`, a small set that shows what happens with a
//! house nobody has trained on.

mod parts;
mod prose;
mod sheet;
pub mod style;
mod tables;
mod words;

use crate::build::{parallel, pretty, write};
use crate::label::{Anchors, Meta, label};
use crate::names;
use crate::rng::Rng;
use crate::scan::{Recipe, scan};
use crate::typeset::{run, typeset, versions};
use crate::wear::Grade;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sheet::Wish;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use style::STYLES;
use words::Lang;
use zs_model::Hash;

/// Of these sets alone: the older sets keep the version their labels were made with.
pub const VERSION: &str = "zs-synth 3";
pub const TRAIN: &str = "train-synthetic";
pub const UNSEEN: &str = "synthetic-unseen";
pub const COUNT: usize = 3000;
const COUNT_UNSEEN: usize = 144;

/// Of 1000 sheets.
const LANGUAGES: [(Lang, usize); 5] = [
    (Lang::En, 420),
    (Lang::Zh, 180),
    (Lang::Bi, 130),
    (Lang::Ja, 140),
    (Lang::De, 130),
];
/// Pages wished for, from, to, of 1000 sheets. Most sheets of the `dev` split are short, and a few are manuals.
const LENGTHS: [(usize, usize, usize); 7] = [
    (1, 1, 70),
    (2, 3, 230),
    (4, 6, 250),
    (7, 12, 220),
    (13, 24, 140),
    (25, 45, 60),
    (46, 78, 30),
];
/// A fifth is worn.
const DAMAGE: [(Option<Grade>, usize); 4] = [
    (None, 800),
    (Some(Grade::Office), 110),
    (Some(Grade::Poor), 45),
    (Some(Grade::Photo), 45),
];

#[derive(Clone, Debug)]
pub struct Plan {
    pub id: String,
    pub set: &'static str,
    wish: Wish,
    wear: Option<Grade>,
}

/// `n` entries in the given proportions, in an order of their own.
fn dealt<T: Clone>(rng: &mut Rng, n: usize, of: &[(T, usize)]) -> Vec<T> {
    let total: usize = of.iter().map(|x| x.1).sum();
    let mut out = Vec::new();
    let mut sum = 0;
    for (x, k) in of {
        sum += k;
        while out.len() < n * sum / total {
            out.push(x.clone());
        }
    }
    rng.shuffle(&mut out);
    out
}

/// Trades styles between sheets until every class has met every style; chance alone leaves out one pair or another.
fn everywhere(styles: &mut [usize], classes: &[&str]) {
    let mut met: BTreeMap<(&str, usize), usize> = BTreeMap::new();
    for (c, s) in classes.iter().zip(&*styles) {
        *met.entry((c, *s)).or_default() += 1;
    }
    let all: BTreeSet<usize> = styles.iter().copied().collect();
    for (class, _) in parts::CLASSES {
        for s in &all {
            if met.contains_key(&(*class, *s)) {
                continue;
            }
            // Neither of the two may lose the only sheet of a pair.
            let spare = |i: &usize| met[&(classes[*i], styles[*i])] > 1;
            let give = (0..styles.len()).find(|i| classes[*i] == *class && spare(i));
            let take = (0..styles.len()).find(|i| styles[*i] == *s && spare(i));
            let (Some(i), Some(j)) = (give, take) else {
                continue;
            };
            for k in [i, j] {
                *met.get_mut(&(classes[k], styles[k])).expect("counted above") -= 1;
            }
            styles.swap(i, j);
            for k in [i, j] {
                *met.entry((classes[k], styles[k])).or_default() += 1;
            }
        }
    }
}

pub fn plan(seed: u64) -> Vec<Plan> {
    let mut out = Vec::new();
    for (set, prefix, count, reserved) in [
        (TRAIN, "train", COUNT, false),
        (UNSEEN, "unseen", COUNT_UNSEEN, true),
    ] {
        let of: Vec<(usize, usize)> = STYLES
            .iter()
            .enumerate()
            .filter(|(_, s)| s.reserved == reserved)
            .map(|(i, _)| (i, 1))
            .collect();
        let stream = |what: &str| Rng::stream(seed, &format!("{set}/{what}"));
        let mut styles = dealt(&mut stream("style"), count, &of);
        let classes = dealt(&mut stream("class"), count, parts::CLASSES);
        everywhere(&mut styles, &classes);
        let languages = dealt(&mut stream("language"), count, &LANGUAGES);
        let wear = dealt(&mut stream("damage"), count, &DAMAGE);
        let mut lengths = dealt(
            &mut stream("length"),
            count,
            &LENGTHS.map(|(a, b, k)| ((a, b), k)),
        );
        let mut rng = stream("pages");
        // Nobody writes sixty pages about a pin header: the longest sheets are those with registers.
        let digital = |i: usize| parts::digital(classes[i]);
        for i in 0..count {
            while lengths[i].0 > 24 && !digital(i) {
                let j = rng.below(count);
                if digital(j) && lengths[j].0 <= 24 {
                    lengths.swap(i, j);
                }
            }
        }
        for i in 0..count {
            let (a, b) = lengths[i];
            let wish = Wish {
                style: styles[i],
                class: classes[i],
                lang: languages[i],
                pages: rng.range(a as i64, b as i64) as usize,
            };
            out.push(Plan {
                id: format!("{prefix}-{:04}", i + 1),
                set,
                wish,
                wear: wear[i],
            });
        }
    }
    out
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub case: String,
    pub style: String,
    pub class: String,
    pub language: String,
    pub pages: usize,
    pub pins: usize,
    /// Facts placed by the typesetter, and those the finished PDF's words confirm once more.
    pub facts: usize,
    pub proved_in_pdf: usize,
    /// How often the sheet was drawn anew because a fact did not fit on its page.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub redrawn: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<Value>,
    pub sha256: String,
    pub label_sha256: String,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Entry {
    /// `none`, `scan`, `fax`, `poor` or `photo`.
    pub fn wear(&self) -> &str {
        match &self.damage {
            None => "none",
            Some(d) => match d["grade"].as_str().unwrap_or_default() {
                "office" if d["quality"].is_null() => "fax",
                "office" => "scan",
                other => other,
            },
        }
    }
}

const TRIES: usize = 5;

struct Out<'a> {
    seed: u64,
    work: &'a Path,
    docs: &'a Path,
    /// Where the labels of a set go: beside its manifest, or, of a partial run, beside the documents.
    labels: &'a (dyn Fn(&str) -> PathBuf + Sync),
}

fn once(p: &Plan, o: &Out, attempt: usize) -> Result<Entry, String> {
    let name = if attempt == 0 {
        p.id.clone()
    } else {
        format!("{}/{attempt}", p.id)
    };
    let mut case = sheet::make(o.seed, &name, &p.wish);
    let dir = o.work.join(&p.id);
    let set = typeset(&dir, &mut case.doc)?;
    let (mut pdf, mut spots) = (set.pdf, set.spots);
    let mut recipe: Option<Recipe> = None;
    if let Some(grade) = p.wear {
        let sizes: Vec<(f64, f64)> = zs_extract::text_pages(&pdf)?
            .pages
            .iter()
            .map(|q| (f64::from(q.width), f64::from(q.height)))
            .collect();
        let mut rng = Rng::stream(o.seed, &format!("scan/{name}"));
        let least = if p.wish.class.starts_with("microcontroller") {
            200
        } else {
            150
        };
        let s = scan(&dir, &pdf, &sizes, &spots, least, grade, &mut rng)?;
        (pdf, spots, recipe) = (s.pdf, s.spots, Some(s.recipe));
    }
    let sha256 = Hash::of(&pdf).hex().to_owned();
    let meta = Meta {
        case: &p.id,
        sha256: sha256.clone(),
        pages: set.pages,
        seed: o.seed,
    };
    let l = label(&case, &Anchors::new(&spots, &set.marks), &meta)?;
    let text = pretty(&l);
    write(&o.docs.join(p.set).join(format!("{}.pdf", p.id)), &pdf)?;
    write(&(o.labels)(p.set).join(format!("{}.json", p.id)), text.as_bytes())?;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(Entry {
        case: p.id.clone(),
        style: STYLES[p.wish.style].name.into(),
        class: p.wish.class.into(),
        language: p.wish.lang.name().into(),
        pages: set.pages,
        pins: case.part.variants[0].pins.len(),
        facts: spots.len(),
        proved_in_pdf: if recipe.is_some() { 0 } else { set.proved },
        redrawn: attempt,
        damage: recipe
            .map(|r| serde_json::to_value(r).map_err(|e| e.to_string()))
            .transpose()?,
        sha256,
        label_sha256: Hash::of(text.as_bytes()).hex().to_owned(),
    })
}

fn one(p: &Plan, o: &Out) -> Result<(Entry, Vec<String>), String> {
    let mut why = Vec::new();
    for attempt in 0..TRIES {
        match once(p, o, attempt) {
            Ok(e) => return Ok((e, why)),
            Err(e) => why.push(format!(
                "{} ({}, {}, {}): {e}",
                p.id,
                STYLES[p.wish.style].name,
                p.wish.class,
                p.wish.lang.name()
            )),
        }
    }
    Err(why.join("\n"))
}

fn fonts() -> Result<(), String> {
    let have = String::from_utf8_lossy(&run(Command::new("typst").arg("fonts"))?).into_owned();
    match style::families()
        .iter()
        .find(|f| !have.lines().any(|l| l.trim() == **f))
    {
        Some(f) => Err(format!("the font {f} is not installed")),
        None => Ok(()),
    }
}

type Key = fn(&Entry) -> &str;

/// Number of sheets per value of `key`.
fn spread(e: &[Entry], key: Key) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for x in e {
        *m.entry(key(x).to_owned()).or_insert(0) += 1;
    }
    m
}

/// Where the labels of a whole set go. Those of the training sheets are too many for Git: the manifest there has their
/// hashes and the seed that makes them again.
pub fn labels(docs: &Path, data: &Path, set: &str) -> PathBuf {
    if set == TRAIN {
        docs.join(format!("{set}-labels"))
    } else {
        data.join(set)
    }
}
pub fn manifest(data: &Path, set: &str) -> PathBuf {
    data.join(set).join("manifest/manifest.json")
}

/// What the manifest says of each sheet.
pub fn entries(data: &Path, set: &str) -> Result<Vec<Entry>, String> {
    #[derive(Deserialize)]
    struct Manifest {
        documents: Vec<Entry>,
    }
    let p = manifest(data, set);
    let text = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let m: Manifest = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(m.documents)
}

pub fn build(
    seed: u64,
    docs: &Path,
    data: &Path,
    only: Option<&str>,
    count: Option<usize>,
) -> Result<(), String> {
    let typesetter = versions()?;
    fonts()?;
    let all = plan(seed);
    let mut cases = all.clone();
    if let Some(x) = only {
        let has = |p: &Plan| {
            p.id.contains(x) || STYLES[p.wish.style].name == x || p.wish.class == x || p.wish.lang.name() == x
        };
        cases.retain(has);
    }
    cases.truncate(count.unwrap_or(usize::MAX));
    if cases.is_empty() {
        return Err(format!("no sheet matches {:?}", only.unwrap_or_default()));
    }
    let work = docs.join(format!("work-{}", std::process::id()));
    let partial = only.is_some() || count.is_some();
    let labels = |set: &str| {
        if partial {
            docs.join(format!("{set}-labels"))
        } else {
            self::labels(docs, data, set)
        }
    };
    let o = Out {
        seed,
        work: &work,
        docs,
        labels: &labels,
    };
    let made = parallel(&cases, |p| one(p, &o));
    let (mut done, mut redrawn, mut errors): (Vec<Entry>, Vec<String>, Vec<String>) =
        (vec![], vec![], vec![]);
    for m in made {
        match m {
            Ok((e, why)) => {
                done.push(e);
                redrawn.extend(why);
            }
            Err(e) => errors.push(e),
        }
    }
    for r in &redrawn {
        eprintln!("drawn anew: {r}");
    }
    if !errors.is_empty() {
        return Err(format!(
            "{} of {} cases failed, their files are in {}\n{}",
            errors.len(),
            cases.len(),
            work.display(),
            errors.join("\n")
        ));
    }
    std::fs::remove_dir_all(&work).ok();
    if let Some(k) = crate::build::kicad() {
        let known = names::known_numbers(&k).map_err(|e| e.to_string())?;
        for m in STYLES.iter().flat_map(|s| &s.makers) {
            if names::exists(&known, m.prefix) {
                return Err(format!("numbers of the KiCad library start with {}", m.prefix));
            }
        }
    }
    println!(
        "{} documents, {} pages, {} facts, {} drawn anew",
        done.len(),
        done.iter().map(|e| e.pages).sum::<usize>(),
        done.iter().map(|e| e.facts).sum::<usize>(),
        redrawn.len()
    );
    let keys: [(&str, Key); 4] = [
        ("style", |e| &e.style),
        ("class", |e| &e.class),
        ("language", |e| &e.language),
        ("damage", Entry::wear),
    ];
    if partial {
        for e in &done {
            println!(
                "{} {} {} {} {} {}",
                e.case,
                e.style,
                e.class,
                e.language,
                e.wear(),
                e.pages
            );
        }
        return Ok(());
    }
    for set in [TRAIN, UNSEEN] {
        let ids: BTreeSet<&str> = all
            .iter()
            .filter(|p| p.set == set)
            .map(|p| p.id.as_str())
            .collect();
        let of: Vec<Entry> = done
            .iter()
            .filter(|e| ids.contains(e.case.as_str()))
            .cloned()
            .collect();
        let shares: BTreeMap<&str, BTreeMap<String, usize>> =
            keys.iter().map(|(n, k)| (*n, spread(&of, *k))).collect();
        println!(
            "{set}: {}",
            serde_json::to_string(&shares).map_err(|e| e.to_string())?
        );
        let m = json!({"generator": VERSION, "seed": seed, "typesetter": typesetter, "label_origin": "synthetic", "unverified_terms": words::unverified(), "spread": shares, "documents": of});
        write(&manifest(data, set), pretty(&m).as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reserved_style_is_never_trained_on() {
        for p in plan(1) {
            assert_eq!(STYLES[p.wish.style].reserved, p.set == UNSEEN, "{}", p.id);
        }
    }

    #[test]
    fn style_tells_nothing_about_class_language_or_damage() {
        let all: Vec<Plan> = plan(1).into_iter().filter(|p| p.set == TRAIN).collect();
        assert_eq!(all.len(), COUNT);
        assert_eq!(
            all.iter().map(|p| p.id.as_str()).collect::<BTreeSet<_>>().len(),
            COUNT
        );
        let mut pairs: BTreeMap<(usize, &str), usize> = BTreeMap::new();
        let mut worn: BTreeMap<usize, usize> = BTreeMap::new();
        for p in &all {
            *pairs.entry((p.wish.style, p.wish.lang.name())).or_default() += 1;
            *worn.entry(p.wish.style).or_default() += usize::from(p.wear.is_some());
        }
        // Twelve styles and five languages: every pair occurs, and none much more often than chance.
        assert_eq!(pairs.len(), 60);
        assert!(worn.values().all(|n| (28..=75).contains(n)), "{worn:?}");
        assert_eq!(all.iter().filter(|p| p.wear.is_some()).count(), 600);
        let classes: BTreeSet<(usize, &str)> = all.iter().map(|p| (p.wish.style, p.wish.class)).collect();
        assert_eq!(classes.len(), 12 * parts::CLASSES.len());
        let unseen: Vec<Plan> = plan(1).into_iter().filter(|p| p.set == UNSEEN).collect();
        for (c, _) in parts::CLASSES {
            let of = unseen.iter().filter(|p| p.wish.class == *c);
            let styles: BTreeSet<usize> = of.map(|p| p.wish.style).collect();
            assert_eq!(styles.len(), 2, "{c}");
        }
    }

    #[test]
    fn a_sheet_is_the_same_twice() {
        let d = tempfile::tempdir().unwrap();
        let p = plan(1)
            .into_iter()
            .find(|p| p.wish.class == "crystal_resonator_oscillator" && p.wish.pages < 4 && p.wear.is_none())
            .unwrap();
        let run = |n: &str| {
            let docs = d.path().join(n);
            one(
                &p,
                &Out {
                    seed: 1,
                    work: &d.path().join("w"),
                    docs: &docs,
                    labels: &|set| docs.join(set),
                },
            )
            .unwrap()
            .0
        };
        let (a, b) = (run("a"), run("b"));
        assert_eq!((a.sha256, a.label_sha256), (b.sha256, b.label_sha256));
    }
}
