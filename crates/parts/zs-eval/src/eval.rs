//! Running the extractors over the sets and counting. Misses are kept for documents that may be tuned
//! on; of the held-out ones only counts leave this module.

use crate::docs::{Cache, Document};
use crate::judge::Judgements;
use crate::label::{
    Class, Silver, class, family, has_anode, kind, parsed, same_package, same_pin, same_pin_strict,
};
use crate::props::{PACKAGE, PITCH};
use crate::split::{Split, base, split};
use crate::values::{Stated, Verdict, judge};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use zs_extract::confidence::PINS;
use zs_extract::{Extraction, GoldEntry, Hint, Open, PageText, Tiers, extractors, merge, score};
use zs_identity::PackageName;
use zs_model::{Unit, Value};

/// What the extractors are told about the part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Run {
    /// The part number only.
    #[serde(rename = "mpn")]
    Mpn,
    /// And the pin count: the gold set's strict baseline.
    #[serde(rename = "count")]
    Count,
    /// And the package, as the engine passes what the store holds.
    #[serde(rename = "package")]
    Package,
}

pub const RUNS: [Run; 3] = [Run::Mpn, Run::Count, Run::Package];

impl Run {
    pub fn name(self) -> &'static str {
        match self {
            Run::Mpn => "mpn",
            Run::Count => "count",
            Run::Package => "package",
        }
    }
}

pub enum Truth {
    Gold(Box<GoldEntry>),
    Silver(Silver),
    /// What a distributor states about the part's values.
    Values(Stated),
}

pub struct Case {
    pub doc: Document,
    pub split: Split,
    pub truth: Truth,
}

impl Case {
    pub fn set(&self) -> &'static str {
        match (&self.truth, self.split) {
            (Truth::Gold(_), _) => "gold",
            (Truth::Values(_), Split::Dev) => "values_dev",
            (Truth::Values(_), Split::HeldOut) => "values_held_out",
            (_, Split::Dev) => "dev",
            (_, Split::HeldOut) => "held_out",
        }
    }

    pub fn id(&self) -> &str {
        &self.doc.part
    }

    fn package(&self) -> Option<&str> {
        match &self.truth {
            Truth::Gold(g) => Some(&g.package),
            Truth::Silver(s) => s.package.as_deref(),
            Truth::Values(s) => s.package.as_deref(),
        }
    }

    pub fn hint(&self, run: Run) -> Hint {
        let count = |p: &str| PackageName::parse(p).map(|k| k.leads());
        match (&self.truth, run) {
            (Truth::Gold(g), Run::Package) => Hint {
                mpn: g.mpn.clone(),
                package: g.store_package.clone(),
                pin_count: g.store_package.as_deref().and_then(terminals),
            },
            (Truth::Silver(s), Run::Package) => Hint {
                mpn: s.mpn.clone(),
                package: s.package.as_deref().and_then(parsed).map(|k| k.name()),
                pin_count: s.package.as_deref().and_then(count).or(Some(s.terminals)),
            },
            (Truth::Values(s), _) => Hint {
                mpn: s.mpn.clone(),
                package: s.package.clone(),
                pin_count: s.package.as_deref().and_then(count),
            },
            (Truth::Gold(g), _) => Hint {
                mpn: g.mpn.clone(),
                package: None,
                pin_count: (run == Run::Count).then(|| terminals(&g.package)).flatten(),
            },
            (Truth::Silver(s), _) => Hint {
                mpn: s.mpn.clone(),
                package: None,
                pin_count: (run == Run::Count).then_some(s.terminals),
            },
        }
    }
}

fn terminals(package: &str) -> Option<u32> {
    PackageName::parse(package)
        .map(|k| k.leads())
        .or_else(|| package.rsplit('-').next().and_then(|n| n.parse().ok()))
}

/// The cases of the manifest. A silver part that shares its base number with a gold one is dev: the
/// extractors were tuned on its sibling.
pub fn cases(
    docs: Vec<Document>,
    gold: Vec<GoldEntry>,
    silver: Vec<Silver>,
    values: Vec<(Document, Stated)>,
) -> Result<Vec<Case>, String> {
    let tuned: HashSet<String> = gold.iter().map(|g| base(&g.mpn)).collect();
    let shas: HashSet<String> = docs
        .iter()
        .filter(|d| d.part.starts_with("gold:"))
        .map(|d| d.sha256.clone())
        .collect();
    let mut gold: BTreeMap<String, GoldEntry> =
        gold.into_iter().map(|g| (format!("gold:{}", g.mpn), g)).collect();
    let mut silver: BTreeMap<String, Silver> = silver.into_iter().map(|s| (s.id.clone(), s)).collect();
    let mut out = Vec::new();
    for doc in docs {
        if let Some(g) = gold.remove(&doc.part) {
            out.push(Case {
                doc,
                split: Split::Dev,
                truth: Truth::Gold(Box::new(g)),
            });
        } else if let Some(s) = silver.remove(&doc.part) {
            if shas.contains(&doc.sha256) {
                continue;
            }
            let b = base(&s.mpn);
            out.push(Case {
                split: if tuned.contains(&b) {
                    Split::Dev
                } else {
                    split(&s.manufacturer, &b)
                },
                doc,
                truth: Truth::Silver(s),
            });
        } else {
            return Err(format!("no labels for {}", doc.part));
        }
    }
    if let Some(g) = gold.keys().next() {
        return Err(format!("{g} has no document in the manifest"));
    }
    for (doc, s) in values {
        let b = base(&s.mpn);
        out.push(Case {
            split: if tuned.contains(&b) || shas.contains(&doc.sha256) {
                Split::Dev
            } else {
                split(&doc.manufacturer, &b)
            },
            doc,
            truth: Truth::Values(s),
        });
    }
    Ok(out)
}

/// Correct and total per metric.
pub type Tally = BTreeMap<String, (usize, usize)>;

fn add(t: &mut Tally, metric: &str, ok: usize, n: usize) {
    if n > 0 {
        let e = t.entry(metric.to_owned()).or_default();
        e.0 += ok;
        e.1 += n;
    }
}

/// A metric with how often there was an answer and how often an answer was right: a wrong pinout on a
/// board costs more than none.
fn graded(t: &mut Tally, metric: &str, right: usize, answered: usize, n: usize) {
    add(t, metric, right, n);
    add(t, &format!("{metric}.answered"), answered, n);
    add(t, &format!("{metric}.precision"), right, answered);
}

/// Of the pinouts, those sure enough to stand without a review: how many of the answers, and how many of
/// them are right. Called when `pinouts` is counted.
fn standing(t: &mut Tally, got: &Extraction) {
    let Some(&(right, 1)) = t.get("pinouts") else {
        return;
    };
    if got.pins.is_empty() {
        return;
    }
    let stands = got.judged.get(PINS).is_some_and(|j| j.stands(PINS));
    add(t, "pinouts.standing", usize::from(stands), 1);
    if stands {
        add(t, "pinouts.standing.precision", right, 1);
    } else {
        add(t, "pinouts.proposed.precision", right, 1);
    }
}
fn sum(into: &mut Tally, from: &Tally) {
    for (m, (ok, n)) in from {
        add(into, m, *ok, *n);
    }
}

/// One wrong answer of a document that may be looked at.
#[derive(Clone, Debug, Serialize)]
pub struct Miss {
    pub id: String,
    pub metric: &'static str,
    pub class: &'static str,
    /// Pins for the pin metric, else 1.
    pub weight: usize,
    pub detail: String,
    /// The gold property a wrong value belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
}

fn first<'a>(got: &'a Extraction, prop: &str) -> Option<&'a zs_extract::Extracted> {
    got.values.iter().find(|v| v.property == prop)
}

fn millimetres(v: &Value) -> Option<f64> {
    match v {
        Value::Quantity {
            value,
            unit: Unit::Metre,
        } => Some(value * 1000.0),
        other => other.as_f64(),
    }
}

fn number(n: &str) -> String {
    n.split_whitespace().collect::<String>().to_uppercase()
}

pub fn score_silver(s: &Silver, got: &Extraction, scanned: bool) -> (Tally, Vec<Miss>) {
    let (mut t, mut misses) = (Tally::new(), Vec::new());
    let mut miss = |metric, class, weight, detail| {
        misses.push(Miss {
            id: s.id.clone(),
            metric,
            class,
            weight,
            detail,
            property: None,
        });
    };
    if !s.pins.is_empty() {
        let anode = has_anode(&s.pins);
        let (mut ok, mut strict, mut absent, mut wrong) = (0, 0, 0, Vec::new());
        for row in &s.pins {
            let mut rows = got
                .pins
                .iter()
                .filter(|p| number(&p.number) == number(&row[0]))
                .peekable();
            if rows.peek().is_none() {
                absent += 1;
                continue;
            }
            let names: Vec<&str> = rows.map(|p| p.name.as_str()).collect();
            strict += usize::from(names.iter().any(|n| same_pin_strict(&row[1], n)));
            if names.iter().any(|n| same_pin(&row[1..], n, anode)) {
                ok += 1;
            } else {
                wrong.push(format!("{} `{}` (got `{}`)", row[0], row[1], names.join("`, `")));
            }
        }
        let n = s.pins.len();
        graded(&mut t, "pins", ok, n - absent, n);
        add(&mut t, "pins_strict", strict, n);
        let answered = usize::from(!got.pins.is_empty());
        graded(&mut t, "pinouts", usize::from(ok == n), answered, 1);
        if ok < n {
            let class = if scanned {
                "scan without a text layer"
            } else if got.pins.is_empty() {
                "no pins found"
            } else if absent * 2 > n {
                "table of another variant or only part of it"
            } else if wrong.is_empty() {
                "some rows missing"
            } else if wrong.len() * 2 > n {
                "most names differ (other variant or wrong column)"
            } else {
                "single names differ"
            };
            let shown = wrong.join(", ");
            miss(
                "pins",
                class,
                n - ok,
                format!(
                    "{ok}/{n} right, {absent} without a row, {} got; {shown}",
                    got.pins.len()
                ),
            );
        }
    }
    standing(&mut t, got);
    let name = first(got, PACKAGE).and_then(|v| v.value.as_text());
    let mut package_ok = false;
    if let Some(want) = &s.package {
        let (w, g): (Option<Class>, Option<Class>) = (class(want), name.and_then(class));
        package_ok = parsed(want)
            .zip(name.and_then(parsed))
            .is_some_and(|(want, got)| same_package(&want, &got));
        let answered = usize::from(name.is_some());
        graded(&mut t, "package", usize::from(package_ok), answered, 1);
        add(&mut t, "package_family", usize::from(w.is_some() && w == g), 1);
        if !package_ok {
            let class = match (&w, &g) {
                _ if scanned => "scan without a text layer",
                (None, _) => "family the package grammar does not know",
                (_, None) => "no package found",
                (Some(w), Some(g)) if w == g => "right family and count, other outline",
                (Some(w), Some(g)) if w.family == g.family => "right family, other pin count",
                _ => "another package",
            };
            miss(
                PACKAGE,
                class,
                1,
                format!("want `{want}`, got `{}`", name.unwrap_or("none")),
            );
        }
        if let Some(w) = w.filter(|w| w.terminals > 0) {
            let same = g.is_some_and(|g| g.terminals == w.terminals);
            add(&mut t, "terminals", usize::from(same), 1);
        }
    }
    if let Some(want) = s.pitch {
        let v = first(got, PITCH);
        let mm = v.and_then(|v| millimetres(&v.value));
        let ok = mm.is_some_and(|mm| (mm - want).abs() <= 0.01 + 1e-9);
        graded(&mut t, "pitch", usize::from(ok), usize::from(mm.is_some()), 1);
        if !ok {
            let class = match mm {
                _ if scanned => "scan without a text layer",
                None => "no pitch found",
                Some(_) if !package_ok => "pitch of the wrong package",
                Some(_) => "wrong pitch for the right package",
            };
            miss(
                PITCH,
                class,
                1,
                format!(
                    "want {want} mm, got {} ({})",
                    mm.map_or("none".into(), |m| format!("{m:.3} mm")),
                    v.map_or("", |v| v.text.as_str())
                ),
            );
        }
    }
    (t, misses)
}

fn score_gold(g: &GoldEntry, got: &Extraction) -> (Tally, Vec<Miss>) {
    let (mut t, mut misses) = (Tally::new(), Vec::new());
    let s = score(got, g);
    let mut miss = |metric, weight, detail| {
        misses.push(Miss {
            id: format!("gold:{}", g.mpn),
            metric,
            class: "gold",
            weight,
            detail,
            property: None,
        });
    };
    if s.pins_total > 0 {
        let rows = |n: &str| got.pins.iter().any(|p| number(&p.number) == number(n));
        let answered = g.pins.iter().filter(|(n, _)| rows(n)).count();
        graded(&mut t, "pins", s.pins_correct, answered, s.pins_total);
        let all = usize::from(s.pins_correct == s.pins_total);
        graded(&mut t, "pinouts", all, usize::from(!got.pins.is_empty()), 1);
    }
    standing(&mut t, got);
    if s.pins_correct < s.pins_total {
        let wrong: Vec<String> = g
            .pins
            .iter()
            .filter(|(n, name)| {
                !got.pins
                    .iter()
                    .any(|p| number(&p.number) == number(n) && same_pin_strict(name, &p.name))
            })
            .map(|(n, name)| {
                let had = got.pins.iter().find(|p| number(&p.number) == number(n));
                format!("{n} `{name}` (got `{}`)", had.map_or("none", |p| p.name.as_str()))
            })
            .collect();
        miss("pins", s.pins_total - s.pins_correct, wrong.join(", "));
    }
    let answered = |p: &str| usize::from(first(got, p).is_some());
    graded(
        &mut t,
        "package",
        usize::from(s.package_correct),
        answered(PACKAGE),
        1,
    );
    if !s.package_correct {
        let had = first(got, PACKAGE).map_or("none".into(), |v| v.value.to_string());
        miss("package", 1, format!("want `{}`, got `{had}`", g.package));
    }
    if let Some(ok) = s.pitch_correct {
        graded(&mut t, "pitch", usize::from(ok), answered(PITCH), 1);
        if !ok {
            let had = first(got, PITCH).map_or("none".into(), |v| v.value.to_string());
            miss(
                "pitch",
                1,
                format!("want {} mm, got `{had}`", g.pitch.unwrap_or_default()),
            );
        }
    }
    for v in &g.values {
        let one = GoldEntry {
            values: vec![v.clone()],
            pins: Vec::new(),
            ..g.clone()
        };
        let right = score(got, &one).values_correct;
        for metric in ["values".to_owned(), format!("value:{}", v.0)] {
            graded(&mut t, &metric, right, answered(&v.0), 1);
        }
        if right == 0 {
            let had: Vec<String> = got
                .values
                .iter()
                .filter(|x| x.property == v.0)
                .map(|x| format!("`{}` (p. {}: {})", x.value, x.page, x.text))
                .collect();
            misses.push(Miss {
                id: format!("gold:{}", g.mpn),
                metric: "values",
                class: "gold",
                weight: 1,
                detail: format!("{}: want `{}`, got {}", v.0, v.1, had.join(", ")),
                property: Some(v.0.clone()),
            });
        }
    }
    (t, misses)
}

/// Distributor values: every property on its own, and `values` over those an extractor can read at all.
fn score_values(id: &str, s: &Stated, got: &Extraction) -> (Tally, Vec<Miss>) {
    let (mut t, mut misses) = (Tally::new(), Vec::new());
    let mut readable = Open::all().properties;
    readable.extend(zs_extract::DISCRETE_PROPERTIES.iter().map(|p| (*p).to_owned()));
    for (prop, want, conditions) in &s.values {
        let (verdict, at) = judge(prop, want, conditions, got);
        let (right, answered) = match verdict {
            Verdict::Unanswered => (0, 0),
            // Neither right nor wrong: the label cannot tell.
            Verdict::Undecided => {
                add(&mut t, "values.undecided", 1, 1);
                continue;
            }
            Verdict::Right => (1, 1),
            Verdict::Wrong => (0, 1),
        };
        graded(&mut t, &format!("value:{prop}"), right, answered, 1);
        if !readable.contains(prop) {
            continue;
        }
        graded(&mut t, "values", right, answered, 1);
        if right == 0 {
            let had = at.map(|i| &got.values[i]);
            misses.push(Miss {
                id: id.to_owned(),
                metric: "values",
                class: if had.is_some() {
                    "another value"
                } else {
                    "no value found"
                },
                weight: 1,
                detail: format!(
                    "{prop}: distributor `{want}`, got {}",
                    had.map_or("none".into(), |v| format!(
                        "`{}` (p. {}: {})",
                        v.value, v.page, v.text
                    ))
                ),
                property: Some(prop.clone()),
            });
        }
    }
    (t, misses)
}
/// All extractors on one document, OCR read only when a tier asks for it.
pub fn extract(cache: &Cache, sha: &str, doc: &mut PageText, hint: &Hint) -> Extraction {
    let mut tiers = Tiers::new(Open::all());
    let mut parts = Vec::new();
    for ex in extractors() {
        if !tiers.due(ex.as_ref()) {
            continue;
        }
        if ex.reads_ocr() && doc.ocr.is_empty() {
            match cache.ocr(sha, doc) {
                Ok(o) => doc.ocr = o,
                Err(e) => eprintln!("{}: {e}", hint.mpn),
            }
        }
        match tiers.extract(ex.as_ref(), doc, hint) {
            Some(Ok(x)) => parts.push(x),
            Some(Err(e)) => eprintln!("{} {}: {e}", hint.mpn, ex.name()),
            None => {}
        }
    }
    merge(parts)
}

#[derive(Default, Serialize)]
pub struct Results {
    /// Set to run to metric to (correct, total). `dev_raw` is dev before wrong labels were excluded:
    /// the number to compare `held_out` with, whose labels nobody looked at.
    pub sets: BTreeMap<&'static str, BTreeMap<&'static str, Tally>>,
    /// Dimension to group to set to metric, for the run with the pin count.
    pub groups: BTreeMap<&'static str, BTreeMap<String, BTreeMap<&'static str, Tally>>>,
    /// Set to number of documents.
    pub documents: BTreeMap<&'static str, usize>,
    /// Misses in gold and dev, by run.
    #[serde(skip)]
    pub misses: BTreeMap<&'static str, Vec<Miss>>,
    pub failed: Vec<String>,
    /// Distributor labels that agree with gold's hand-checked values, and those that do not.
    pub distributor_against_gold: (usize, Vec<String>),
    /// Set to dimension (`class`, `manufacturer`) to metric to the mean of the groups' percentages, for
    /// the run with the pin count.
    pub macros: BTreeMap<&'static str, BTreeMap<&'static str, BTreeMap<String, f64>>>,
}

type Scored = Vec<(Run, Tally, Tally, Vec<Miss>)>;

fn measure(cache: &Cache, case: &Case, judged: &Judgements) -> Result<Scored, String> {
    let sha = &case.doc.sha256;
    let mut doc = cache.text(sha)?;
    let letters: usize = doc
        .pages
        .iter()
        .flat_map(|p| &p.lines)
        .map(|l| l.text.len())
        .sum();
    let scanned = letters < 500;
    let mut out = Vec::new();
    for run in RUNS {
        // The distributor knows the package, so there is nothing to withhold.
        if matches!(case.truth, Truth::Values(_)) && run != Run::Package {
            continue;
        }
        let got = extract(cache, sha, &mut doc, &case.hint(run));
        out.push(match &case.truth {
            Truth::Gold(g) => {
                let (t, m) = score_gold(g, &got);
                (run, t.clone(), t, m)
            }
            Truth::Silver(s) => {
                let raw = score_silver(s, &got, scanned).0;
                let (t, m) = match judged.apply(s) {
                    Some(s) => score_silver(&s, &got, scanned),
                    None => (Tally::new(), Vec::new()),
                };
                (run, t, raw, m)
            }
            Truth::Values(s) => {
                let raw = score_values(case.id(), s, &got).0;
                let (t, m) = score_values(case.id(), &judged.apply_values(case.id(), s), &got);
                (run, t, raw, m)
            }
        });
    }
    Ok(out)
}

pub fn run(cache: &Cache, cases: &[Case], judged: &Judgements, jobs: usize) -> Results {
    let next = AtomicUsize::new(0);
    let slots: Mutex<Vec<Option<Result<Scored, String>>>> =
        Mutex::new((0..cases.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(case) = cases.get(i) else { break };
                    let r = measure(cache, case, judged);
                    slots.lock().expect("results")[i] = Some(r);
                }
            });
        }
    });
    let mut out = Results::default();
    for (case, slot) in cases.iter().zip(slots.into_inner().expect("results")) {
        let set = case.set();
        let scored = match slot {
            Some(Ok(s)) => s,
            Some(Err(e)) => {
                out.failed.push(format!("{}: {e}", case.id()));
                continue;
            }
            None => continue,
        };
        *out.documents.entry(set).or_default() += 1;
        for (run, tally, raw, misses) in scored {
            sum(
                out.sets.entry(set).or_default().entry(run.name()).or_default(),
                &tally,
            );
            let raw_set = match set {
                "dev" => Some("dev_raw"),
                "values_dev" => Some("values_dev_raw"),
                _ => None,
            };
            if let Some(raw_set) = raw_set {
                sum(
                    out.sets
                        .entry(raw_set)
                        .or_default()
                        .entry(run.name())
                        .or_default(),
                    &raw,
                );
            }
            if case.split == Split::Dev {
                out.misses.entry(run.name()).or_default().extend(misses);
            }
            if run == Run::Count && matches!(case.truth, Truth::Silver(_)) {
                for (dim, group) in [
                    ("class", kind(case.id(), case.package()).to_owned()),
                    ("manufacturer", case.doc.manufacturer.clone()),
                    ("language", case.doc.language.clone().unwrap_or("unknown".into())),
                    ("package family", family(case.package())),
                ] {
                    let g = out.groups.entry(dim).or_default().entry(group).or_default();
                    for (set, tally) in [(Some(set), &tally), (raw_set, &raw)] {
                        if let Some(set) = set {
                            let t = g.entry(set).or_default();
                            sum(t, tally);
                            add(t, "documents", 1, 1);
                        }
                    }
                }
            }
        }
    }
    out.macros = macros(&out.groups);
    out
}

/// A manufacturer with fewer parts is a coin toss that would weigh as much as TI.
const MIN_MAKER: usize = 3;

type Groups = BTreeMap<&'static str, BTreeMap<String, BTreeMap<&'static str, Tally>>>;
pub type Macros = BTreeMap<&'static str, BTreeMap<&'static str, BTreeMap<String, f64>>>;

/// The mean of the groups' percentages, so that each kind of part and each maker counts once.
fn macros(groups: &Groups) -> Macros {
    let mut out = Macros::new();
    for (dim, least) in [("class", 1), ("manufacturer", MIN_MAKER)] {
        let mut lists: BTreeMap<(&'static str, String), Vec<f64>> = BTreeMap::new();
        for sets in groups.get(dim).into_iter().flat_map(|g| g.values()) {
            for (set, t) in sets {
                if t.get("documents").is_none_or(|d| d.1 < least) {
                    continue;
                }
                for (metric, n) in t.iter().filter(|(m, _)| *m != "documents") {
                    let share = 100.0 * n.0 as f64 / n.1 as f64;
                    lists.entry((*set, metric.clone())).or_default().push(share);
                }
            }
        }
        for ((set, metric), l) in lists {
            let mean = l.iter().sum::<f64>() / l.len() as f64;
            let dims = out.entry(set).or_default();
            dims.entry(dim).or_default().insert(metric, mean);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_extract::{Extracted, PinRow};

    fn silver() -> Silver {
        Silver {
            id: "kicad:X/Y".into(),
            manufacturer: "m".into(),
            mpn: "AP2112K-3.3".into(),
            package: Some("SOT-23-5".into()),
            terminals: 5,
            pitch: Some(0.95),
            pins: [["1", "VIN"], ["2", "GND"], ["3", "~{EN}"]]
                .iter()
                .map(|r| r.iter().map(|s| (*s).to_owned()).collect())
                .collect(),
        }
    }

    fn got(pins: &[(&str, &str)], package: Option<&str>) -> Extraction {
        Extraction {
            pins: pins
                .iter()
                .map(|(n, name)| PinRow {
                    number: (*n).into(),
                    name: (*name).into(),
                    pin_type: None,
                    description: String::new(),
                    page: 1,
                    bbox: None,
                })
                .collect(),
            values: package
                .map(|p| Extracted {
                    property: PACKAGE.into(),
                    value: Value::text(p),
                    conditions: vec![],
                    page: 1,
                    bbox: None,
                    text: p.into(),
                    confidence: 1.0,
                })
                .into_iter()
                .collect(),
            ..Extraction::default()
        }
    }

    #[test]
    fn silver_scores_and_classes() {
        let (t, m) = score_silver(
            &silver(),
            &got(&[("1", "VIN"), ("2", "GND"), ("3", "EN#")], Some("SOT-25")),
            false,
        );
        assert_eq!((t["pins"], t["pinouts"], t["package"]), ((3, 3), (1, 1), (1, 1)));
        assert_eq!((t["pins_strict"], t["pitch"]), ((2, 3), (0, 1)));
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].class, "no pitch found");
        let (t, m) = score_silver(&silver(), &got(&[], Some("SOT-23-6")), false);
        assert_eq!((t["pins"], t["terminals"]), ((0, 3), (0, 1)));
        assert_eq!(m[0].class, "no pins found");
        assert_eq!(m[1].class, "right family, other pin count");
    }

    fn document(part: &str, sha: &str) -> Document {
        Document {
            sha256: sha.into(),
            url: String::new(),
            manufacturer: "m".into(),
            language: None,
            revision: None,
            date: None,
            pages: 1,
            part: part.into(),
        }
    }

    #[test]
    fn siblings_and_documents_of_the_gold_set_are_dev() {
        let gold = GoldEntry {
            mpn: "AP2112M-1.8".into(),
            lcsc: None,
            package: "SOIC-8".into(),
            pitch: None,
            source: None,
            store_package: None,
            pins: vec![],
            values: vec![],
        };
        // Whatever the hash says for these makers, the base number was tuned on.
        for maker in ["a", "b", "c", "d", "e", "f", "g", "h"] {
            let mut s = silver();
            s.manufacturer = maker.into();
            let c = cases(
                vec![document("gold:AP2112M-1.8", "1"), document("kicad:X/Y", "2")],
                vec![gold.clone()],
                vec![s],
                vec![],
            )
            .unwrap();
            assert_eq!(c[1].set(), "dev");
        }
        let same = cases(
            vec![document("gold:AP2112M-1.8", "1"), document("kicad:X/Y", "1")],
            vec![gold],
            vec![silver()],
            vec![],
        )
        .unwrap();
        assert_eq!(same.len(), 1);
    }

    #[test]
    fn each_run_tells_the_extractors_more() {
        let case = Case {
            doc: document("kicad:X/Y", "1"),
            split: Split::Dev,
            truth: Truth::Silver(silver()),
        };
        let h = |r| {
            let h = case.hint(r);
            (h.package, h.pin_count)
        };
        assert_eq!(h(Run::Mpn), (None, None));
        assert_eq!(h(Run::Count), (None, Some(5)));
        assert_eq!(h(Run::Package), (Some("SOT-23-5".into()), Some(5)));
    }
}
