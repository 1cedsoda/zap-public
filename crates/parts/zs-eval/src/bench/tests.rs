//! The runner against an endpoint of our own. The worked examples of the guideline are the documents.

use super::answer::{Answer, Field, MORE_LISTS, PAGE_LISTS, Shape, of_model, schema};
use super::client::{Client, Fault, Key, Limits, Mode, PARALLEL, Request};
use super::config::{Config, Endpoint, Section};
use super::report::main_number;
use super::run::{Checker, Job, Outcome, Prompts, Runner, agree, blocks, fallback, index, pick};
use super::score::{Verdict, score, within};
use super::{cell_names, limits, may_send, newer, rules};
use crate::docs::Cache;
use crate::truth::format::{LabelFile, Span};
use crate::truth::sets::Origin;
use crate::truth::{Ask, Asked, Record, vocab};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zs_extract::{Line, Page, PageText, Word};

const KEY: &str = "sk-not-a-real-key-0123456789";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../parts")
}

/// What the endpoint saw and how it answers the n-th request.
struct Fake {
    base: String,
    bodies: Arc<Mutex<Vec<Value>>>,
    most: Arc<AtomicUsize>,
}

type Script = dyn Fn(usize, &Value) -> (u16, String) + Send + Sync;

fn fake(script: Box<Script>, pause: Duration) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", l.local_addr().unwrap());
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (seen, top, script) = (bodies.clone(), most.clone(), Arc::new(script));
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (seen, now, top, script) = (seen.clone(), now.clone(), top.clone(), script.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(s);
                let (mut line, mut length, mut key) = (String::new(), 0, false);
                while r.read_line(&mut line).unwrap() > 2 {
                    let low = line.to_lowercase();
                    if let Some(n) = low.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    key |= low.starts_with("authorization:") && line.contains(KEY);
                    line.clear();
                }
                assert!(key, "every request carries the key");
                let mut body = vec![0; length];
                r.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                let n = {
                    let mut b = seen.lock().unwrap();
                    b.push(body.clone());
                    b.len() - 1
                };
                top.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                std::thread::sleep(pause);
                let (status, text) = script(n, &body);
                now.fetch_sub(1, Ordering::SeqCst);
                write!(
                    r.get_mut(),
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                    text.len()
                )
                .unwrap();
            });
        }
    });
    Fake { base, bodies, most }
}

fn said(content: &str) -> (u16, String) {
    let v = json!({
        "model": "fake-1", "choices": [{"message": {"content": content}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 100, "completion_tokens": 10},
    });
    (200, v.to_string())
}

fn key() -> Key {
    let e = Endpoint {
        base: "http://127.0.0.1/v1".into(),
        key: "env:K".into(),
    };
    Key::load(&e, "me", &|n| (n == "K").then(|| KEY.to_owned())).unwrap()
}

fn many() -> Limits {
    Limits {
        calls: 100,
        input: 10_000_000,
        output: 10_000_000,
    }
}

fn client(base: &str, dir: &Path, limits: Limits) -> Client {
    let mode = Mode::Live { key: key(), limits };
    let mut c = Client::new("fake", base, mode, dir.to_owned());
    c.backoff = Duration::from_millis(1);
    c
}

fn ask(c: &Client, text: &str) -> Result<String, Fault> {
    let body = json!({"model": "m", "messages": [{"role": "user", "content": text}]});
    c.ask(&Request {
        method: "T",
        case: "c",
        purpose: "test",
        model: "m",
        body: &body,
        input_estimate: 1000,
        max_output: 100,
    })
    .map(|r| r.content)
}

/// Everything below a directory, as text.
fn everything(dir: &Path) -> String {
    let mut out = String::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        out.push_str(&p.display().to_string());
        if p.is_dir() {
            out.push_str(&everything(&p));
        } else {
            out.push_str(&String::from_utf8_lossy(&std::fs::read(&p).unwrap()));
        }
    }
    out
}

#[test]
fn the_key_is_never_kept_or_shown() {
    let d = tempfile::tempdir().unwrap();
    // A server that repeats the key wherever it can.
    let f = fake(
        Box::new(|n, _| match n {
            0 => said(&format!("your key is {KEY}")),
            1 => (400, format!("{{\"error\": \"bad header Bearer {KEY}\"}}")),
            2 => (200, format!("no JSON, but {KEY}")),
            _ => (401, format!("wrong key {KEY}")),
        }),
        Duration::ZERO,
    );
    let c = client(&f.base, d.path(), many());
    assert_eq!(ask(&c, "a").unwrap(), "your key is [key]");
    let mut shown = String::new();
    for t in ["b", "c", "d", "e"] {
        let e = ask(&c, t).unwrap_err();
        shown.push_str(&format!("{e} {e:?}"));
    }
    assert!(shown.contains("bad header Bearer [key]"), "{shown}");
    let kept = everything(d.path());
    assert!(kept.contains("your key is [key]") && kept.contains("ledger"));
    for text in [&shown, &kept, &format!("{:?}", key())] {
        assert!(!text.contains(KEY));
    }
    // 401 ended the run: the last request never left.
    assert_eq!(f.bodies.lock().unwrap().len(), 4);
}

#[test]
fn only_the_own_line_is_read_and_it_stays_on_this_machine() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("keys");
    std::fs::write(&file, format!("other=sk-of-somebody-else\nme={KEY}\n")).unwrap();
    let none = |_: &str| None;
    let at = |base: &str| Endpoint {
        base: base.into(),
        key: format!("user-line:{}", file.display()),
    };
    let proxy = at("http://127.0.0.1:8317/v1");
    assert_eq!(Key::load(&proxy, "me", &none).unwrap().redact(KEY), "[key]");
    let e = Key::load(&proxy, "nobody", &none).unwrap_err();
    assert!(e.contains("no line for nobody") && !e.contains("sk-"), "{e}");
    // `m` is no user, though the line of `me` begins with it.
    assert!(Key::load(&proxy, "m", &none).is_err());
    assert!(Key::load(&at("https://openrouter.ai/api/v1"), "me", &none).is_err());
    assert!(Key::load(&at("https://127.0.0.1.example.com/v1"), "me", &none).is_err());
    let plain = Endpoint {
        base: "http://example.com/v1".into(),
        key: "env:K".into(),
    };
    assert!(Key::load(&plain, "me", &|_| Some(KEY.into())).is_err());
    // The variable goes before the file.
    let k = Key::load(&proxy, "me", &|n| {
        (n == "ZS_MODEL_KEY").then(|| "sk-from-env-1".into())
    });
    assert_eq!(k.unwrap().redact("sk-from-env-1"), "[key]");
}

#[test]
fn a_kept_answer_costs_nothing_and_a_plan_makes_no_call() {
    let d = tempfile::tempdir().unwrap();
    let f = fake(Box::new(|n, _| said(&n.to_string())), Duration::ZERO);
    let calls = || f.bodies.lock().unwrap().len();
    let plan = Client::new("fake", &f.base, Mode::Plan, d.path().to_owned());
    for _ in 0..2 {
        assert_eq!(ask(&plan, "a"), Err(Fault::Missing));
    }
    // The same request twice is one call.
    assert_eq!((plan.spent().calls, plan.spent().output, calls()), (1, 100, 0));
    let c = client(&f.base, d.path(), many());
    assert_eq!(ask(&c, "a").unwrap(), "0");
    assert_eq!(ask(&c, "a").unwrap(), "0");
    assert_eq!((c.spent().calls, c.spent().input, calls()), (1, 100, 1));
    let offline = Client::new("fake", &f.base, Mode::Offline, d.path().to_owned());
    assert_eq!(ask(&offline, "a").unwrap(), "0");
    assert_eq!(ask(&offline, "b"), Err(Fault::Missing));
    assert_eq!(calls(), 1);
}

#[test]
fn the_limits_of_a_run_hold() {
    let d = tempfile::tempdir().unwrap();
    let f = fake(Box::new(|_, _| said("x")), Duration::ZERO);
    let with = |l: Limits| {
        let c = client(&f.base, d.path(), l);
        let before = f.bodies.lock().unwrap().len();
        let stopped = (0..10)
            .filter(|i| matches!(ask(&c, &format!("{l:?} {i}")), Err(Fault::Stopped(_))))
            .count();
        (f.bodies.lock().unwrap().len() - before, stopped)
    };
    assert_eq!(with(Limits { calls: 3, ..many() }), (3, 7));
    // 100 used of each reservation of 1000: the third would pass 1150 if it took all it may.
    assert_eq!(
        with(Limits {
            input: 1150,
            ..many()
        }),
        (2, 8)
    );
    assert_eq!(
        with(Limits {
            output: 125,
            ..many()
        }),
        (3, 7)
    );
}

#[test]
fn a_run_without_limits_does_not_start() {
    let plan = super::client::Spent {
        calls: 2,
        input: 10,
        output: 10,
    };
    assert!(limits(plan, None, Some((100, 100))).is_err());
    assert!(limits(plan, Some(5), None).is_err());
    assert!(limits(plan, Some(1), Some((100, 100))).is_err());
    assert!(limits(plan, Some(2), Some((10, 9))).is_err());
    assert_eq!(limits(plan, Some(2), Some((10, 10))).unwrap().calls, 2);
    // All answers kept: nothing to limit.
    assert_eq!(limits(Default::default(), None, None).unwrap().calls, 0);
}

#[test]
fn a_limit_of_the_pool_is_waited_out_and_repeated_ones_end_the_run() {
    let d = tempfile::tempdir().unwrap();
    let f = fake(
        Box::new(|n, _| if n < 2 { (429, "busy".into()) } else { said("x") }),
        Duration::ZERO,
    );
    let c = client(&f.base, d.path(), many());
    assert_eq!(ask(&c, "a").unwrap(), "x");
    assert_eq!(c.spent().calls, 3);
    let f = fake(Box::new(|_, _| (429, "busy".into())), Duration::ZERO);
    let c = client(&f.base, d.path(), many());
    assert!(matches!(ask(&c, "b"), Err(Fault::Stopped(e)) if e.contains("429")));
    assert!(matches!(ask(&c, "c"), Err(Fault::Stopped(_))));
    assert_eq!(f.bodies.lock().unwrap().len(), 3);
}

#[test]
fn no_more_than_four_calls_at_once_also_from_two_runs() {
    let d = tempfile::tempdir().unwrap();
    let f = fake(Box::new(|_, _| said("x")), Duration::from_millis(60));
    let two = [
        client(&f.base, d.path(), many()),
        client(&f.base, d.path(), many()),
    ];
    std::thread::scope(|s| {
        for i in 0..12 {
            let c = &two[i % 2];
            s.spawn(move || ask(c, &i.to_string()).unwrap());
        }
    });
    assert_eq!(f.bodies.lock().unwrap().len(), 12);
    let most = f.most.load(Ordering::SeqCst);
    assert!((2..=PARALLEL).contains(&most), "{most}");
}

fn examples() -> Vec<LabelFile> {
    let text = std::fs::read_to_string(root().join("data/truth/GUIDELINE.md")).unwrap();
    text.split("```json")
        .skip(1)
        .map(|b| serde_json::from_str(b.split("```").next().unwrap()).unwrap())
        .collect()
}

/// A label file as a perfect model would say it.
fn perfect(l: &LabelFile) -> Value {
    let v = serde_json::to_value(&l.labels).unwrap();
    // The first of several readings.
    let value = |f: &Value| -> Value {
        f.get("value")
            .or_else(|| f.get("ambiguous").map(|a| &a[0]))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let rows = |list: &Value, f: &dyn Fn(&Value) -> Value| -> Value {
        let rows: Vec<Value> = list.as_array().into_iter().flatten().map(f).collect();
        let status = if rows.is_empty() { "not_stated" } else { "complete" };
        json!({"status": status, "confidence": 0.9, "rows": rows})
    };
    let dimension = |d: &Value| {
        let mut r = value(&d["value"]);
        r["symbol"] = d["symbol"].clone();
        r["meaning"] = d["meaning"].clone();
        r["page"] = d["value"]["page"].clone();
        r["text"] = d["value"]["text"].clone();
        r
    };
    let mut out = json!({
        "pins": rows(&v["pins"], &|p| json!({
            "number": p["number"], "name": value(&p["name"]), "type": value(&p["type"]),
            "page": p["name"]["page"],
        })),
        "package": {"status": "complete", "confidence": 0.9, "rows": [{
            "family_as_printed": value(&v["package"]["family_as_printed"]), "standard": null,
            "page": v["package"]["family_as_printed"]["page"],
        }]},
        "dimensions": rows(&v["package"]["dimensions"], &dimension),
        "land_pattern": rows(&v["land_pattern"], &dimension),
        "ratings": rows(&v["ratings"], &|r| {
            let l = value(&r["value"]);
            json!({
                "quantity": r["quantity"], "basis": r["basis"], "stated": !l.is_null(),
                "min": l["min"], "typ": l["typ"], "max": l["max"], "unit": l["unit"],
                "conditions": r["conditions"], "page": r["value"]["page"],
                "text": r["value"]["text"].as_str().unwrap_or_default(),
            })
        }),
        "ordering": rows(&v["ordering"], &|o| json!({
            "number": value(&o["number"]), "package": value(&o["package_as_printed"]),
            "packing": value(&o["packing"]), "page": o["number"]["page"],
        })),
    });
    let amount = |f: &Value| -> Value {
        let one = |a: &Value| json!({"min": a["min"], "nom": a["nom"], "max": a["max"], "unit": a["unit"], "words": a["words"]});
        match value(f) {
            Value::Null => json!([]),
            v => match v["list"].as_array() {
                Some(list) => list.iter().map(one).collect(),
                None => json!([one(&v)]),
            },
        }
    };
    let cells: Vec<Value> = newer::asked(l)
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let f = serde_json::to_value(c.fact).unwrap();
            json!({"cell": i + 1, "value": amount(&f), "page": f["page"], "text": f["text"].as_str().unwrap_or_default()})
        })
        .collect();
    out["table"] = rows(&json!(cells), &Value::clone);
    out["codes"] = rows(&v["codes"]["positions"], &|p| {
        let options: Vec<Value> = p["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| json!({"code": o["code"], "means": amount(&o["means"])}))
            .collect();
        json!({"code": p["code"], "before": p["before"], "meaning": p["meaning"], "options": options, "page": 1, "text": ""})
    });
    out["contacts"] = rows(&v["contacts"]["positions"], &|p| {
        json!({
            "position": p["name"], "returns": p["returns"], "stated": true, "joined": value(&p["joined"]),
            "page": p["joined"]["page"],
        })
    });
    out["mechanical"] = rows(&v["mechanical"], &|m| {
        json!({
            "on": m["on"], "quantity": m["quantity"], "basis": m["basis"], "conditions": m["conditions"],
            "from": m["from"], "value": amount(&m["value"]), "page": m["value"]["page"], "text": m["value"]["text"],
        })
    });
    let roles: Vec<Value> = v["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|n| {
            n["roles"].as_array().unwrap().iter().map(move |r| json!({
            "unit": n["id"], "trait": n["trait"], "role": r["role"], "terminals": r["terminals"]["value"],
            "page": r["terminals"]["page"],
        }))
        })
        .collect();
    out["roles"] = rows(&json!(roles), &Value::clone);
    for (n, _) in MORE_LISTS {
        out[n] = v.get(n).cloned().unwrap_or(json!([]));
    }
    for n in PAGE_LISTS {
        out[n] = v[n].clone();
    }
    out
}

/// The document of an example: what the labels quote, one word a line.
fn document(l: &LabelFile) -> PageText {
    let mut pages: Vec<Page> = (1..=l.document.pages)
        .map(|number| Page {
            number,
            width: 612.0,
            height: 792.0,
            lines: Vec::new(),
        })
        .collect();
    let mut all = Vec::new();
    crate::truth::anchors("", &serde_json::to_value(&l.labels).unwrap(), &mut all);
    for a in all {
        let Some(text) = a.text else { continue };
        let b = a.bbox.map(|x| x as f32);
        let words: Vec<Word> = text
            .split_whitespace()
            .filter(|w| *w != "…")
            .enumerate()
            .map(|(i, w)| Word {
                text: w.to_owned(),
                bbox: [b[0] + 12.0 * i as f32, b[1], b[0] + 12.0 * i as f32 + 10.0, b[3]],
            })
            .collect();
        let line = Line {
            text: text.replace('…', " "),
            bbox: b,
            words,
        };
        let page = &mut pages[a.page as usize - 1];
        if !page.lines.contains(&line) {
            page.lines.push(line);
        }
    }
    PageText {
        pages,
        ocr: Vec::new(),
    }
}

fn job(l: &LabelFile) -> Job {
    let mut asked = Asked::new();
    for r in &l.labels.ratings {
        let b = asked.entry(r.quantity.clone()).or_default();
        if !b.contains(&r.basis) {
            b.push(r.basis);
        }
    }
    Job {
        case: l.case.clone(),
        class: "ic".into(),
        sha256: l.document.sha256.clone(),
        target: l.target.clone(),
        asked,
        asks: match l.category.as_deref() {
            Some(c) => vocab::category(c).unwrap().asks.clone(),
            None => vec![Ask::Pins, Ask::Ratings],
        },
        cells: cell_names(l),
        sample: None,
        text: document(l),
    }
}

fn outcome(v: &Value, j: &Job) -> Outcome {
    let mut answer = of_model(&v.to_string(), &Shape::For(j.asks.clone())).unwrap();
    answer.anchor(&j.text);
    Outcome {
        answer,
        pages_read: j.text.pages.iter().map(|p| p.number).collect(),
        calls: Vec::new(),
        failed_rules: Vec::new(),
    }
}

const FULL: [Section; 9] = [
    Section::Pins,
    Section::Dimensions,
    Section::LandPattern,
    Section::Ratings,
    Section::Ordering,
    Section::Table,
    Section::Codes,
    Section::Contacts,
    Section::Mechanical,
];

#[test]
fn a_perfect_answer_is_right_everywhere() {
    for l in examples() {
        let j = job(&l);
        let o = outcome(&perfect(&l), &j);
        let s = score(&l, &o, &j.text);
        assert_eq!(s.verdict(&FULL).unwrap(), (Verdict::Right, 0.9), "{:?}", s.misses);
        assert!(s.misses.is_empty());
        for (k, c) in &s.counts {
            if !k.starts_with("anchor") && !k.starts_with("named") && k != "pages read" {
                assert_eq!(c.right, c.total, "{k}");
            }
        }
        // An ambiguous fact quotes nothing, so the made-up page does not hold it.
        let mut failed = rules::Rules.check(&j, &o.answer);
        failed.retain(|e| !e.contains("may be part of a picture"));
        assert_eq!(failed, Vec::<String>::new());
    }
}

#[test]
fn what_a_category_does_not_ask_is_no_abstention() {
    let l = examples().remove(4);
    let j = job(&l);
    let mut v = perfect(&l);
    v.as_object_mut().unwrap().remove("pins");
    let s = score(&l, &outcome(&v, &j), &j.text);
    assert_eq!(s.verdict(&FULL).unwrap().0, Verdict::Right);
    // Nothing but pins is a question about nothing.
    assert_eq!(s.verdict(&[Section::Pins]), None);
    // An asked section that is held back is one.
    v["mechanical"] = json!({"status": "unsure", "confidence": 0.1, "rows": []});
    let s = score(&l, &outcome(&v, &j), &j.text);
    assert_eq!(s.verdict(&FULL).unwrap().0, Verdict::Abstained);
    // The answer to an old prompt knows neither the question nor the section.
    let mut old = outcome(&v, &j);
    old.answer = of_model(
        &{
            let mut x = perfect(&examples()[0]);
            x["ordering"] = v["ordering"].clone();
            x
        }
        .to_string(),
        &Shape::Old,
    )
    .unwrap();
    assert!(!score(&l, &old, &j.text).counts.contains_key("mechanical"));
    // And one that is asked and missing makes the answer unreadable.
    v.as_object_mut().unwrap().remove("mechanical");
    let e = of_model(&v.to_string(), &Shape::For(j.asks.clone())).unwrap_err();
    assert!(e.contains("mechanical"), "{e}");
}

#[test]
fn numbers_of_the_newer_sections_decide_and_words_are_counted() {
    let all = examples();
    let verdict = |l: &LabelFile, v: &Value, section| {
        let j = job(l);
        let s = score(l, &outcome(v, &j), &j.text);
        (s.verdict(&[section]).unwrap().0, s)
    };
    let mut v = perfect(&all[2]);
    // The bare number of a cell may stand in another column, another number may not.
    v["table"]["rows"][0]["value"][0] =
        json!({"min": null, "nom": null, "max": 100.0, "unit": "mW", "words": null});
    assert_eq!(verdict(&all[2], &v, Section::Table).0, Verdict::Right);
    v["table"]["rows"][0]["value"][0]["max"] = json!(125.0);
    let (got, s) = verdict(&all[2], &v, Section::Table);
    assert_eq!(got, Verdict::Wrong);
    assert_eq!((s.counts["table"].right, s.counts["table"].total), (11, 12));
    let mut v = perfect(&all[2]);
    v["codes"]["rows"][4]["options"][0]["means"][0]["words"] = json!("tape");
    let (got, s) = verdict(&all[2], &v, Section::Codes);
    assert_eq!(
        (got, s.counts["codes.words"].right + 1),
        (Verdict::Right, s.counts["codes.words"].total)
    );
    v["codes"]["rows"][2]["options"][0]["means"][0]["max"] = json!(10.0);
    assert_eq!(verdict(&all[2], &v, Section::Codes).0, Verdict::Wrong);
    // The order of terminals and groups says nothing, and neither does a name of our own.
    let mut v = perfect(&all[3]);
    v["contacts"]["rows"][0]["joined"] = json!([["7", "5"], ["2", "4"]]);
    v["contacts"]["rows"][0]["position"] = json!("released");
    assert_eq!(verdict(&all[3], &v, Section::Contacts).0, Verdict::Right);
    v["contacts"]["rows"][0]["joined"] = json!([["7", "5"]]);
    assert_eq!(verdict(&all[3], &v, Section::Contacts).0, Verdict::Wrong);
    v["roles"]["rows"][0]["terminals"] = json!(["2"]);
    let s = verdict(&all[3], &v, Section::Pins).1;
    assert_eq!(s.counts["roles"].right + 1, s.counts["roles"].total);
    let mut v = perfect(&all[4]);
    let rows = v["mechanical"]["rows"].as_array_mut().unwrap();
    rows.iter_mut()
        .find(|r| r["quantity"] == "tightening_torque")
        .unwrap()["value"][0] = json!({"min": null, "nom": null, "max": 60.0, "unit": "N·cm", "words": null});
    rows.iter_mut().find(|r| r["quantity"] == "finish").unwrap()["value"][0]["words"] = json!("nickel");
    assert_eq!(verdict(&all[4], &v, Section::Mechanical).0, Verdict::Right);
    v["mechanical"]["rows"].as_array_mut().unwrap().push(json!({
        "on": null, "quantity": "mass", "basis": "nominal", "conditions": [], "from": null, "page": 1, "text": "2 g",
        "value": [{"min": null, "nom": 2.0, "max": null, "unit": "g", "words": null}],
    }));
    assert_eq!(verdict(&all[4], &v, Section::Mechanical).0, Verdict::Wrong);
}

#[test]
fn a_prompt_holds_only_the_questions_of_the_category() {
    let text = std::fs::read_to_string(root().join("data/eval/prompts/extract-5.md")).unwrap();
    let spacer = blocks(&text, &[Ask::Table, Ask::Mechanical]);
    assert!(spacer.contains("\nmechanical:") && spacer.contains("\ncodes:"));
    assert!(!spacer.contains("\npins:") && !spacer.contains("\ncontacts:") && !spacer.contains("<<"));
    assert!(spacer.contains("\ndimensions:") && spacer.contains("\nordering:"));
    // Every word of quantities.toml that a label may use is told.
    let v: toml::Value = crate::truth::toml_file(&root().join("data/truth/quantities.toml")).unwrap();
    let words = v["words"]["names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap());
    for q in v["quantity"]
        .as_table()
        .unwrap()
        .keys()
        .map(String::as_str)
        .chain(words)
    {
        assert!(spacer.contains(q), "{q}");
    }
}
#[test]
fn each_listed_reading_is_right_and_names_are_counted_strictly_too() {
    let l = examples().remove(1);
    let j = job(&l);
    let with = |name: &str| {
        let mut v = perfect(&l);
        v["pins"]["rows"][2]["name"] = json!(name);
        score(&l, &outcome(&v, &j), &j.text)
    };
    assert_eq!(with("Gate").verdict(&[Section::Pins]).unwrap().0, Verdict::Right);
    assert_eq!(with("D").verdict(&[Section::Pins]).unwrap().0, Verdict::Wrong);
    // Spacing is the guideline's equality and not the strict one.
    let s = with("G ate");
    assert_eq!(s.verdict(&[Section::Pins]).unwrap().0, Verdict::Right);
    let (loose, strict) = (s.counts["pins"], s.counts["pins.strict"]);
    assert_eq!((loose.right, strict.right, strict.total), (9, 8, 9));
}

#[test]
fn a_miss_makes_the_document_wrong_and_an_abstention_does_not() {
    let l = examples().remove(0);
    let j = job(&l);
    let verdict = |change: &dyn Fn(&mut Value), scope: &[Section]| {
        let mut v = perfect(&l);
        change(&mut v);
        score(&l, &outcome(&v, &j), &j.text).verdict(scope).unwrap().0
    };
    let drop_pin = |v: &mut Value| {
        v["pins"]["rows"].as_array_mut().unwrap().pop();
    };
    assert_eq!(verdict(&drop_pin, &[Section::Pins]), Verdict::Wrong);
    assert_eq!(verdict(&drop_pin, &[Section::Dimensions]), Verdict::Right);
    let partial = |v: &mut Value| {
        drop_pin(v);
        v["pins"]["status"] = json!("partial");
    };
    assert_eq!(verdict(&partial, &FULL), Verdict::Abstained);
    let unsure = |v: &mut Value| v["ratings"] = json!({"status": "unsure", "confidence": 0.1, "rows": []});
    assert_eq!(verdict(&unsure, &FULL), Verdict::Abstained);
    // A value for something the sheet does not state is as wrong as a wrong value.
    let invented = |v: &mut Value| {
        let r = &mut v["ratings"]["rows"][2];
        r["stated"] = json!(true);
        r["max"] = json!(85);
        r["unit"] = json!("°C");
        r["page"] = json!(3);
    };
    assert_eq!(verdict(&invented, &[Section::Ratings]), Verdict::Wrong);
    let extra = |v: &mut Value| {
        let row = v["ordering"]["rows"][0].clone();
        v["ordering"]["rows"].as_array_mut().unwrap().push(row);
        v["ordering"]["rows"][1]["number"] = json!("XR7301-99");
    };
    assert_eq!(verdict(&extra, &[Section::Ordering]), Verdict::Wrong);
}

#[test]
fn what_nobody_can_read_counts_neither_for_nor_against() {
    let mut l = examples().remove(0);
    let j = job(&l);
    let said = perfect(&l);
    let hide = |place: &mut Value| *place = json!({"unreadable": true, "page": 2, "bbox": [1, 1, 9, 9]});
    let mut v = serde_json::to_value(&l).unwrap();
    hide(&mut v["labels"]["pins"][0]["name"]);
    hide(&mut v["labels"]["package"]["dimensions"][3]["value"]);
    hide(&mut v["labels"]["ratings"][0]["value"]);
    hide(&mut v["labels"]["ordering"][0]["number"]);
    l = serde_json::from_value(v).unwrap();
    // Right, wrong, not stated or left out: all the same.
    let mut wrong = said.clone();
    wrong["pins"]["rows"][0]["name"] = json!("ODD");
    wrong["dimensions"]["rows"][3]["nom"] = json!(9.9);
    wrong["ratings"]["rows"][0]["max"] = json!(99);
    wrong["ordering"]["rows"][0]["number"] = json!("ODD");
    let mut without = said.clone();
    for (section, row) in [("dimensions", 3), ("ratings", 0), ("ordering", 0)] {
        without[section]["rows"].as_array_mut().unwrap().remove(row);
        // It says honestly that something could not be read.
        without[section]["status"] = json!("partial");
    }
    without["pins"]["rows"][0]["name"] = Value::Null;
    for answer in [&said, &wrong, &without] {
        let s = score(&l, &outcome(answer, &j), &j.text);
        assert_eq!(s.verdict(&FULL).unwrap().0, Verdict::Right, "{:?}", s.misses);
        assert_eq!((s.counts["pins"].total, s.counts["dimensions"].total), (4, 7));
    }
    // The rest still counts, and `partial` for no hidden reason stays an abstention.
    let mut other = said.clone();
    other["pins"]["rows"][1]["name"] = json!("ODD");
    let s = score(&l, &outcome(&other, &j), &j.text);
    assert_eq!(s.verdict(&[Section::Pins]).unwrap().0, Verdict::Wrong);
    let mut more = without.clone();
    more["dimensions"]["rows"].as_array_mut().unwrap().remove(0);
    let s = score(&l, &outcome(&more, &j), &j.text);
    assert_eq!(s.verdict(&[Section::Dimensions]).unwrap().0, Verdict::Abstained);
}

#[test]
fn length_and_width_of_a_grid_without_letters_are_a_pair() {
    let v = serde_json::to_value(examples().remove(1)).unwrap();
    let right = |numbers: [&str; 9], letters: [Option<&str>; 2]| {
        let mut v = v.clone();
        for (i, n) in numbers.iter().enumerate() {
            v["labels"]["pins"][i]["number"] = json!(n);
        }
        let d = &mut v["labels"]["package"]["dimensions"];
        for (i, s) in letters.iter().enumerate() {
            d[i + 1]["symbol"] = json!(s);
        }
        d[1]["value"]["value"] = json!({"min": null, "nom": 5.0, "max": null, "unit": "mm"});
        let l: LabelFile = serde_json::from_value(v).unwrap();
        let mut said = perfect(&l);
        said["dimensions"]["rows"][1]["meaning"] = json!("body_width");
        said["dimensions"]["rows"][2]["meaning"] = json!("body_length");
        let j = job(&l);
        score(&l, &outcome(&said, &j), &j.text).counts["dimensions"].right
    };
    let grid = ["A1", "A2", "A3", "B1", "B2", "B3", "C1", "C2", "C3"];
    let row = ["1", "2", "3", "4", "5", "6", "7", "8", "EP"];
    assert_eq!(right(grid, [None, None]), 4);
    assert_eq!(right(grid, [Some("D"), Some("E")]), 2);
    assert_eq!(right(row, [None, None]), 2);
}

#[test]
fn one_missing_row_is_one_miss() {
    let l = examples().remove(1);
    let j = job(&l);
    let mut v = perfect(&l);
    // The first of two drain currents is missing: the second must not stand in for it.
    v["ratings"]["rows"].as_array_mut().unwrap().remove(2);
    let s = score(&l, &outcome(&v, &j), &j.text);
    assert_eq!(s.misses.len(), 1, "{:?}", s.misses);
    let c = s.counts["ratings"];
    assert_eq!((c.right, c.answered, c.total), (7, 7, 8));
}

#[test]
fn conditions_in_words_are_counted_apart_from_the_limits() {
    let l = examples().remove(1);
    let j = job(&l);
    let with = |row: usize, conditions: Value| {
        let mut v = perfect(&l);
        v["ratings"]["rows"][row]["conditions"] = conditions;
        score(&l, &outcome(&v, &j), &j.text)
    };
    let tc = |value: &str| json!({"name": "TC", "value": value, "unit": "°C"});
    // A note too many: the limit is right, the words are not, and the section still is.
    let s = with(
        2,
        json!([tc("25"), {"name": "note", "value": "Pulse test 300 us", "unit": null}]),
    );
    assert_eq!(s.verdict(&[Section::Ratings]).unwrap().0, Verdict::Right);
    let right = |m: &str| s.counts[m].total - s.counts[m].right;
    assert_eq!(
        ["ratings", "ratings.limits", "ratings.with_words"].map(right),
        [0, 0, 1]
    );
    assert_eq!(
        (s.counts["ratings.words"].right, s.counts["ratings.words"].total),
        (0, 1)
    );
    // Another number is another condition.
    let s = with(2, json!([tc("70")]));
    assert_eq!(s.verdict(&[Section::Ratings]).unwrap().0, Verdict::Wrong);
    assert_eq!(s.counts["ratings.limits"].right, s.counts["ratings.limits"].total);
    let s = with(0, json!([{"name": "pin", "value": "VDD", "unit": null}]));
    assert_eq!(s.verdict(&[Section::Ratings]).unwrap().0, Verdict::Wrong);
}

#[test]
fn a_round_of_prompts_is_chosen_by_its_number() {
    let mut c = Config::load(&root()).unwrap();
    let there = |p: &str| root().join("data/eval/prompts").join(p).is_file();
    c.prompts(1, there);
    assert_eq!(c.method["E"].prompt.as_deref(), Some("extract.md"));
    assert_eq!(c.method["E"].pages.as_ref().unwrap().prompt, "pages.md");
    c.prompts(2, there);
    assert_eq!(c.method["D"].prompt.as_deref(), Some("extract-2.md"));
    // It has had one round only.
    assert_eq!(c.method["Z"].prompt.as_deref(), Some("recall.md"));
}

#[test]
fn of_a_changed_copy_only_the_given_section_is_scored() {
    let mut l = examples().remove(0);
    let j = job(&l);
    let said = perfect(&l);
    l.provenance.remarks = vec!["partial: ratings".into(), "changed: limit".into()];
    l.labels.pins.clear();
    l.labels.ratings.truncate(1);
    let s = score(&l, &outcome(&said, &j), &j.text);
    // The other ratings of the answer are not too many, and the pins are no pins too many.
    assert_eq!(s.verdict(&[Section::Ratings]).unwrap().0, Verdict::Right);
    assert_eq!(s.verdict(&[Section::Pins]), None);
    assert_eq!(s.verdict(&FULL), None);
    assert!(!s.counts.contains_key("pins") && !s.counts.contains_key("package"));
    let mut old = said.clone();
    old["ratings"]["rows"][0]["max"] = json!(7.0);
    let s = score(&l, &outcome(&old, &j), &j.text);
    assert_eq!(s.verdict(&[Section::Ratings]).unwrap().0, Verdict::Wrong);
}

#[test]
fn dimensions_are_compared_within_what_is_printed() {
    let span = |min: Option<f64>, nom: Option<f64>, max: Option<f64>, unit: &str| Span {
        min,
        nom,
        max,
        unit: unit.into(),
    };
    let label = span(Some(2.8), Some(2.9), Some(3.0), "mm");
    assert!(within(&label, &label));
    assert!(!within(&label, &span(None, Some(2.95), None, "mm")));
    assert!(within(
        &label,
        &span(Some(0.1102), Some(0.1142), Some(0.1181), "inch")
    ));
    assert!(!within(&label, &span(Some(2.8), Some(2.9), Some(3.1), "mm")));
    assert!(!within(&label, &span(None, None, None, "mm")));
    let limits_only = span(Some(2.8), None, Some(3.0), "mm");
    assert!(within(&limits_only, &span(None, Some(2.9), None, "mm")));
    assert!(!within(&limits_only, &span(None, Some(3.2), None, "mm")));
    // A basic pitch in the wrong column is still that pitch.
    let basic = span(None, Some(0.95), None, "mm");
    assert!(within(&basic, &span(None, None, Some(0.95), "mm")));
    assert!(!within(&basic, &span(None, None, Some(0.65), "mm")));
}

#[test]
fn the_main_number_bounds_the_errors() {
    use Verdict::{Abstained, Right, Wrong};
    let m = main_number(&[
        (Right, 0.9),
        (Right, 0.8),
        (Wrong, 0.5),
        (Right, 0.4),
        (Abstained, 0.0),
    ]);
    assert_eq!((m.main, m.threshold), (2, Some(0.8)));
    assert_eq!((m.right, m.wrong, m.abstained, m.documents), (3, 1, 1, 5));
    assert_eq!(m.curve.len(), 4);
    assert!(m.interval.0 < 0.4 && m.interval.1 > 0.4);
    // Nothing separates the wrong one from the right ones.
    let m = main_number(&[(Right, 1.0), (Right, 1.0), (Wrong, 1.0)]);
    assert_eq!((m.main, m.threshold), (0, None));
    // One wrong in fifty is allowed.
    let mut all = vec![(Right, 0.9); 49];
    all.push((Wrong, 0.9));
    assert_eq!(main_number(&all).main, 49);
    assert_eq!(main_number(&[]).main, 0);
}

#[test]
fn a_document_needs_a_record_without_a_reservation() {
    let record = |reservations: Vec<&str>, url: &str, robots: &str| -> Record {
        serde_json::from_value(json!({
            "case": "c", "sha256": "s", "url": url, "final_url": url, "checked": "2026-12-28",
            "status": 200, "content_type": null, "robots": robots,
            "robots_ai_agents_disallowed": [], "tdmrep": "none", "reservations": reservations,
        }))
        .unwrap()
    };
    let paused = ["lcsc.com".to_owned()];
    let none = Origin::default();
    let mut ours = Origin::default();
    ours.invented.insert("s".into());
    let may = |r: &[Record], own: bool| may_send("s", if own { &ours } else { &none }, r, &paused);
    let url = "https://x.com/a.pdf";
    assert!(may(&[record(vec![], url, "allowed")], false).is_ok());
    assert!(may(&[record(vec!["header"], url, "allowed")], false).is_err());
    assert!(may(&[record(vec![], url, "robots.txt disallows")], false).is_err());
    assert!(may(&[record(vec![], "https://www.lcsc.com/a.pdf", "allowed")], false).is_err());
    assert!(may(&[], false).unwrap_err().contains("not sent"));
    assert!(may(&[], true).is_ok());
    // A changed copy goes by the record of the datasheet it was made from.
    let mut copy = Origin::default();
    copy.copied_from.insert("copy".into(), "s".into());
    let send = |r: &[Record]| may_send("copy", &copy, r, &paused);
    assert!(send(&[record(vec![], url, "allowed")]).is_ok());
    assert!(send(&[record(vec!["header"], url, "allowed")]).is_err() && send(&[]).is_err());
}

#[test]
#[ignore = "needs the invented datasheets (`tools/data.py pull`)"]
fn the_origin_of_every_invented_datasheet_is_known() {
    let real = Origin::load(&root()).unwrap();
    assert_eq!(
        (real.invented.len(), real.copied_from.is_empty()),
        (240 + 3000 + 144, false)
    );
}

/// The strict mode of schemas wants every property required and nothing else allowed.
#[test]
fn the_schemas_are_strict() {
    fn walk(v: &Value) {
        if v["type"] == "object" {
            let names: Vec<&String> = v["properties"].as_object().unwrap().keys().collect();
            assert_eq!(v["required"].as_array().unwrap().len(), names.len());
            assert_eq!(v["additionalProperties"], json!(false));
        }
        match v {
            Value::Object(o) => o.values().for_each(walk),
            Value::Array(a) => a.iter().for_each(walk),
            _ => {}
        }
    }
    walk(&schema());
    walk(&Shape::Old.pages_schema());
    for (name, _) in MORE_LISTS {
        assert!(!Shape::Old.pages_schema().to_string().contains(name));
    }
    for asks in [
        vec![Ask::Pins, Ask::Ratings, Ask::Functions],
        vec![Ask::Table, Ask::Mechanical],
        vec![Ask::Pins, Ask::Contacts],
    ] {
        let s = Shape::For(asks.clone());
        walk(&s.schema());
        walk(&s.pages_schema());
        assert_eq!(
            s.schema()["properties"]["pins"].is_object(),
            asks.contains(&Ask::Pins)
        );
        assert_eq!(
            s.schema()["properties"]["codes"].is_object(),
            asks.contains(&Ask::Table)
        );
    }
}

struct Setup {
    config: Config,
    prompts: Prompts,
    cache: Cache,
    _dir: tempfile::TempDir,
    runs: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        Setup {
            config: Config::load(&root()).unwrap(),
            prompts: Prompts::load(&root().join("data/eval/prompts")).unwrap(),
            cache: Cache::new(dir.path().join("cache")),
            runs: dir.path().join("runs"),
            _dir: dir,
        }
    }

    fn runner(&self, c: Client) -> Runner<'_> {
        Runner {
            config: &self.config,
            prompts: &self.prompts,
            cache: &self.cache,
            clients: BTreeMap::from([("pool".to_owned(), c)]),
            model: None,
        }
    }
}

#[test]
fn a_text_method_from_the_document_to_the_score() {
    let l = examples().remove(0);
    let j = job(&l);
    let good = perfect(&l).to_string();
    // The first answer cannot be read, its repair can.
    let f = fake(
        Box::new(move |n, _| said(if n == 0 { "Here you are: {}" } else { &good })),
        Duration::ZERO,
    );
    let t = Setup::new();
    let r = t.runner(client(&f.base, &t.runs, many()));
    let o = r.run("D", &j).unwrap();
    let purposes: Vec<&str> = o.calls.iter().map(|c| c.purpose.as_str()).collect();
    assert_eq!(purposes, ["extract", "repair"]);
    assert_eq!(score(&l, &o, &j.text).verdict(&FULL).unwrap().0, Verdict::Right);
    {
        let bodies = f.bodies.lock().unwrap();
        let first = bodies[0].to_string();
        assert!(first.contains("XR7301-33M5") && first.contains("=== page 2 ===") && first.contains("VOUT"));
        assert!(!first.contains("{{"), "a placeholder is left");
        assert_eq!(bodies[0]["response_format"]["json_schema"]["strict"], json!(true));
        assert_eq!(bodies[1]["messages"].as_array().unwrap().len(), 4);
    }
    // Again without a server: `rescore`.
    let r = t.runner(Client::new(
        "fake",
        "http://127.0.0.1:1",
        Mode::Offline,
        t.runs.clone(),
    ));
    assert_eq!(r.run("D", &j).unwrap().answer, o.answer);
    assert_eq!(r.run("Z", &j).unwrap_err(), Fault::Missing);
}

#[test]
fn an_answer_that_stays_unreadable_is_a_failure_after_one_repair() {
    let l = examples().remove(0);
    let f = fake(Box::new(|_, _| said("no")), Duration::ZERO);
    let t = Setup::new();
    let r = t.runner(client(&f.base, &t.runs, many()));
    assert!(matches!(r.run("D", &job(&l)), Err(Fault::Failed(e)) if e.contains("after a repair")));
    assert_eq!(f.bodies.lock().unwrap().len(), 2);
}

#[test]
fn a_long_document_is_read_in_two_steps() {
    let l = examples().remove(0);
    let mut j = job(&l);
    for number in 7..=30 {
        let mut p = j.text.pages[5].clone();
        p.number = number;
        j.text.pages.push(p);
    }
    let good = perfect(&l).to_string();
    let f = fake(
        Box::new(move |n, _| {
            said(if n == 0 {
                r#"{"pin_pages": [2], "drawing_pages": [5, 99], "rating_pages": [3], "ordering_pages": [4]}"#
            } else {
                &good
            })
        }),
        Duration::ZERO,
    );
    let t = Setup::new();
    let plan = t.runner(Client::new("fake", &f.base, Mode::Plan, t.runs.clone()));
    assert_eq!(plan.run("D", &j).unwrap_err(), Fault::Missing);
    assert_eq!(plan.clients["pool"].spent().calls, 2);
    let r = t.runner(client(&f.base, &t.runs, many()));
    let o = r.run("D", &j).unwrap();
    assert_eq!(o.pages_read, [2, 3, 4, 5]);
    let s = score(&l, &o, &j.text);
    let c = s.counts["found.drawing_pages"];
    assert_eq!((c.right, c.total), (1, 1));
    let bodies = f.bodies.lock().unwrap();
    assert!(!bodies[1].to_string().contains("=== page 6 ==="));
}

#[test]
fn the_failed_rules_are_said_once_and_the_rest_is_combined() {
    let l = examples().remove(0);
    let j = job(&l);
    let good = perfect(&l);
    let mut bad = good.clone();
    bad["pins"]["rows"].as_array_mut().unwrap().pop();
    let o = outcome(&bad, &j);
    let failed = rules::Rules.check(&j, &o.answer);
    assert!(
        failed.len() == 1 && failed[0].contains("4 labelled"),
        "{failed:?}"
    );
    // Agreement keeps what is equal, a fallback fills what is open.
    let a = outcome(&good, &j).answer;
    let both = agree(a.clone(), o.answer.clone());
    assert!(matches!(both.pins, Field::Abstained { .. }));
    assert_eq!(both.dimensions, a.dimensions);
    let mut open = Answer::abstain("not found");
    open.pins = a.pins.clone();
    let filled = fallback(open, o.answer.clone());
    assert_eq!((&filled.pins, &filled.ratings), (&a.pins, &o.answer.ratings));
}

#[test]
fn a_joined_quotation_is_no_misreading_and_a_wrong_number_is() {
    let l = examples().remove(0);
    let j = job(&l);
    let with = |text: &str| {
        let mut v = perfect(&l);
        v["ratings"]["rows"][0]["text"] = json!(text);
        rules::Rules.check(&j, &outcome(&v, &j).answer)
    };
    assert_eq!(with("Maximum ratings; VIN | -0.3; 6.5 V"), Vec::<String>::new());
    assert_eq!(with("VIN 0.3 6.5 / V"), Vec::<String>::new());
    let failed = with("VIN | -0.3; 7.9 V");
    assert!(failed.len() == 1 && failed[0].contains("7.9"), "{failed:?}");
}

#[test]
fn failed_rules_go_back_to_the_model_once_and_with_its_answer() {
    let l = examples().remove(0);
    let j = job(&l);
    let good = perfect(&l);
    let mut bad = good.clone();
    bad["pins"]["rows"].as_array_mut().unwrap().pop();
    let answers = [bad.to_string(), good.to_string()];
    let f = fake(Box::new(move |n, _| said(&answers[n])), Duration::ZERO);
    let mut t = Setup::new();
    // On text: there is no PDF to render here.
    t.config.method.get_mut("G").unwrap().of = vec!["D".into()];
    let r = t.runner(client(&f.base, &t.runs, many()));
    let o = r.run("G", &j).unwrap();
    assert_eq!(o.failed_rules, [1, 0]);
    assert_eq!(o.calls.len(), 2);
    assert_eq!(score(&l, &o, &j.text).verdict(&FULL).unwrap().0, Verdict::Right);
    let bodies = f.bodies.lock().unwrap();
    let messages = bodies[1]["messages"].as_array().unwrap();
    assert_eq!(messages[2]["content"], json!(bad.to_string()));
    let said = messages[3]["content"].as_str().unwrap();
    assert!(said.contains("4 labelled, the package has 5 terminals"), "{said}");
    // The first round is kept under the method it belongs to.
    assert!(t.runs.join("D@claude").is_dir() && t.runs.join("G@claude").is_dir());
}

#[test]
fn a_quotation_is_found_across_cells_and_subscripts() {
    let word = |t: &str, x: f32| Word {
        text: t.into(),
        bbox: [x, 100.0, x + 9.0, 108.0],
    };
    // Cells are lines of their own in the text layer, and a subscript a word.
    let line = |w: Vec<Word>| Line {
        text: String::new(),
        bbox: [0.0; 4],
        words: w,
    };
    let l = examples().remove(0);
    let mut j = job(&l);
    j.text.pages[2].lines = vec![
        line(vec![word("Input", 60.0), word("Voltage", 70.0)]),
        line(vec![word("V", 200.0), word("in", 210.0)]),
        line(vec![word("12", 300.0)]),
    ];
    let mut v = perfect(&l);
    v["ratings"]["rows"][0]["text"] = json!("Input Voltage Vin 12");
    v["ratings"]["rows"][1]["text"] = json!("Input Voltage … 12");
    v["ratings"]["rows"][3]["text"] = json!("Input Voltage 13");
    let o = outcome(&v, &j);
    let rows = o.answer.ratings.rows().unwrap();
    assert_eq!(rows[0].at.bbox, Some([60.0, 100.0, 309.0, 108.0]));
    assert_eq!(rows[1].at.bbox, rows[0].at.bbox);
    assert_eq!(rows[3].at.bbox, None);
}

#[test]
fn pages_are_picked_from_every_list_in_turn() {
    let lists = [vec![9, 3, 4, 5], vec![20], vec![6, 7], vec![99]];
    assert_eq!(pick(&lists, 4, 30), [3, 6, 9, 20]);
    let l = examples().remove(0);
    let t = index(&document(&l), false);
    assert!(t.contains("=== page 6 (0 lines)") && t.contains("VIN"));
}
