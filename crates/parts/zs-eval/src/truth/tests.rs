//! The worked examples of the guideline are the fixtures: what the labellers are shown must hold.

use super::diff::{Choice, Decision, canonical, diff, merge};
use super::format::{LabelFile, Meaning};
use super::targets::{Ask, Asked, Case, Classes, Targets, sample, toml_file};
use super::validate::{Report, anchors, check, check_drawn};
use super::{norm, rights, sections, select, vocab};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use zs_extract::{Line, Page, PageText, Word};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../parts")
}

fn guideline() -> String {
    std::fs::read_to_string(root().join("data/truth/GUIDELINE.md")).unwrap()
}

fn made_up_targets() -> Targets {
    toml::from_str(include_str!("testdata/targets.toml")).unwrap()
}

/// Of the examples, in order.
const CLASSES: [&str; 5] = ["ic", "mosfet", "resistor", "relay", ""];

/// The label files of the guideline, as JSON.
fn examples() -> Vec<Value> {
    let text = guideline();
    let out: Vec<Value> = text
        .split("```json")
        .skip(1)
        .map(|b| serde_json::from_str(b.split("```").next().unwrap()).unwrap())
        .collect();
    assert_eq!(out.len(), CLASSES.len());
    out
}

fn file(v: &Value) -> LabelFile {
    serde_json::from_value(v.clone()).unwrap()
}

/// A document that says what the labels quote, where they say it stands.
fn document(v: &Value) -> PageText {
    let pages = v["document"]["pages"].as_u64().unwrap() as u32;
    let mut out = PageText {
        pages: (1..=pages)
            .map(|number| Page {
                number,
                width: 612.0,
                height: 792.0,
                lines: Vec::new(),
            })
            .collect(),
        ocr: Vec::new(),
    };
    let mut all = Vec::new();
    anchors("", &v["labels"], &mut all);
    for a in all {
        let Some(text) = a.text else { continue };
        let b = a.bbox.map(|x| x as f32);
        let line = Line {
            text: text.replace('…', " "),
            bbox: b,
            words: text
                .split_whitespace()
                .filter(|w| *w != "…")
                .enumerate()
                .map(|(i, w)| Word {
                    text: w.to_owned(),
                    bbox: [b[0] + i as f32, b[1], b[0] + i as f32 + 0.5, b[3]],
                })
                .collect(),
        };
        let page = &mut out.pages[a.page as usize - 1];
        if !page.lines.contains(&line) {
            page.lines.push(line);
        }
    }
    out
}

fn run(v: &Value, doc: &PageText) -> Report {
    check(&file(v), doc, None)
}

/// Exactly one error, and it says this.
fn one_error(v: &Value, doc: &PageText, what: &str) {
    let r = run(v, doc);
    assert!(
        r.errors.len() == 1 && r.errors[0].contains(what),
        "{what}: {:?}",
        r.errors
    );
}

#[test]
fn the_examples_of_the_guideline_are_valid() {
    let classes = Classes::load(&root()).unwrap();
    for (v, class) in examples().iter().zip(CLASSES) {
        let f = file(v);
        let case = Case {
            case: f.case.clone(),
            sha256: f.document.sha256.clone(),
            manufacturer: f.manufacturer.clone(),
            class: class.into(),
            category: None,
            target: f.target.clone(),
            page: 1,
            text: String::new(),
            numbering: Vec::new(),
        };
        let r = check(&f, &document(v), Some((&case, classes.asked(class).unwrap())));
        assert_eq!(r, Report::default());
        // Nothing is lost on the way through the types.
        let back: Value = serde_json::to_value(&f).unwrap();
        assert_eq!(file(&back), f);
    }
}

#[test]
fn the_guideline_names_every_quantity_that_is_asked() {
    let text = guideline();
    for (class, asked) in Classes::load(&root()).unwrap().class {
        for (q, bases) in asked {
            assert!(text.contains(&format!("`{q}`")), "{class}: {q}");
            assert!(vocab::rating(&q).is_some(), "{class}: zs-schema has no {q}");
            for b in bases {
                let b = serde_json::to_value(b).unwrap();
                let id = format!("{q}.{}", b.as_str().unwrap());
                // The three classes of the pilot keep the bases they were labelled with.
                let old = ["ic", "module", "connector", "passive"].contains(&class.as_str());
                assert!(old || zs_schema::get(&id).is_some(), "{class}: {id}");
            }
        }
    }
}

#[test]
fn every_category_has_known_classes_and_every_word_an_explanation() {
    #[derive(serde::Deserialize)]
    struct Words {
        quantity: std::collections::BTreeMap<String, String>,
        words: std::collections::BTreeMap<String, Vec<String>>,
    }
    let classes = Classes::load(&root()).unwrap();
    let all: std::collections::BTreeMap<String, std::collections::BTreeMap<String, toml::Value>> =
        toml_file(&root().join("data/truth/taxonomy.toml")).unwrap();
    let names: Vec<&String> = all.values().flat_map(|g| g.keys()).collect();
    assert_eq!(names.len(), 48);
    for n in names {
        let c = vocab::category(n).unwrap();
        assert_eq!(c.classes.is_empty(), !c.asks.contains(&Ask::Ratings), "{n}");
        for k in &c.classes {
            assert!(classes.class.contains_key(k), "{n}: {k}");
        }
    }
    let text = guideline();
    let file: toml::Value = toml_file(&root().join("data/truth/quantities.toml")).unwrap();
    let w = Words {
        quantity: file["quantity"].clone().try_into().unwrap(),
        words: file["words"].clone().try_into().unwrap(),
    };
    for q in w.quantity.keys().chain(&w.words["names"]) {
        assert!(text.contains(&format!("`{q}`")), "{q}");
    }
}

#[test]
fn units_are_compared_by_dimension() {
    for (a, b) in [("N·cm", "Ncm"), ("°C/W", "K/W"), ("mm²", "mm2"), ("µJ", "uJ")] {
        assert_eq!(vocab::unit(a), vocab::unit(b), "{a}");
        assert!(vocab::unit(a).is_some(), "{a}");
    }
    let span = |x: f64, unit: &str| json!({"min": null, "nom": x, "max": null, "unit": unit});
    let same = |a: Value, b: Value| canonical("value", Some(&a)) == canonical("value", Some(&b));
    assert!(same(span(60.0, "Ncm"), span(0.6, "N·m")));
    assert!(!same(span(60.0, "gf"), span(60.0, "g")));
    assert!(same(
        json!({"words": "Nickel Plated"}),
        json!({"words": "nickel plated"})
    ));
    let list = |a: f64, b: f64| json!({"list": [span(a, "V"), span(b, "V")]});
    assert!(same(list(72.0, 90.0), list(90.0, 72.0)));
    assert!(!same(list(72.0, 90.0), list(72.0, 91.0)));
}

#[test]
fn a_ratio_has_no_unit_and_a_voltage_has_one() {
    let mut v = examples().remove(0);
    let doc = document(&v);
    v["labels"]["ratings"][0]["value"]["value"]["unit"] = json!("");
    one_error(&v, &doc, "supply_voltage: no unit");
    v["labels"]["ratings"][0]["quantity"] = json!("turns_ratio");
    assert_eq!(run(&v, &doc).errors, Vec::<String>::new());
    v["labels"]["ratings"][0]["value"]["value"]["unit"] = json!("A");
    assert_eq!(
        run(&v, &doc).notes,
        ["ratings/turns_ratio: \"A\" is no unit of this quantity"]
    );
}

#[test]
fn the_newer_sections_are_checked() {
    let all = examples();
    let mut v = all[2].clone();
    let doc = document(&v);
    v["labels"]["codes"]["positions"][2]["code"] = json!("F");
    one_error(&v, &doc, "the positions make");
    let mut v = all[2].clone();
    v["labels"].as_object_mut().unwrap().remove("codes");
    one_error(&v, &doc, "codes: asked and missing");
    let mut v = all[2].clone();
    v["labels"]["table"][0]["rows"][0]["cells"][1]["value"]["unit"] = json!("A");
    one_error(&v, &doc, "\"A\" is no unit of this quantity");
    let mut v = all[2].clone();
    v["labels"]["table"][0]["rows"][1]["key"] = json!("0603");
    one_error(&v, &doc, "is empty or twice");
    let mut v = all[3].clone();
    let doc = document(&v);
    v["labels"]["contacts"]["positions"][1]["joined"]["value"] = json!([["4", "9"]]);
    one_error(&v, &doc, "no terminal 9");
    let mut v = all[3].clone();
    v["labels"]["nodes"][0]["roles"][0]["role"] = json!("gate");
    one_error(&v, &doc, "coil has no role gate");
    let mut v = all[3].clone();
    v["class"] = json!("ic");
    one_error(&v, &doc, "ic is no class of relay_contactor");
    let mut v = all[4].clone();
    let doc = document(&v);
    v["labels"]["mechanical"][0]["on"] = json!("bolt");
    one_error(&v, &doc, "no node bolt");
    let mut v = all[4].clone();
    v["labels"]["mechanical"][0]["quantity"] = json!("colouring");
    one_error(&v, &doc, "is no mechanical quantity");
    let mut v = all[4].clone();
    v["labels"]["mechanical_pages"] = json!([]);
    let r = run(&v, &doc);
    assert!(r.errors.iter().all(|e| e.starts_with("mechanical_pages")));
}

#[test]
fn a_part_of_the_cells_is_the_drawn_part() {
    let case = "example-kr0805";
    let drawn = sections::draw_of(case, &["p1-1:4:1=15".into()]).unwrap();
    assert_eq!(drawn.len(), 40);
    assert_ne!(
        drawn,
        sections::draw_of("another", &["p1-1:4:1=15".into()]).unwrap()
    );
    assert_eq!(sections::draw_of(case, &["p1-1:4:1=3".into()]).unwrap().len(), 12);
    assert!(sections::draw_of(case, &["p1-1:4".into()]).is_err());
    let mut v = examples().remove(2);
    let cell = v["labels"]["table"][0]["rows"][0]["cells"][0].clone();
    let rows: Vec<Value> = (1..=15)
        .map(|row| {
            let cells: Vec<Value> = (1..=4)
                .map(|c| {
                    if drawn.contains(&format!("p1-1|1|{row}|{c}")) {
                        json!({"not_stated": true})
                    } else {
                        Value::Null
                    }
                })
                .collect();
            json!({"key": format!("size {row}"), "at": [1, row], "cells": cells})
        })
        .collect();
    v["labels"]["table"][0]["rows"] = json!(rows);
    v["labels"]["table"][0]["complete"] = json!(false);
    let doc = document(&v);
    one_error(&v, &doc, "needs the extent");
    v["labels"]["table"][0]["extent"] = json!([{"page": 1, "rows": 15}]);
    assert_eq!(run(&v, &doc), Report::default());
    let free = rows
        .iter()
        .position(|r| r["cells"][0].is_null())
        .expect("a cell that was not drawn");
    v["labels"]["table"][0]["rows"][free]["cells"][0] = cell;
    let doc = document(&v);
    one_error(&v, &doc, "1 cells are labelled that were not drawn");
}

#[test]
fn a_sheet_may_leave_the_pinout_out() {
    let mut v = examples().remove(0);
    let doc = document(&v);
    v["labels"]["pins_not_stated"] = json!(true);
    one_error(&v, &doc, "pins_not_stated says there are none");
    v["labels"]["pins"] = json!([]);
    assert_eq!(run(&v, &doc), Report::default());
}

#[test]
fn differences_in_the_newer_sections_are_found_and_merged() {
    let all = examples();
    for (a, places) in [
        (
            &all[2],
            vec![
                ("table/0/rows/1/cells/0/value/nom", "table/p1-1/rows/0805/cells/1"),
                ("codes/positions/2/meaning", "codes/positions/3/meaning"),
            ],
        ),
        (
            &all[3],
            vec![
                (
                    "contacts/positions/1/returns",
                    "contacts/positions/energised/returns",
                ),
                (
                    "nodes/2/roles/0/terminals/value",
                    "nodes/contact-2/roles/common/terminals",
                ),
            ],
        ),
        (
            &all[4],
            vec![("mechanical/3/value/value/nom", "mechanical/width/value")],
        ),
    ] {
        let same = diff(&file(a), &file(a)).unwrap();
        assert!(same.0.is_empty());
        for (at, field) in places {
            let mut b = a.clone();
            let old = b["labels"].pointer_mut(&format!("/{at}")).unwrap();
            *old = match &*old {
                Value::Number(_) => json!(0.7),
                Value::Bool(_) => json!(false),
                Value::Array(_) => json!(["6"]),
                _ => json!("other"),
            };
            let (mut list, _) = diff(&file(a), &file(&b)).unwrap();
            assert_eq!(list.iter().map(|d| d.field.as_str()).collect::<Vec<_>>(), [field]);
            list[0].chosen = Some(Choice::A);
            list[0].by = "test".into();
            list[0].reason = "test".into();
            let merged = merge(&file(a), &file(&b), &list).unwrap();
            assert_eq!(merged.labels, file(a).labels);
            list[0].chosen = Some(Choice::B);
            let merged = merge(&file(a), &file(&b), &list).unwrap();
            assert_eq!(merged.labels, file(&b).labels);
        }
    }
    // A row that only one has, and the order of the rows.
    let mut b = all[4].clone();
    let rows = b["labels"]["mechanical"].as_array_mut().unwrap();
    rows.reverse();
    rows.remove(0);
    let (list, _) = diff(&file(&all[4]), &file(&b)).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].field, "mechanical/tightening_torque");
    assert!(list[0].b.is_none());
}

#[test]
fn a_misspelt_field_and_a_half_fact_are_refused_with_the_place() {
    let mut v = examples().remove(0);
    v["labels"]["pins"][0]["nmae"] = json!("x");
    let e = serde_json::from_value::<LabelFile>(v).unwrap_err();
    assert!(e.to_string().contains("nmae"), "{e}");
    let mut v = examples().remove(0);
    v["labels"]["pins"][0]["name"] = json!({"value": "VIN", "page": 2});
    let e = serde_json::from_value::<LabelFile>(v).unwrap_err();
    assert!(e.to_string().contains("bbox"), "{e}");
    let mut v = examples().remove(0);
    v["labels"]["land_pattern"] = json!({"not_stated": false});
    assert!(serde_json::from_value::<LabelFile>(v).is_err());
}

#[test]
fn pin_numbers_are_unique_and_complete() {
    let base = examples().remove(0);
    let doc = document(&base);
    let mut v = base.clone();
    v["labels"]["pins"].as_array_mut().unwrap().remove(4);
    one_error(&v, &doc, "4 labelled, the package has 5");
    let mut v = base.clone();
    v["labels"]["pins"][4]["number"] = json!("4");
    let r = run(&v, &doc);
    assert!(r.errors.iter().any(|e| e.contains("number 4 twice")));
    // A lead left out of the outline keeps the count and leaves a gap: worth a look, no slip.
    let mut v = base;
    v["labels"]["pins"][4]["number"] = json!("6");
    let r = run(&v, &doc);
    assert!(r.errors.is_empty() && r.notes == ["pins: no number 5"], "{r:?}");
}

#[test]
fn a_numbered_exposed_pad_is_one_more_than_the_terminals() {
    let mut v = examples().remove(1);
    let doc = document(&v);
    v["labels"]["pins"][8]["number"] = json!("9");
    assert_eq!(run(&v, &doc), Report::default());
    v["labels"]["pins"][8]["number"] = json!("10");
    assert!(!run(&v, &doc).errors.is_empty());
}

#[test]
fn dimensions_hold_together() {
    let base = examples().remove(0);
    let doc = document(&base);
    let with = |i: usize, value: Value| {
        let mut v = base.clone();
        v["labels"]["package"]["dimensions"][i]["value"]["value"] = value;
        run(&v, &doc).errors
    };
    let span =
        |min: f64, nom: f64, max: f64, unit: &str| json!({"min": min, "nom": nom, "max": max, "unit": unit});
    // Three leads in a row at 1.9 mm do not fit a body of 3 mm.
    let e = with(6, span(1.9, 1.9, 1.9, "mm"));
    assert!(e.len() == 1 && e[0].contains("2 gaps"), "{e:?}");
    // With one side hidden nobody knows how long the body is.
    let mut worn = base.clone();
    let sizes = worn["labels"]["package"]["dimensions"].as_array_mut().unwrap();
    sizes[6]["value"]["value"] = span(1.9, 1.9, 1.9, "mm");
    let body = sizes.iter_mut().find(|d| d["meaning"] == "body_length").unwrap();
    body["value"] = json!({"unreadable": true, "page": body["value"]["page"], "bbox": body["value"]["bbox"]});
    assert!(run(&worn, &doc).errors.is_empty());
    // The same pitch in inches is fine.
    assert!(with(6, span(0.037, 0.037, 0.037, "inch")).is_empty());
    let e = with(3, span(3.0, 2.9, 2.8, "mm"));
    assert!(e.iter().any(|x| x.contains("ascending")), "{e:?}");
    let e = with(4, span(1.0, 1.1, 1.2, "mm"));
    assert!(e.iter().any(|x| x.contains("leads span")), "{e:?}");
    let e = with(1, span(1.5, 1.6, 1.7, "mm"));
    assert!(e.iter().any(|x| x.contains("Standoff")), "{e:?}");
    let e = with(1, span(0.0, 0.1, 0.15, "V"));
    assert!(e.iter().any(|x| x.contains("no unit of length")), "{e:?}");
}

#[test]
fn a_quotation_must_stand_in_its_box() {
    let base = examples().remove(0);
    let doc = document(&base);
    let name = |f: &dyn Fn(&mut Value)| {
        let mut v = base.clone();
        f(&mut v["labels"]["pins"][0]["name"]);
        v
    };
    let r = run(&name(&|n| n["page"] = json!(9)), &doc);
    assert!(r.errors.contains(&"pins/1/name: page 9 of 6".to_owned()), "{r:?}");
    one_error(
        &name(&|n| n["bbox"] = json!([60, 300, 800, 312])),
        &doc,
        "is not on page 2",
    );
    one_error(
        &name(&|n| n["bbox"] = json!([60, 600, 210, 612])),
        &doc,
        "but stands at",
    );
    one_error(&name(&|n| n["text"] = json!("1 … VOUT5")), &doc, "which reads");
    // A slip between value and quotation is no error: `BSC` or a tolerance are not literal either.
    let r = run(&name(&|n| n["value"] = json!("VDD")), &doc);
    assert!(r.errors.is_empty() && r.notes.len() == 1, "{r:?}");
    // The page list has to hold the page.
    let mut v = base.clone();
    v["labels"]["rating_pages"] = json!([]);
    assert!(run(&v, &doc).errors.iter().all(|e| e.contains("rating_pages")));
}

#[test]
fn a_picture_is_reported_and_not_failed() {
    let v = examples().remove(1);
    let mut doc = document(&v);
    doc.pages[2].lines.clear();
    let r = run(&v, &doc);
    assert!(r.errors.is_empty(), "{r:?}");
    assert_eq!(r.notes.len(), 7, "{r:?}");
    assert!(r.notes.iter().all(|n| n.contains("cannot be checked")));
}

#[test]
fn a_word_elsewhere_is_no_proof_against_a_picture() {
    let mut v = examples().remove(0);
    let doc = document(&v);
    v["labels"]["pins"][0]["name"]["bbox"] = json!([60, 600, 210, 612]);
    let f = file(&v);
    // Blank paper: the box is wrong. Something drawn: nobody can tell from the text.
    assert_eq!(check(&f, &doc, None).errors.len(), 1);
    let r = check_drawn(&f, &doc, None, &|page, _| page == 2);
    assert!(r.errors.is_empty() && r.notes.len() == 1, "{r:?}");
    assert!(r.notes[0].contains("has a picture there"));
    // Where the text layer does have words, they decide, picture or not.
    v["labels"]["pins"][0]["name"]["bbox"] = json!([60, 356, 210, 368]);
    let r = check_drawn(&file(&v), &doc, None, &|_, _| true);
    assert_eq!(r.errors.len(), 1, "{r:?}");
}

#[test]
fn a_partial_label_need_not_be_complete() {
    let mut v = examples().remove(0);
    let doc = document(&v);
    v["labels"]["pins"].as_array_mut().unwrap().truncate(2);
    v["labels"]["pins_complete"] = json!(false);
    v["labels"]["pins_sampled"] = json!(["1", "2"]);
    assert!(!run(&v, &doc).errors.is_empty());
    v["provenance"]["remarks"] = json!(["partial: pins"]);
    assert_eq!(run(&v, &doc), Report::default());
    v["labels"]["pins"][1]["number"] = json!("1");
    one_error(&v, &doc, "number 1 twice");
}

#[test]
fn every_rating_that_is_asked_has_a_label_and_no_other() {
    let mut v = examples().remove(0);
    v["labels"]["ratings"][2]["quantity"] = json!("humidity");
    let f = file(&v);
    let classes = Classes::load(&root()).unwrap();
    let case = Case {
        case: f.case.clone(),
        sha256: f.document.sha256.clone(),
        manufacturer: String::new(),
        class: "ic".into(),
        category: None,
        target: f.target.clone(),
        page: 1,
        text: String::new(),
        numbering: Vec::new(),
    };
    let asked: &Asked = classes.asked("ic").unwrap();
    let r = check(&f, &document(&v), Some((&case, asked)));
    assert_eq!(r.errors.len(), 2, "{r:?}");
    assert!(r.errors[0].contains("ambient_temperature") && r.errors[1].contains("humidity"));
}

#[test]
fn large_parts_are_sampled_by_the_case_id() {
    let targets: Targets = made_up_targets();
    let bga = targets.get("example-large-bga").unwrap();
    let drawn = bga.sample().unwrap().unwrap();
    assert_eq!(drawn.len(), 40);
    assert_eq!(drawn, sample(&bga.numbers().unwrap(), &bga.case));
    assert_ne!(drawn, sample(&bga.numbers().unwrap(), "another"));
    let small = targets.get("example-module").unwrap();
    assert_eq!(small.numbers().unwrap(), ["1", "2", "3", "5"]);
    assert_eq!(small.sample().unwrap(), None);
}

/// What was committed for the pilot fits together, without the documents.
#[test]
#[ignore = "needs labels that are not public: tools/data.py pull"]
fn the_pilot_has_ten_targets_from_ten_makers_with_a_record_each() {
    let targets: Targets = toml_file(&root().join("data/truth/pilot.toml")).unwrap();
    let strata: select::Strata = toml_file(&root().join("data/truth/strata.toml")).unwrap();
    let records: Vec<rights::Record> =
        crate::docs::read_lines(&root().join("data/truth/rights.jsonl")).unwrap();
    let classes = Classes::load(&root()).unwrap();
    assert_eq!(targets.case.len(), strata.set["pilot"].total);
    let mut makers: Vec<&str> = targets.case.iter().map(|c| c.manufacturer.as_str()).collect();
    makers.sort_unstable();
    makers.dedup();
    assert_eq!(makers.len(), 10);
    for c in &targets.case {
        classes.asked(&c.class).unwrap();
        c.numbers().unwrap();
        let r = records.iter().find(|r| r.sha256 == c.sha256).unwrap();
        assert!(!r.reserved() && !select::excluded(&r.url, &strata.exclude_hosts));
    }
}

#[test]
fn notation_is_no_difference() {
    let v = examples().remove(1);
    let mut w = v.clone();
    let l = &mut w["labels"];
    l["pins"].as_array_mut().unwrap().reverse();
    l["pins"][0]["type"] = Value::Null;
    l["pins"][0]["name"]["page"] = json!(2);
    // The ohm sign against the Greek letter.
    l["ratings"][7]["value"]["value"]["unit"] = json!("m\u{2126}");
    l["ratings"][0]["value"]["value"] = json!({"min": null, "typ": null, "max": 30000, "unit": "mV"});
    l["ratings"][2]["conditions"] = json!([{"name": "T_{C}", "value": "25 ℃", "unit": null}]);
    l["ratings"].as_array_mut().unwrap().swap(2, 3);
    let (list, agreement) = diff(&file(&v), &file(&w)).unwrap();
    assert!(list.is_empty(), "{list:?}");
    assert_eq!(agreement["pins.name"], (9, 9));
}

#[test]
fn length_and_width_of_a_grid_without_letters_are_no_difference() {
    let count = |symbol: Value, prefix: [&str; 3]| {
        let mut v = examples().remove(1);
        for i in 0..9 {
            v["labels"]["pins"][i]["number"] = json!(format!("{}{}", prefix[i / 3], i + 1));
        }
        let d = &mut v["labels"]["package"]["dimensions"];
        d[1]["symbol"] = symbol;
        d[1]["value"]["value"]["nom"] = json!(5.0);
        let mut w = v.clone();
        let d = &mut w["labels"]["package"]["dimensions"];
        d[1]["meaning"] = json!("body_width");
        d[2]["meaning"] = json!("body_length");
        diff(&file(&v), &file(&w)).unwrap().0.len()
    };
    assert_eq!(count(Value::Null, ["A", "B", "C"]), 0);
    assert_ne!(count(json!("D"), ["A", "B", "C"]), 0);
    assert_ne!(count(Value::Null, ["", "", ""]), 0);
}

#[test]
fn a_hidden_value_is_a_state_of_its_own() {
    let v = examples().remove(0);
    let mut hidden = v.clone();
    hidden["labels"]["package"]["dimensions"][0]["value"] =
        json!({"unreadable": true, "page": 5, "bbox": [60, 300, 300, 312]});
    // Its place is checked like any other; there is no quotation to look for.
    assert_eq!(run(&hidden, &document(&v)), Report::default());
    let mut elsewhere = hidden.clone();
    elsewhere["labels"]["package"]["dimensions"][0]["value"]["bbox"] = json!([62, 300, 290, 312]);
    let (list, _) = diff(&file(&hidden), &file(&elsewhere)).unwrap();
    assert!(list.is_empty());
    let (mut list, _) = diff(&file(&v), &file(&hidden)).unwrap();
    assert_eq!(list.len(), 1);
    decide(&mut list, &[Choice::B]);
    let m = merge(&file(&v), &file(&hidden), &list).unwrap();
    assert_eq!(m.labels, file(&hidden).labels);
    // It is neither a value nor the statement that there is none.
    let mut none = v.clone();
    none["labels"]["package"]["dimensions"][0]["value"] = json!({"not_stated": true});
    assert_eq!(diff(&file(&none), &file(&hidden)).unwrap().0.len(), 1);
    hidden["labels"]["package"]["dimensions"][0]["value"]["unreadable"] = json!(false);
    assert!(serde_json::from_value::<LabelFile>(hidden).is_err());
}

#[test]
fn the_full_stop_of_a_condition_is_no_difference() {
    let v = examples().remove(0);
    let with = |words: &str| {
        let mut w = v.clone();
        w["labels"]["ratings"][0]["conditions"] = json!([{"name": "note", "value": words, "unit": null}]);
        file(&w)
    };
    let (list, _) = diff(&with("Pulse test"), &with("Pulse test.")).unwrap();
    assert!(list.is_empty());
    let (list, _) = diff(&with("Pulse test"), &with("DC")).unwrap();
    assert_eq!(list.len(), 1);
}
fn changed() -> (LabelFile, LabelFile) {
    let v = examples().remove(0);
    let mut w = v.clone();
    let l = &mut w["labels"];
    l["pins"][2]["name"]["value"] = json!("SHDN");
    l["pins"][3]["function"] = json!({"not_stated": true});
    l["ratings"][0]["value"]["value"]["max"] = json!(6.0);
    l["ordering"] = json!([]);
    l["rating_pages"] = json!([3, 6]);
    (file(&v), file(&w))
}

#[test]
fn every_difference_is_listed_with_both_places() {
    let (a, b) = changed();
    let (list, agreement) = diff(&a, &b).unwrap();
    let fields: Vec<&str> = list.iter().map(|d| d.field.as_str()).collect();
    assert_eq!(
        fields,
        [
            "rating_pages",
            "pins/3/name",
            "pins/4/function",
            "ratings/supply_voltage.abs_max/value",
            "ordering/XR7301-33M5"
        ]
    );
    let name = &list[1];
    assert_eq!(name.a.as_ref().unwrap().page, Some(2));
    assert_eq!(name.b.as_ref().unwrap().label["value"], "SHDN");
    assert!(list[4].b.is_none());
    assert_eq!(agreement["pins.name"], (4, 5));
    assert_eq!(agreement["ordering.row"], (0, 1));
}

fn decide(list: &mut [Decision], choices: &[Choice]) {
    for (d, c) in list.iter_mut().zip(choices) {
        d.chosen = Some(*c);
        d.reason = "seen on the page".into();
        d.by = "decider".into();
    }
}

#[test]
fn a_merge_takes_the_decisions_and_keeps_where_they_came_from() {
    let (a, b) = changed();
    let (mut list, _) = diff(&a, &b).unwrap();
    use Choice::{A, Ambiguous, B, None, Other};
    decide(&mut list, &[A, Ambiguous, B, Other, None]);
    let mut right = list[3].a.as_ref().unwrap().label.clone();
    right["value"]["max"] = json!(7.0);
    list[3].value = Some(right);
    let m = merge(&a, &b, &list).unwrap();
    assert_eq!(m.labels.rating_pages, [3]);
    assert_eq!(m.labels.pins[2].name.values(), ["~{SHDN}", "SHDN"]);
    assert!(m.labels.pins[3].function.as_ref().unwrap().values().is_empty());
    assert_eq!(m.labels.ratings[0].value.values()[0].max, Some(7.0));
    assert!(m.labels.ordering.is_empty());
    assert_eq!(m.provenance.labellers.len(), 2);
    assert_eq!(m.provenance.decisions.len(), 5);
    assert_eq!(m.provenance.decisions[1].chosen, "ambiguous");
    // Two equal files need no decision.
    assert_eq!(merge(&a, &a, &[]).unwrap().labels, a.labels);
}

#[test]
fn a_merge_refuses_open_stale_and_unknown_decisions() {
    let (a, b) = changed();
    let (mut list, _) = diff(&a, &b).unwrap();
    let e = merge(&a, &b, &list).unwrap_err();
    assert_eq!(e.matches("not decided").count(), 5, "{e}");
    decide(&mut list, &[Choice::A; 5]);
    assert!(merge(&a, &b, &list).is_ok());
    let e = merge(&a, &b, &list[1..]).unwrap_err();
    assert!(e.contains("rating_pages: no decision"), "{e}");
    let e = merge(&a, &a, &list[..1]).unwrap_err();
    assert!(e.contains("is no difference"), "{e}");
    let mut stale = list.clone();
    stale[1].a.as_mut().unwrap().label["value"] = json!("other");
    let e = merge(&a, &b, &stale).unwrap_err();
    assert!(e.contains("other labels"), "{e}");
    list[1].reason.clear();
    assert!(merge(&a, &b, &list).unwrap_err().contains("reason"));
}

#[test]
fn a_row_that_both_files_have_can_be_dropped_or_replaced() {
    let (a, b) = changed();
    let (mut list, _) = diff(&a, &b).unwrap();
    decide(&mut list, &[Choice::A; 5]);
    let whole = |field: &str, chosen: Choice, value: Option<Value>| Decision {
        field: field.into(),
        kind: String::new(),
        a: None,
        b: None,
        chosen: Some(chosen),
        value,
        reason: "paired wrongly".into(),
        by: "decider".into(),
    };
    // The decisions on cells of that row fall away with it.
    let mut dropped = list.clone();
    dropped.push(whole("pins/3", Choice::None, None));
    let m = merge(&a, &b, &dropped).unwrap();
    assert_eq!(m.labels.pins.len(), 4);
    assert!(m.provenance.decisions.iter().any(|d| d.field == "pins/3"));
    assert!(!m.provenance.decisions.iter().any(|d| d.field == "pins/3/name"));
    let mut row = serde_json::to_value(&a.labels.pins[2]).unwrap();
    row["number"] = json!("7");
    let mut replaced = list.clone();
    replaced.push(whole("pins/3", Choice::Other, Some(row)));
    let m = merge(&a, &b, &replaced).unwrap();
    assert_eq!(m.labels.pins[2].number, "7");
    list.push(whole("pins/3", Choice::A, None));
    let e = merge(&a, &b, &list).unwrap_err();
    assert!(e.contains("dropped"), "{e}");
}

#[test]
fn rows_of_one_quantity_are_paired_by_what_they_say() {
    let v = examples().remove(1);
    let mut w = v.clone();
    // One labeller missed the first of two rows: the second is no difference, the first is.
    w["labels"]["ratings"].as_array_mut().unwrap().remove(2);
    w["labels"]["package"]["dimensions"][3]["meaning"] = json!("other");
    let (list, _) = diff(&file(&v), &file(&w)).unwrap();
    let fields: Vec<&str> = list.iter().map(|d| d.field.as_str()).collect();
    assert_eq!(
        fields,
        [
            "package/dimensions/height",
            "package/dimensions/other",
            "ratings/drain_current.abs_max#1"
        ]
    );
    assert_eq!(file(&w).labels.package.dimensions[3].meaning, Meaning::Other);
}

#[test]
fn files_of_different_cases_are_not_compared() {
    let all = examples();
    assert!(diff(&file(&all[0]), &file(&all[1])).is_err());
}

#[test]
fn a_target_must_stand_on_its_page() {
    let doc = document(&examples()[0]);
    let mut c: Case = made_up_targets().case.remove(0);
    c.page = 4;
    c.text = "XR7301-33M5 … SOT-23-5".into();
    assert!(c.quoted_on_page(&doc));
    c.page = 3;
    assert!(!c.quoted_on_page(&doc));
    assert_eq!(norm::quoted(" … ").len(), 0);
}
