//! Value labels a distributor states: JLCPCB's attributes from the recorded answers of the loop, mapped
//! through `zs-schema`. They are supplier data and stay where they were recorded
//! (`~/.cache/zapsourcing/replay`): nothing here is written to the repository, only counts are.

use crate::docs::{Cache, Document};
use crate::split::{base, stable};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use zs_connect::providers::jlcpcb;
use zs_connect::replay::Recorded;
use zs_extract::{Extraction, GoldEntry};
use zs_identity::{PackageName, manufacturer_slug};
use zs_model::{Condition, Value};
use zs_overlap::{Agreement, compare};

/// What the distributor says about one part, by property id.
#[derive(Clone, Debug, PartialEq)]
pub struct Stated {
    pub mpn: String,
    pub package: Option<String>,
    pub values: Vec<(String, Value, Vec<Condition>)>,
}

/// The parts of a recorded set with a datasheet, one per document and base part number: fifty values of
/// one resistor series say the same thing about the extractors once.
pub fn load(set: &Path, cache: &mut Cache) -> Result<Vec<(Document, Stated)>, String> {
    let dir = set.join("answers");
    let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut lists: Vec<PathBuf> = Vec::new();
    let mut documents: HashMap<String, (String, PathBuf)> = HashMap::new();
    for meta in entries.filter_map(|e| e.ok().map(|e| e.path())) {
        if meta.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let text = std::fs::read_to_string(&meta).map_err(|e| format!("{}: {e}", meta.display()))?;
        let r: Recorded = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", meta.display()))?;
        let body = meta.with_extension("body");
        match (r.hash, r.method.as_str()) {
            (Some(_), "POST") if r.url.contains("jlcpcb.com") => lists.push(body),
            (Some(h), "GET") => {
                documents.insert(r.url, (h.hex().to_owned(), body));
            }
            _ => {}
        }
    }
    lists.sort();
    let mut out: BTreeMap<(u32, String), (Document, Stated)> = BTreeMap::new();
    let mut seen = HashSet::new();
    for list in lists {
        let text = std::fs::read_to_string(&list).map_err(|e| format!("{}: {e}", list.display()))?;
        let answer: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", list.display()))?;
        let items = answer
            .pointer("/data/componentPageInfo/list")
            .and_then(|l| l.as_array())
            .cloned()
            .unwrap_or_default();
        for (s, maker, url) in items.iter().filter_map(stated) {
            let Some((sha, path)) = documents.get(&url) else {
                continue;
            };
            if !starts_as_pdf(path) || !seen.insert((maker.clone(), s.mpn.clone())) {
                continue;
            }
            cache.add_source(sha, path);
            let part = format!("jlcpcb:{maker}/{}", s.mpn);
            let doc = Document {
                sha256: sha.clone(),
                url,
                manufacturer: maker,
                language: None,
                revision: None,
                date: None,
                pages: 0,
                part: part.clone(),
            };
            out.insert((stable(&part), part), (doc, s));
        }
    }
    let mut once = HashSet::new();
    Ok(out
        .into_values()
        .filter(|(d, s)| once.insert((d.sha256.clone(), base(&s.mpn))))
        .collect())
}

fn starts_as_pdf(path: &Path) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(1024).read_to_end(&mut head))
        .is_ok()
        && crate::collect::is_pdf(&head)
}

/// Part, manufacturer slug and datasheet URL of one search item. Only properties with a basis are kept:
/// free attributes are the distributor's own words, and the package has better labels.
fn stated(item: &serde_json::Value) -> Option<(Stated, String, String)> {
    let r = jlcpcb::record(item)?;
    let text = |p: &str| {
        r.facts
            .iter()
            .find(|f| f.property == p)
            .and_then(|f| f.value.as_text())
            .map(str::to_owned)
    };
    let category = text("category").unwrap_or_default();
    let amplifier = category.to_lowercase().contains("amplifier");
    let mut values: Vec<(String, Value, Vec<Condition>)> = Vec::new();
    for f in &r.facts {
        let electrical = zs_schema::get(&f.property).is_some_and(|d| d.basis.is_some());
        // An amplifier's `Output Current` is what it drives into a short, typically.
        let short_circuit = amplifier && f.property == "output_current.recommended";
        if electrical && !short_circuit && !values.iter().any(|v| v.0 == f.property) {
            values.push((f.property.clone(), f.value.clone(), f.conditions.clone()));
        }
    }
    let s = Stated {
        mpn: text("mpn")?,
        package: text("package_text")
            .and_then(|p| PackageName::parse(&p))
            .map(|p| p.name()),
        values,
    };
    let maker = manufacturer_slug(&text("manufacturer")?);
    (!s.values.is_empty()).then_some((s, maker, text("datasheet_url")?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Unanswered,
    Right,
    Wrong,
    /// Both speak of the property, under conditions or in a form that cannot be compared.
    Undecided,
}

/// The extractor's surest answer against the label. A second answer that happens to fit does not count:
/// a consumer gets one.
pub fn judge(
    property: &str,
    want: &Value,
    conditions: &[Condition],
    got: &Extraction,
) -> (Verdict, Option<usize>) {
    let mut best: Option<usize> = None;
    for (i, v) in got.values.iter().enumerate() {
        if v.property == property && best.is_none_or(|b| v.confidence > got.values[b].confidence) {
            best = Some(i);
        }
    }
    let Some(i) = best else {
        // The distributor's field says `Operating Temperature`, the basis is our mapping's. The same
        // value read as a maximum rating, or of the junction, is no gap the label can prove.
        let elsewhere = got.values.iter().position(|v| {
            v.property != property
                && similar(property, &v.property)
                && matches!(compare(property, want, &v.value), Agreement::Agree)
        });
        return match elsewhere {
            Some(i) => (Verdict::Undecided, Some(i)),
            None => (Verdict::Unanswered, None),
        };
    };
    let v = &got.values[i];
    let specified =
        zs_schema::get(property).is_none_or(|d| d.specified_by(conditions) && d.specified_by(&v.conditions));
    let verdict = match compare(property, want, &v.value) {
        Agreement::Agree | Agreement::Refine => Verdict::Right,
        Agreement::Conflict if specified => Verdict::Wrong,
        _ => Verdict::Undecided,
    };
    (verdict, Some(i))
}

/// The same quantity on another basis, or an operating temperature measured elsewhere.
fn similar(a: &str, b: &str) -> bool {
    let quantity = |p: &str| match p.split('.').next().unwrap_or_default() {
        "ambient_temperature" | "case_temperature" | "junction_temperature" => "temperature".into(),
        q => q.to_owned(),
    };
    quantity(a) == quantity(b)
}

/// The distributor against the hand-checked values of the same parts, which need no sampling: labels of
/// one property that agree and that contradict, and what the contradictions are about.
pub fn against_gold(labels: &[(Document, Stated)], gold: &[(Document, GoldEntry)]) -> (usize, Vec<String>) {
    let (mut agree, mut differ) = (0, Vec::new());
    for (doc, g) in gold {
        // Clones carry the same number: the document tells them apart.
        let own = |(d, s): &&(Document, Stated)| s.mpn == g.mpn && d.sha256 == doc.sha256;
        let Some((_, s)) = labels.iter().find(own) else {
            continue;
        };
        for (prop, said, _) in &s.values {
            let known: Vec<_> = g.values.iter().filter(|(p, _)| similar(prop, p)).collect();
            if known.is_empty() {
                continue;
            }
            let fits = |v: &Value| matches!(compare(prop, said, v), Agreement::Agree | Agreement::Refine);
            if known.iter().any(|(_, v)| fits(v)) {
                agree += 1;
            } else if known.iter().any(|(p, _)| p == prop) {
                differ.push(format!("{} {prop}", g.mpn));
            }
        }
    }
    (agree, differ)
}
#[cfg(test)]
mod tests {
    use super::*;
    use zs_extract::Extracted;
    use zs_model::Unit;

    fn volts(max: f64, confidence: f32) -> Extracted {
        Extracted {
            property: "supply_voltage.recommended".into(),
            value: Value::Range {
                min: Some(2.5),
                max: Some(max),
                unit: Unit::Volt,
            },
            conditions: vec![],
            page: 1,
            bbox: None,
            text: String::new(),
            confidence,
        }
    }

    #[test]
    fn the_surest_answer_is_the_one_that_counts() {
        let want = Value::Range {
            min: None,
            max: Some(6.0),
            unit: Unit::Volt,
        };
        let ask = |values: Vec<Extracted>| {
            let got = Extraction {
                values,
                ..Extraction::default()
            };
            judge("supply_voltage.recommended", &want, &[], &got).0
        };
        assert_eq!(ask(vec![]), Verdict::Unanswered);
        // The label states the upper end only.
        assert_eq!(ask(vec![volts(6.0, 0.9)]), Verdict::Right);
        assert_eq!(ask(vec![volts(6.0, 0.5), volts(5.0, 0.9)]), Verdict::Wrong);
        assert!(similar(
            "ambient_temperature.recommended",
            "junction_temperature.abs_max"
        ));
        assert!(!similar(
            "ambient_temperature.recommended",
            "storage_temperature.abs_max"
        ));
        assert!(!similar("supply_voltage.recommended", "output_voltage.nominal"));
    }

    #[test]
    fn a_recorded_item_becomes_labels() {
        let item = serde_json::json!({
            "componentCode": "C1", "componentModelEn": "XY1234-3.3", "componentBrandEn": "Example Semi",
            "componentSpecificationEn": "SOT-23-5", "componentTypeEn": "Regulators",
            "dataManualUrl": "https://example.com/a.pdf",
            "attributes": [
                {"attribute_name_en": "Voltage - Supply", "attribute_value_name": "6V"},
                {"attribute_name_en": "Output Voltage", "attribute_value_name": "3.3V"},
                {"attribute_name_en": "Features", "attribute_value_name": "Enable"}
            ]
        });
        let (s, maker, url) = stated(&item).unwrap();
        assert_eq!(
            (maker.as_str(), url.as_str()),
            ("example-semi", "https://example.com/a.pdf")
        );
        let ids: Vec<&str> = s.values.iter().map(|v| v.0.as_str()).collect();
        assert_eq!(ids, ["supply_voltage.recommended", "output_voltage.nominal"]);
    }
}
