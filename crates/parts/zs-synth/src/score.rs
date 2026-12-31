//! Today's extractors against the labels: a set where they are all right would be too easy.
//!
//! The comparison is stricter than `zs-eval`'s in one point: the word must be the sheet's own. The exposed pad is
//! left out, since the extractors do not claim to read it.

use crate::build::{CHECK, CHECK_LABELS, HARD, MAIN, parallel, plan};
use crate::train;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use zs_extract::{Cost, Extraction, Hint, Open, Tiers, extractors, merge, ocr_pages, text_pages};
use zs_identity::PackageName;
use zs_model::Value as Claim;

/// Right, answered, asked.
#[derive(Clone, Copy, Default)]
struct Count(usize, usize, usize);

impl Count {
    fn add(&mut self, answered: bool, right: bool) {
        self.0 += usize::from(right);
        self.1 += usize::from(answered);
        self.2 += 1;
    }
    fn show(self) -> String {
        if self.2 == 0 {
            return "–".into();
        }
        let of = |a: usize, b: usize| {
            if b == 0 { 0.0 } else { 100.0 * a as f64 / b as f64 }
        };
        format!("{:.0} ({:.0})", of(self.0, self.2), of(self.1, self.2))
    }
}

const METRICS: [&str; 6] = ["pins", "pinouts", "package", "pitch", "ratings", "ordering"];
type Tally = [Count; 6];

/// The functions of a name, without overbars, separators and the marks of an active-low name.
fn forms(name: &str) -> BTreeSet<String> {
    let plain = name.replace("~{", "").replace('}', "").replace(['−', '–'], "-");
    let clean = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '+' | '-'))
            .collect::<String>()
            .to_uppercase()
    };
    let mut out: BTreeSet<String> = plain
        .split(['/', ',', ' ', '('])
        .map(clean)
        .filter(|s| !s.is_empty())
        .collect();
    out.insert(clean(&plain));
    out
}

fn same_name(label: &str, got: &str) -> bool {
    let (want, have) = (forms(label), forms(got));
    let low = label.contains("~{");
    want.iter().any(|w| {
        have.contains(w) || low && (have.contains(&format!("N{w}")) || have.contains(&format!("{w}N")))
    })
}

/// The value or every defensible reading of an ambiguous fact.
fn readings(fact: &Value) -> Vec<&Value> {
    match fact.get("ambiguous").and_then(Value::as_array) {
        Some(a) => a.iter().collect(),
        None => fact.get("value").into_iter().collect(),
    }
}

/// What the page no longer shows is not asked.
fn unreadable(fact: &Value) -> bool {
    fact["unreadable"] == true
}
fn scale(unit: &str) -> f64 {
    match unit {
        "mA" | "mV" | "mW" | "mΩ" | "mm" => 1e-3,
        "µA" => 1e-6,
        _ => 1.0,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 + 0.005 * a.abs().max(b.abs())
}

fn numbers(c: &Claim) -> Vec<f64> {
    match c {
        Claim::Quantity { value, .. } => vec![*value],
        Claim::Range { min, max, .. } => [*min, *max].into_iter().flatten().collect(),
        Claim::Set { items } => items.iter().flat_map(numbers).collect(),
        _ => Vec::new(),
    }
}

fn extract(pdf: &[u8], hint: &Hint) -> Result<Extraction, String> {
    let mut doc = text_pages(pdf)?;
    let mut tiers = Tiers::new(Open::all());
    let mut parts = Vec::new();
    // Never the paid tier, whatever the environment holds.
    for ex in extractors().into_iter().filter(|e| e.cost() != Cost::Paid) {
        if !tiers.due(ex.as_ref()) {
            continue;
        }
        if ex.reads_ocr() && doc.ocr.is_empty() {
            doc.ocr = ocr_pages(pdf, &doc);
        }
        if let Some(x) = tiers.extract(ex.as_ref(), &doc, hint) {
            parts.push(x?);
        }
    }
    Ok(merge(parts))
}

fn judge(label: &Value, got: &Extraction, misses: &mut Vec<String>) -> Tally {
    let mut t = Tally::default();
    let l = &label["labels"];
    let case = label["case"].as_str().unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let have: BTreeMap<&str, &str> = got
        .pins
        .iter()
        .map(|p| (p.number.as_str(), p.name.as_str()))
        .collect();
    let leads = label["target"]["terminals"].as_u64().unwrap_or(0);
    let (mut all, mut asked) = (true, false);
    for p in l["pins"].as_array().into_iter().flatten() {
        let n = text(&p["number"]);
        if n == "EP"
            || n.parse::<u64>().is_ok_and(|n| n > leads)
            || unreadable(&p["name"])
            || p["name"]["not_stated"] == true
        {
            continue;
        }
        asked = true;
        let answer = have.get(n.as_str());
        let right = answer.is_some_and(|g| {
            readings(&p["name"])
                .iter()
                .any(|w| same_name(w.as_str().unwrap_or_default(), g))
        });
        t[0].add(answer.is_some(), right);
        all &= right;
        if answer.is_some() && !right {
            misses.push(format!(
                "{case} pin {n}: {:?}, label {}",
                answer.unwrap_or(&""),
                p["name"]
            ));
        }
    }
    if asked {
        t[1].add(!got.pins.is_empty(), all);
    }
    if asked && got.pins.is_empty() {
        misses.push(format!("{case}: no pins"));
    }

    let property = |id: &str| {
        got.values
            .iter()
            .filter(|v| v.property == id)
            .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
    };
    let printed = text(&label["target"]["package_as_printed"]);
    if let Some(want) = PackageName::parse(&printed) {
        let answer = property("package").and_then(|v| match &v.value {
            Claim::Text { text } => Some(text.clone()),
            _ => None,
        });
        let right = answer
            .as_deref()
            .and_then(PackageName::parse)
            .is_some_and(|g| g.agrees(&want) || g.family == want.family && g.terminals == want.terminals);
        t[2].add(answer.is_some(), right);
        if !right {
            misses.push(format!("{case} package: {answer:?}, label {printed}"));
        }
    }
    for d in l["package"]["dimensions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["meaning"] == "pitch" && !unreadable(&d["value"]))
    {
        let answer = property("pitch").and_then(|v| numbers(&v.value).first().copied());
        let right = answer.is_some_and(|a| {
            readings(&d["value"])
                .iter()
                .any(|w| w["nom"].as_f64().is_some_and(|n| (a * 1000.0 - n).abs() < 0.01))
        });
        t[3].add(answer.is_some(), right);
        if answer.is_some() && !right {
            misses.push(format!("{case} pitch: {answer:?}, label {}", d["value"]));
        }
    }
    for r in l["ratings"].as_array().into_iter().flatten() {
        if unreadable(&r["value"]) {
            continue;
        }
        let q = text(&r["quantity"]);
        let id = format!("{q}.{}", text(&r["basis"]));
        let typical = format!("{q}.typical");
        let of = |id: &str| {
            got.values
                .iter()
                .filter(|v| v.property == id)
                .flat_map(|v| numbers(&v.value))
                .collect::<Vec<f64>>()
        };
        let seen = [of(&id), of(&typical)].concat();
        let v = &r["value"]["value"];
        let k = scale(v["unit"].as_str().unwrap_or_default());
        let key = if v["max"].is_null() { "min" } else { "max" };
        // A rating may come as its magnitude: the schema keeps the sign out of P-channel and PNP limits.
        let right = v[key]
            .as_f64()
            .is_some_and(|w| seen.iter().any(|s| close(s.abs(), w.abs() * k)));
        t[4].add(!seen.is_empty(), right);
        if !seen.is_empty() && !right {
            misses.push(format!("{case} {id}: {seen:?}, label {v}"));
        }
    }
    let rows: BTreeSet<&str> = got.ordering.iter().map(|o| o.mpn.as_str()).collect();
    for o in l["ordering"].as_array().into_iter().flatten() {
        if unreadable(&o["number"]) {
            continue;
        }
        let n = text(&o["number"]["value"]);
        t[5].add(!rows.is_empty(), rows.contains(n.as_str()));
    }
    t
}

/// A sheet read twice: with number and pin count, and, where `twice`, with the package as well.
fn read(pdf: &Path, label: &Path, twice: bool) -> Result<(String, [Tally; 2], Vec<String>), String> {
    let l: Value = serde_json::from_slice(&std::fs::read(label).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let bytes = std::fs::read(pdf).map_err(|e| format!("{}: {e}", pdf.display()))?;
    let t = &l["target"];
    let count = t["terminals"].as_u64().map(|n| n as u32);
    let mut hint = Hint {
        mpn: t["part"].as_str().unwrap_or_default().into(),
        package: None,
        pin_count: count,
    };
    let mut misses = Vec::new();
    let a = judge(&l, &extract(&bytes, &hint)?, &mut misses);
    let b = if twice {
        hint.package = t["package_as_printed"]
            .as_str()
            .and_then(PackageName::parse)
            .map(|p| p.name());
        judge(&l, &extract(&bytes, &hint)?, &mut Vec::new())
    } else {
        Tally::default()
    };
    Ok((l["case"].as_str().unwrap_or_default().to_owned(), [a, b], misses))
}

type Groups = BTreeMap<String, (usize, [Tally; 2])>;

fn count(by: &mut Groups, group: String, t: &[Tally; 2]) {
    let e = by.entry(group).or_default();
    e.0 += 1;
    for (sum, one) in e.1.iter_mut().zip(t) {
        for (s, o) in sum.iter_mut().zip(one) {
            *s = Count(s.0 + o.0, s.1 + o.1, s.2 + o.2);
        }
    }
}

/// The training sheets and those of the reserved styles, by style, class, language, damage and length.
pub fn run_train(out: &Path, data: &Path, show: bool) -> Result<(), String> {
    println!(
        "Right of all asked in percent (answered in brackets). The extractor knows part number and pin count.\n"
    );
    for set in [train::TRAIN, train::UNSEEN] {
        let entries = train::entries(data, set)?;
        let done = parallel(&entries, |e| {
            let pdf = out.join(set).join(format!("{}.pdf", e.case));
            let label = train::labels(out, data, set).join(format!("{}.json", e.case));
            read(&pdf, &label, false).map(|(_, t, misses)| (t, misses))
        });
        let mut by = Groups::new();
        for (e, r) in entries.iter().zip(done) {
            let (t, misses) = r?;
            if show {
                for m in misses {
                    println!("{m}");
                }
            }
            let length = match e.pages {
                0..=3 => "pages 01–03",
                4..=12 => "pages 04–12",
                13..=30 => "pages 13–30",
                _ => "pages over 30",
            };
            for g in [
                "all".to_owned(),
                format!("style {}", e.style),
                format!("class {}", e.class),
                format!("language {}", e.language),
                format!("damage {}", e.wear()),
                length.to_owned(),
            ] {
                count(&mut by, g, &t);
            }
        }
        println!("## {set}\n");
        println!("| Group | Cases | {} |", METRICS.join(" | "));
        println!("|---|---|{}", "---|".repeat(METRICS.len()));
        for (g, (n, t)) in by {
            let cells: Vec<String> = t[0].iter().map(|c| c.show()).collect();
            println!("| {g} | {n} | {} |", cells.join(" | "));
        }
        println!();
    }
    Ok(())
}

pub fn run(out: &Path, labels: &Path, show: bool) -> Result<(), String> {
    // The plan of any seed has the same layouts under the same ids; only the scans' twins are drawn.
    let mut files: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (docs, answers) in [
        (MAIN, labels.join(MAIN)),
        (HARD, labels.join(HARD)),
        (CHECK, out.join(CHECK_LABELS)),
    ] {
        for e in std::fs::read_dir(&answers).map_err(|e| format!("{}: {e}", answers.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.extension().is_some_and(|x| x == "json") {
                let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                files.push((out.join(docs).join(format!("{name}.pdf")), p));
            }
        }
    }
    files.sort();
    let seed = std::fs::read(labels.join(MAIN).join("manifest/manifest.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|m| m["seed"].as_u64())
        .ok_or("no manifest beside the labels")?;
    let plans: BTreeMap<String, (String, &'static str)> = plan(seed)
        .into_iter()
        .map(|p| {
            let all = match (p.set, p.wear) {
                (HARD, _) => "~ all hard",
                (_, Some(_)) => "~ all scans",
                _ => "~ all typeset",
            };
            (p.id, (p.layout.to_owned(), all))
        })
        .collect();
    let mut by = Groups::new();
    for r in parallel(&files, |(pdf, label)| read(pdf, label, true)) {
        let (case, t, misses) = r?;
        if show {
            for m in misses {
                println!("{m}");
            }
        }
        let (layout, all) = plans.get(&case).cloned().unwrap_or_default();
        // The layout says little about a scan that no extractor reads.
        let own = (all != "~ all scans").then_some(layout);
        for g in own.into_iter().chain([all.to_owned()]) {
            count(&mut by, g, &t);
        }
    }
    println!(
        "Right of all asked in percent (answered in brackets). The extractor knows part number and pin count.\n`pinouts+`: it also knows the package.\n"
    );
    println!("| Layout | Cases | {} | pinouts+ |", METRICS.join(" | "));
    println!("|---|---|{}---|", "---|".repeat(METRICS.len()));
    for (g, (n, t)) in by {
        let cells: Vec<String> = t[0].iter().map(|c| c.show()).collect();
        println!(
            "| {} | {n} | {} | {} |",
            g.trim_start_matches("~ "),
            cells.join(" | "),
            t[1][1].show()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_one_pin() {
        assert!(same_name("~{RST}", "RST"));
        assert!(same_name("~{RST}", "nRST"));
        assert!(same_name("IN1−", "IN1-"));
        assert!(!same_name("IN1−", "IN1+"));
        assert!(!same_name("RST", "nRST"));
    }
}
