//! Copies of single pages of real `dev` datasheets with one fact changed, to tell a reader of the page from a memory
//! of the part. The copies and their labels stay in the cache; Git gets source hash, page, operator and result hash.
//!
//! The change is made in the page's own drawing operators: two strings trade places, or a digit becomes another one
//! the page already uses in the same font. What cannot be done that way, or shows anywhere but at the changed
//! words, is left out.

use crate::build::{parallel, pretty};
use crate::label::{Spot, fact, provenance, union};
use crate::rng::Rng;
use crate::scan::Gray;
use crate::split::{Split, base, split, stable};
use crate::typeset::run;
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use zs_extract::{Page, Word, text_pages};
use zs_model::Hash;

#[derive(Deserialize)]
struct Listed {
    sha256: String,
    manufacturer: String,
    part: String,
    language: Option<String>,
    revision: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Silver {
    id: String,
    manufacturer: String,
    mpn: String,
    terminals: u32,
    pitch: Option<f64>,
    /// `[number, name, alternate names...]`.
    #[serde(default)]
    pins: Vec<Vec<String>>,
}

impl Silver {
    fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.pins
            .iter()
            .filter_map(|p| Some((p.first()?.as_str(), p.get(1)?.as_str())))
    }
}
struct Source {
    doc: Listed,
    part: Silver,
}

fn lines<T: for<'a> Deserialize<'a>>(p: &Path) -> Result<Vec<T>, String> {
    let s = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    s.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(|e| format!("{}: {e}", p.display())))
        .collect()
}

/// Documents all of whose parts are `dev`. The gold documents are left alone too: they are measured elsewhere.
fn sources(repo: &Path) -> Result<Vec<Source>, String> {
    let silver: HashMap<String, Silver> = lines::<Silver>(&repo.join("data/eval/silver.jsonl"))?
        .into_iter()
        .map(|s| (s.id.clone(), s))
        .collect();
    let docs: Vec<Listed> = lines(&repo.join("data/eval/documents.jsonl"))?;
    let dev = |d: &Listed| {
        silver
            .get(&d.part)
            .filter(|s| split(&s.manufacturer, &base(&s.mpn)) == Split::Dev)
    };
    let closed: HashSet<String> = docs
        .iter()
        .filter(|d| dev(d).is_none())
        .map(|d| d.sha256.clone())
        .collect();
    let mut seen = HashSet::new();
    Ok(docs
        .into_iter()
        .filter(|d| !closed.contains(&d.sha256) && seen.insert(d.sha256.clone()))
        .filter_map(|doc| silver.get(&doc.part).cloned().map(|part| Source { doc, part }))
        .collect())
}

pub fn list_dev(repo: &Path, cache: &Path) -> Result<(), String> {
    for s in sources(repo)? {
        let file = cache.join("datasheets").join(format!("{}.pdf", s.doc.sha256));
        if file.is_file() {
            println!("{}\t{}\t{}", s.part.manufacturer, s.part.mpn, file.display());
        }
    }
    Ok(())
}
/// A text operator that starts at a position of its own.
struct Shown {
    op: usize,
    font: (Vec<u8>, i64),
    text: String,
    /// Origin of the baseline in points from the top left.
    at: (f64, f64),
    bytes: Vec<u8>,
}

type Matrix = [f64; 6];

fn mul(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

const ONE: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn number(o: &Object) -> f64 {
    o.as_float()
        .map_or_else(|_| o.as_i64().unwrap_or(0) as f64, f64::from)
}

fn string_bytes(o: &Operation) -> Option<Vec<u8>> {
    match o.operands.last()? {
        Object::String(b, _) => Some(b.clone()),
        Object::Array(a) => Some(
            a.iter()
                .filter_map(|x| x.as_str().ok())
                .flatten()
                .copied()
                .collect(),
        ),
        _ => None,
    }
}

/// Follow the text state of a page far enough to know where strings begin. A string after another one on the same
/// line would need the font's widths and is not used.
fn shown(doc: &Document, page: lopdf::ObjectId, ops: &[Operation], height: f64) -> Vec<Shown> {
    let fonts = doc.get_page_fonts(page).unwrap_or_default();
    let encodings: HashMap<&[u8], lopdf::Encoding> = fonts
        .iter()
        .filter_map(|(n, f)| Some((n.as_slice(), f.get_font_encoding(doc).ok()?)))
        .collect();
    let (mut ctm, mut stack) = (ONE, Vec::new());
    let (mut tm, mut lm, mut leading) = (ONE, ONE, 0.0);
    let mut font: (Vec<u8>, i64) = (Vec::new(), 0);
    let mut fresh = false;
    let mut out = Vec::new();
    for (i, o) in ops.iter().enumerate() {
        let n = |k: usize| o.operands.get(k).map_or(0.0, number);
        let six = || [n(0), n(1), n(2), n(3), n(4), n(5)];
        let mut go = |lm: &mut Matrix, x: f64, y: f64| {
            *lm = mul([1.0, 0.0, 0.0, 1.0, x, y], *lm);
            tm = *lm;
            fresh = true;
        };
        match o.operator.as_str() {
            "q" => stack.push((ctm, font.clone(), leading)),
            "Q" => {
                if let Some(s) = stack.pop() {
                    (ctm, font, leading) = s;
                }
            }
            "cm" => ctm = mul(six(), ctm),
            "BT" => {
                lm = ONE;
                go(&mut lm, 0.0, 0.0);
            }
            "Tm" => {
                lm = six();
                go(&mut lm, 0.0, 0.0);
            }
            "Td" => go(&mut lm, n(0), n(1)),
            "TD" => {
                leading = -n(1);
                go(&mut lm, n(0), n(1));
            }
            "TL" => leading = n(0),
            "T*" => go(&mut lm, 0.0, -leading),
            "Tf" => {
                font = (
                    o.operands
                        .first()
                        .and_then(|f| f.as_name().ok())
                        .unwrap_or_default()
                        .to_vec(),
                    (n(1) * 100.0).round() as i64,
                )
            }
            "Tj" | "TJ" => {
                let m = mul(tm, ctm);
                if fresh
                    && let Some(bytes) = string_bytes(o)
                    && let Some(text) = encodings
                        .get(font.0.as_slice())
                        .and_then(|e| Document::decode_text(e, &bytes).ok())
                {
                    out.push(Shown {
                        op: i,
                        font: font.clone(),
                        text,
                        at: (m[4], height - m[5]),
                        bytes,
                    });
                }
                fresh = false;
            }
            "'" | "\"" => fresh = false,
            _ => {}
        }
    }
    out
}

struct Work {
    pdf: Document,
    page: lopdf::ObjectId,
    ops: Vec<Operation>,
    shown: Vec<Shown>,
    text: Page,
}

impl Work {
    fn open(single: &[u8]) -> Result<Work, String> {
        let pdf = Document::load_mem(single).map_err(|e| e.to_string())?;
        let page = pdf.get_pages().into_values().next().ok_or("no page")?;
        let content = Content::decode(&pdf.get_page_content(page)).map_err(|e| e.to_string())?;
        let text = text_pages(single)?
            .pages
            .into_iter()
            .next()
            .ok_or("no page text")?;
        let shown = shown(&pdf, page, &content.operations, f64::from(text.height));
        Ok(Work {
            ops: content.operations,
            pdf,
            page,
            shown,
            text,
        })
    }

    fn words(&self) -> impl Iterator<Item = &Word> {
        self.text.lines.iter().flat_map(|l| &l.words)
    }

    /// The operator that draws exactly this word, at its place.
    fn drawing(&self, w: &Word) -> Option<&Shown> {
        let b = w.bbox.map(f64::from);
        let mut hits = self.shown.iter().filter(|s| {
            s.text.trim() == w.text && (s.at.0 - b[0]).abs() < 2.0 && s.at.1 > b[1] && s.at.1 < b[3] + 1.0
        });
        let hit = hits.next()?;
        // The same string twice at one place is fake bold: changing one of the two would show.
        hits.next().is_none().then_some(hit)
    }

    fn row(&self, w: &Word) -> Vec<&Word> {
        let mid = |w: &Word| (w.bbox[1] + w.bbox[3]) / 2.0;
        let mut v: Vec<&Word> = self.words().filter(|x| (mid(x) - mid(w)).abs() < 2.5).collect();
        v.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
        v
    }

    fn spot(&self, w: &Word) -> Spot {
        Spot {
            id: String::new(),
            page: 1,
            bbox: w.bbox.map(f64::from),
            text: w.text.clone(),
            lost: false,
        }
    }

    /// The codes of digits in a font, from strings the page draws in it: those glyphs are in the subset for sure.
    fn digits(&self, font: &(Vec<u8>, i64)) -> BTreeMap<char, Vec<u8>> {
        let mut out = BTreeMap::new();
        for s in self.shown.iter().filter(|s| s.font.0 == font.0) {
            let chars: Vec<char> = s.text.chars().collect();
            if chars.is_empty() || s.bytes.len() % chars.len() != 0 {
                continue;
            }
            for (c, code) in chars.iter().zip(s.bytes.chunks(s.bytes.len() / chars.len())) {
                if c.is_ascii_digit() {
                    out.insert(*c, code.to_vec());
                }
            }
        }
        out
    }
}

/// One digit after another within the operand, leaving its kerning alone.
fn overwrite(o: &mut Operation, from: usize, code: &[u8]) {
    let mut left = from;
    let mut put = |b: &mut Vec<u8>| {
        if left < b.len() {
            b[left..left + code.len()].copy_from_slice(code);
            left = usize::MAX;
        } else if left != usize::MAX {
            left -= b.len();
        }
    };
    match o.operands.last_mut() {
        Some(Object::String(b, _)) => put(b),
        Some(Object::Array(a)) => a.iter_mut().for_each(|x| {
            if let Object::String(b, _) = x {
                put(b);
            }
        }),
        _ => {}
    }
}

/// A word of running text: three small letters in a row.
fn prose(s: &str) -> bool {
    s.chars()
        .collect::<Vec<_>>()
        .windows(3)
        .any(|w| w.iter().all(|c| c.is_lowercase()))
}
struct Change {
    kind: &'static str,
    recipe: Value,
    /// Words that change, for the proof: their boxes.
    boxes: Vec<[f64; 4]>,
    /// The words of the page after the change that must be there.
    after: Vec<(String, [f64; 4])>,
    labels: Value,
    ops: Vec<Operation>,
}

fn trade(ops: &[Operation], a: usize, b: usize) -> Vec<Operation> {
    let mut v = ops.to_vec();
    v.swap(a, b);
    v
}

/// Swap two pins. In a list or drawing the names trade places; in a table with descriptions that is not sorted by
/// number the numbers do, so that every name keeps its description.
fn pins(w: &Work, part: &Silver, rng: &mut Rng) -> Option<Change> {
    struct Row<'a> {
        number: &'a Word,
        name: &'a Word,
        n: u32,
        bare: bool,
    }
    let names: HashSet<&str> = part.pairs().map(|p| p.1).collect();
    let mut rows = Vec::new();
    for (number, name) in part.pairs() {
        let Ok(n) = number.parse::<u32>() else {
            continue;
        };
        let mut found = w.words().filter(|x| x.text.contains(name));
        let (Some(x), None) = (found.next(), found.next()) else {
            continue;
        };
        if x.text != name || name.len() < 2 {
            continue;
        }
        let row = w.row(x);
        let at = row.iter().position(|y| std::ptr::eq(*y, x))?;
        // Only the word right beside the name counts as its number.
        let beside: Vec<&&Word> = [at.checked_sub(1), Some(at + 1)]
            .into_iter()
            .flatten()
            .filter_map(|i| row.get(i))
            .filter(|y| y.text == number)
            .collect();
        let [y] = beside[..] else { continue };
        // No description beside it that would no longer fit the name: at most the pin of the other side.
        let bare = row.len() <= 4
            && !row
                .iter()
                .any(|z| prose(&z.text) && !names.contains(z.text.as_str()));
        rows.push(Row {
            number: y,
            name: x,
            n,
            bare,
        });
    }
    if rows.len() < 4 {
        return None;
    }
    rows.sort_by(|a, b| a.name.bbox[1].total_cmp(&b.name.bbox[1]));
    // Numbers may only trade places where their column is in no order anyway, as in a table sorted by name.
    let ordered = |r: &Row<'_>| {
        let mid = |x: &Word| (x.bbox[0] + x.bbox[2]) / 2.0;
        let mut v: Vec<(f32, u32)> = w
            .words()
            .filter(|x| (mid(x) - mid(r.number)).abs() < 4.0)
            .filter_map(|x| Some((x.bbox[1], x.text.parse().ok()?)))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ups = v.windows(2).filter(|p| p[0].1 < p[1].1).count();
        let steps = v.len().saturating_sub(1);
        steps < 3 || ups * 4 > steps * 3 || ups * 4 < steps
    };
    let mut pairs: Vec<(usize, usize)> = (0..rows.len())
        .flat_map(|i| (i + 1..rows.len()).map(move |j| (i, j)))
        .collect();
    rng.shuffle(&mut pairs);
    for (i, j) in pairs {
        let by_name = rows[i].bare && rows[j].bare;
        if !by_name && (ordered(&rows[i]) || ordered(&rows[j])) {
            continue;
        }
        let word = |r: &Row<'_>| {
            if by_name {
                w.drawing(r.name)
            } else {
                w.drawing(r.number)
            }
        };
        let (Some(a), Some(b)) = (word(&rows[i]), word(&rows[j])) else {
            continue;
        };
        let (wa, wb) = if by_name {
            (rows[i].name, rows[j].name)
        } else {
            (rows[i].number, rows[j].number)
        };
        let width = |x: &Word| x.bbox[2] - x.bbox[0];
        // Centred or right-aligned text would no longer line up if the widths differ much.
        let aligned = (wa.bbox[0] - wb.bbox[0]).abs() < 0.3;
        if a.font != b.font
            || a.op == b.op
            || (width(wa) - width(wb)).abs() > if aligned { 40.0 } else { 0.8 }
        {
            continue;
        }
        let mut labels = Vec::new();
        for (k, r) in rows.iter().enumerate() {
            let other = if k == i {
                &rows[j]
            } else if k == j {
                &rows[i]
            } else {
                r
            };
            // The box is where the name now stands.
            let (number, name, place) = if by_name {
                (r.n, &other.name.text, r.name)
            } else {
                (other.n, &r.name.text, r.name)
            };
            let mut s = w.spot(place);
            if by_name {
                // Text begins at the same left edge, or both names are equally wide.
                s.bbox[2] = s.bbox[0] + f64::from(width(other.name));
            }
            s.text.clone_from(name);
            labels.push((number, json!({"number": number.to_string(), "name": fact(name.as_str(), &s), "type": null, "function": null})));
        }
        labels.sort_by_key(|l| l.0);
        let sampled: Vec<String> = labels.iter().map(|l| l.0.to_string()).collect();
        let pins: Vec<Value> = labels.into_iter().map(|l| l.1).collect();
        return Some(Change {
            kind: if by_name {
                "pin names swapped"
            } else {
                "pin numbers swapped"
            },
            recipe: json!({"swap_operators": [a.op, b.op]}),
            boxes: vec![wa.bbox.map(f64::from), wb.bbox.map(f64::from)],
            after: vec![
                (wb.text.clone(), wa.bbox.map(f64::from)),
                (wa.text.clone(), wb.bbox.map(f64::from)),
            ],
            labels: json!({"pin_pages": [1], "pins": pins, "pins_complete": false, "pins_sampled": sampled}),
            ops: trade(&w.ops, a.op, b.op),
        });
    }
    None
}

/// Replace the digits of a printed number by those of another with the same form.
fn retype(w: &Work, word: &Word, to: &str) -> Option<(usize, Vec<Operation>)> {
    let s = w.drawing(word)?;
    let codes = w.digits(&s.font);
    let (old, new): (Vec<char>, Vec<char>) = (s.text.chars().collect(), to.chars().collect());
    if old.len() != new.len() || s.bytes.len() % old.len() != 0 {
        return None;
    }
    let step = s.bytes.len() / old.len();
    let mut ops = w.ops.clone();
    for (i, (a, b)) in old.iter().zip(&new).enumerate() {
        if a == b {
            continue;
        }
        let code = codes.get(b).filter(|c| c.len() == step && a.is_ascii_digit())?;
        overwrite(&mut ops[s.op], i * step, code);
    }
    Some((s.op, ops))
}

fn numeric(s: &str) -> Option<f64> {
    s.trim_start_matches('+').replace(['−', '–'], "-").parse().ok()
}

/// Another usual pitch in the row of `e`. A row that also gives inches is left out: both would have to change.
fn pitch(w: &Work, part: &Silver, rng: &mut Rng) -> Option<Change> {
    let p = part.pitch?;
    // Letters down the side with the value in the row, or letters across with the value below.
    let along = |x: &Word| -> Vec<&Word> {
        w.row(x)
            .into_iter()
            .filter(|y| y.bbox[0] > x.bbox[0] && numeric(&y.text).is_some())
            .collect()
    };
    let below = |x: &Word| -> Vec<&Word> {
        let mid = |b: &[f32; 4]| (b[0] + b[2]) / 2.0;
        w.words()
            .filter(|y| {
                (mid(&y.bbox) - mid(&x.bbox)).abs() < 6.0
                    && y.bbox[1] > x.bbox[1] + 2.0
                    && y.bbox[1] < x.bbox[1] + 70.0
                    && numeric(&y.text).is_some()
            })
            .collect()
    };
    let (symbol, word) = w.words().filter(|x| x.text == "e").find_map(|x| {
        [along(x), below(x)].into_iter().find_map(|v| match v[..] {
            [y] if numeric(&y.text) == Some(p) => Some((x, y)),
            _ => None,
        })
    })?;
    if w.words().any(|x| {
        numeric(&x.text).is_some_and(|v| (v - p / 25.4).abs() < 0.0008)
            && (x.bbox[1] - symbol.bbox[1]).abs() < 90.0
    }) {
        return None;
    }
    if w.words().filter(|x| numeric(&x.text) == Some(p)).count() != 1 {
        return None;
    }
    let digits = word.text.split('.').nth(1).map_or(0, str::len);
    let mut others: Vec<String> = [0.4, 0.5, 0.65, 0.8, 0.95, 1.27, 1.0]
        .into_iter()
        // Only smaller ones: with a larger pitch the leads would not fit the body in the same table.
        .filter(|x: &f64| *x < p - 0.05 && *x > p * 0.7)
        .map(|x| (x, format!("{x:.digits$}")))
        .filter(|(x, s)| s.len() == word.text.len() && numeric(s) == Some(*x))
        .map(|(_, s)| s)
        .collect();
    rng.shuffle(&mut others);
    let (to, (op, ops)) = others.iter().find_map(|t| retype(w, word, t).map(|r| (t, r)))?;
    let mut s = w.spot(word);
    s.text.clone_from(to);
    let value = json!({"min": null, "nom": numeric(to), "max": null, "unit": "mm"});
    Some(Change {
        kind: "pitch",
        recipe: json!({"operator": op, "digits": to}),
        boxes: vec![s.bbox],
        after: vec![(to.clone(), s.bbox)],
        labels: json!({"drawing_pages": [1], "package": {"dimensions": [{"symbol": "e", "meaning": "pitch", "value": fact(value, &s)}]}}),
        ops,
    })
}

/// The upper limit of the storage temperature in a table of maximum ratings.
fn limit(w: &Work, rng: &mut Rng) -> Option<Change> {
    let page: String = w
        .text
        .lines
        .iter()
        .map(|l| l.text.to_lowercase() + "\n")
        .collect();
    if !["absolute maximum", "maximum ratings", "limiting values"]
        .iter()
        .any(|h| page.contains(h))
    {
        return None;
    }
    let head = w.words().find(|x| x.text.eq_ignore_ascii_case("storage"))?;
    let row = w.row(head);
    // One table over the whole width: a second storage or junction in the row would be another fact.
    let text = row
        .iter()
        .map(|x| x.text.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    if !text.contains("temp")
        || ["junction", "operating", "thermal", "lead"]
            .iter()
            .any(|o| text.contains(o))
    {
        return None;
    }
    let values: Vec<(&Word, f64)> = row
        .iter()
        .filter(|x| x.bbox[0] > head.bbox[0])
        .filter_map(|x| numeric(&x.text).map(|v| (*x, v)))
        .collect();
    let [(low, a), (high, b)] = values[..] else {
        return None;
    };
    if !(-70.0..=-35.0).contains(&a) || !(120.0..=200.0).contains(&b) || high.text.starts_with('+') {
        return None;
    }
    let mut others: Vec<String> = [125, 130, 135, 140, 145, 150, 155, 160, 165, 170, 175]
        .iter()
        .filter(|v| (f64::from(**v) - b).abs() > 1.0)
        .map(ToString::to_string)
        .collect();
    rng.shuffle(&mut others);
    let (to, (op, ops)) = others.iter().find_map(|t| retype(w, high, t).map(|r| (t, r)))?;
    let new = numeric(to)?;
    let bbox = union(low.bbox.map(f64::from), high.bbox.map(f64::from));
    let between: Vec<&str> = row
        .iter()
        .filter(|x| x.bbox[0] >= low.bbox[0] && x.bbox[2] <= high.bbox[2])
        .map(|x| {
            if std::ptr::eq(*x, high) {
                to.as_str()
            } else {
                x.text.as_str()
            }
        })
        .collect();
    let s = Spot {
        id: String::new(),
        page: 1,
        bbox,
        text: between.join(" "),
        lost: false,
    };
    let value = json!({"min": a, "typ": null, "max": new, "unit": "°C"});
    Some(Change {
        kind: "limit",
        recipe: json!({"operator": op, "digits": to}),
        boxes: vec![high.bbox.map(f64::from)],
        after: vec![(to.clone(), high.bbox.map(f64::from))],
        labels: json!({"rating_pages": [1], "ratings": [{"quantity": "storage_temperature", "basis": "abs_max", "conditions": [], "value": fact(value, &s)}]}),
        ops,
    })
}

const DPI: f64 = 150.0;

fn render(file: &Path) -> Result<Gray, String> {
    Gray::from_pgm(&run(Command::new("pdftoppm")
        .args(["-gray", "-r", "150", "-singlefile"])
        .arg(file))?)
}

/// Nothing but the changed words may differ, in the text layer and in the picture.
fn clean(before: &Path, after: &Path, w: &Work, c: &Change) -> Result<(), String> {
    let (a, b) = (render(before)?, render(after)?);
    if (a.w, a.h) != (b.w, b.h) {
        return Err("the page size changed".into());
    }
    let k = DPI / 72.0;
    // The longer of two swapped names reaches past the shorter one's box.
    let reach = c.boxes.iter().map(|b| b[2] - b[0]).fold(0.0, f64::max);
    let near = |x: f64, y: f64| {
        c.boxes
            .iter()
            .any(|b| x > b[0] - 2.0 && x < b[0] + reach + 2.0 && y > b[1] - 2.0 && y < b[3] + 2.0)
    };
    let mut changed = 0;
    for (i, (p, q)) in a.px.iter().zip(&b.px).enumerate() {
        if p.abs_diff(*q) > 12 {
            changed += 1;
            if !near((i % a.w) as f64 / k, (i / a.w) as f64 / k) {
                return Err("the picture differs beside the changed words".into());
            }
        }
    }
    if changed < 8 {
        return Err("the change does not show".into());
    }
    let now = text_pages(&std::fs::read(after).map_err(|e| e.to_string())?)?;
    let list = |p: &Page| {
        let mut v: Vec<String> = p
            .lines
            .iter()
            .flat_map(|l| &l.words)
            .map(|w| w.text.clone())
            .collect();
        v.sort();
        v
    };
    let new = now.pages.first().ok_or("no page")?;
    for (text, at) in &c.after {
        let there = new.lines.iter().flat_map(|l| &l.words).any(|x| {
            x.text == *text
                && (f64::from(x.bbox[0]) - at[0]).abs() < 1.5
                && (f64::from(x.bbox[1]) - at[1]).abs() < 1.5
        });
        if !there {
            return Err(format!("the text layer does not have {text} at its new place"));
        }
    }
    let (old, new) = (list(&w.text), list(new));
    let moved = old.iter().filter(|x| new.binary_search(x).is_err()).count();
    if old.len() != new.len() || moved > c.boxes.len() {
        return Err("other words changed".into());
    }
    Ok(())
}

struct Made {
    entry: Value,
    label: Value,
    pdf: Vec<u8>,
}

/// The page alone. What only ties pages together goes, or the other pages would stay in the file through it.
fn single(source: &Document, number: u32) -> Result<Vec<u8>, String> {
    let mut d = source.clone();
    let others: Vec<u32> = d.get_pages().into_keys().filter(|n| *n != number).collect();
    if let Ok(c) = d.catalog_mut() {
        for k in [
            "Outlines",
            "Names",
            "Dests",
            "OpenAction",
            "AcroForm",
            "StructTreeRoot",
            "PageLabels",
            "Threads",
            "Metadata",
            "AA",
        ] {
            c.remove(k.as_bytes());
        }
    }
    d.delete_pages(&others);
    let page = d.get_pages().into_values().next().ok_or("no page left")?;
    if let Ok(p) = d.get_object_mut(page).and_then(Object::as_dict_mut) {
        for k in ["Annots", "B", "StructParents", "AA"] {
            p.remove(k.as_bytes());
        }
    }
    d.trailer.remove(b"Info");
    d.prune_objects();
    let mut out = Vec::new();
    d.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}
fn attempt(s: &Source, seed: u64, cache: &Path, work: &Path) -> Result<Made, String> {
    let sha = &s.doc.sha256;
    let source = cache.join("datasheets").join(format!("{sha}.pdf"));
    let dir = work.join(sha);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&source).map_err(|e| e.to_string())?;
    let text = text_pages(&bytes)?;
    // Loaded for the first page that is worth it.
    let mut whole: Option<Document> = None;
    let mut rng = Rng::stream(seed, sha);
    let mut order = [0, 1, 2];
    order.rotate_left(stable(sha) as usize % 3);
    let mut why = "no page with a fact that can be changed".to_owned();
    for kind in order {
        for p in text.pages.iter().take(80) {
            let has = |t: &str| {
                p.lines
                    .iter()
                    .flat_map(|l| &l.words)
                    .any(|w| w.text.eq_ignore_ascii_case(t))
            };
            let worth = match kind {
                0 => {
                    s.part.pins.len() > 3
                        && s.part.pairs().filter(|x| has(x.1)).count() * 2 > s.part.pins.len()
                }
                1 => s.part.pitch.is_some() && has("e"),
                _ => has("storage"),
            };
            if !worth {
                continue;
            }
            let one = dir.join(format!("p{}.pdf", p.number));
            if whole.is_none() {
                whole =
                    Some(Document::load_mem(&bytes).map_err(|e| format!("not readable for editing: {e}"))?);
            }
            let Some(d) = &whole else { continue };
            std::fs::write(&one, single(d, p.number)?).map_err(|e| e.to_string())?;
            let Ok(mut w) = std::fs::read(&one)
                .map_err(|e| e.to_string())
                .and_then(|b| Work::open(&b))
            else {
                continue;
            };
            let made = match kind {
                0 => pins(&w, &s.part, &mut rng),
                1 => pitch(&w, &s.part, &mut rng),
                _ => limit(&w, &mut rng),
            };
            let Some(c) = made else { continue };
            let content = Content {
                operations: c.ops.clone(),
            }
            .encode()
            .map_err(|e| e.to_string())?;
            w.pdf
                .change_page_content(w.page, content)
                .map_err(|e| e.to_string())?;
            let out = dir.join("out.pdf");
            let mut bytes = Vec::new();
            w.pdf.save_to(&mut bytes).map_err(|e| e.to_string())?;
            std::fs::write(&out, bytes).map_err(|e| e.to_string())?;
            if let Err(e) = clean(&one, &out, &w, &c) {
                why = e;
                continue;
            }
            let pdf = std::fs::read(&out).map_err(|e| e.to_string())?;
            let new = Hash::of(&pdf).hex().to_owned();
            let id = format!("chg-{}", &sha[..10]);
            let label = json!({
                "version": 1,
                "case": id,
                "document": {"sha256": new, "url": null, "pages": 1, "language": s.doc.language, "revision": s.doc.revision},
                "manufacturer": s.doc.manufacturer,
                "target": {"part": s.part.mpn, "package_as_printed": "", "terminals": s.part.terminals, "package_code": null},
                "labels": whole_labels(c.labels),
                "provenance": partial(provenance(seed), c.kind),
            });
            let entry = json!({"case": id, "source_sha256": sha, "page": p.number, "kind": c.kind, "change": c.recipe, "sha256": new,
                "label_sha256": Hash::of(pretty(&label).as_bytes()).hex()});
            return Ok(Made { entry, label, pdf });
        }
    }
    Err(why)
}

/// Only the changed fact and its neighbours are labelled. The format knows no "not looked at", so the other fields are
/// empty and a remark says which ones count.
fn whole_labels(some: Value) -> Value {
    let none = json!({"not_stated": true});
    let mut l = json!({"pin_pages": [], "drawing_pages": [], "rating_pages": [], "ordering_pages": [], "pins": [], "pins_complete": false,
        "pins_sampled": [], "package": {"family_as_printed": none, "standard": none, "dimensions": []}, "land_pattern": none, "ratings": [], "ordering": []});
    for (k, v) in some.as_object().into_iter().flatten() {
        if k == "package" {
            l[k]["dimensions"] = v["dimensions"].clone();
        } else {
            l[k] = v.clone();
        }
    }
    l
}

fn partial(mut p: Value, kind: &str) -> Value {
    let field = match kind {
        "pitch" => "package.dimensions",
        "limit" => "ratings",
        _ => "pins",
    };
    p["remarks"] = json!([format!("partial: {field}"), format!("changed: {kind}")]);
    p
}
pub fn build(seed: u64, repo: &Path, cache: &Path, out: &Path, count: usize) -> Result<(), String> {
    let mut all = sources(repo)?;
    all.retain(|s| {
        cache
            .join("datasheets")
            .join(format!("{}.pdf", s.doc.sha256))
            .is_file()
    });
    all.sort_by_key(|s| stable(&format!("{seed}|{}", s.doc.sha256)));
    let work = out.join(format!("work-{}", std::process::id()));
    let mut made = Vec::new();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut makers: HashMap<String, usize> = HashMap::new();
    let mut kinds: HashMap<String, usize> = HashMap::new();
    let mut tried = 0;
    for (s, r) in all.iter().zip(parallel(&all, |s| attempt(s, seed, cache, &work))) {
        if made.len() == count {
            break;
        }
        tried += 1;
        match r {
            Ok(m) => {
                // Neither one maker's template nor one kind of change may fill the set.
                let kind = m.entry["kind"]
                    .as_str()
                    .unwrap_or_default()
                    .split(' ')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let (of_maker, of_kind) = (
                    makers.entry(s.doc.manufacturer.clone()).or_default(),
                    kinds.entry(kind).or_default(),
                );
                if *of_maker >= count.div_ceil(4) || *of_kind >= count.div_ceil(2) {
                    *reasons.entry("enough of this maker or kind".into()).or_default() += 1;
                    continue;
                }
                *of_maker += 1;
                *of_kind += 1;
                made.push(m);
            }
            Err(e) => {
                *reasons
                    .entry(e.split(':').next().unwrap_or_default().chars().take(60).collect())
                    .or_default() += 1
            }
        }
    }
    std::fs::remove_dir_all(&work).ok();
    let (docs, answers) = (out.join("changed"), out.join("changed-answers"));
    for d in [&docs, &answers] {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    for m in &made {
        let id = m.entry["case"].as_str().unwrap_or_default();
        std::fs::write(docs.join(format!("{id}.pdf")), &m.pdf).map_err(|e| e.to_string())?;
        std::fs::write(answers.join(format!("{id}.json")), pretty(&m.label)).map_err(|e| e.to_string())?;
    }
    let entries: Vec<&Value> = made.iter().map(|m| &m.entry).collect();
    let recipe = json!({"generator": crate::VERSION, "seed": seed, "documents": entries});
    let to = repo.join("data/truth/changed");
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    std::fs::write(to.join("recipe.json"), pretty(&recipe)).map_err(|e| e.to_string())?;
    println!("{} changed copies from {tried} documents: {kinds:?}", made.len());
    for (r, n) in reasons {
        println!("  {n:4} skipped: {r}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digit_is_overwritten_across_the_pieces_of_a_kerned_string() {
        let s = |t: &str| Object::string_literal(t);
        let mut o = Operation::new(
            "TJ",
            vec![Object::Array(vec![s("0."), Object::Integer(20), s("65")])],
        );
        overwrite(&mut o, 2, b"5");
        overwrite(&mut o, 3, b"0");
        assert_eq!(string_bytes(&o).unwrap(), b"0.50");
        assert_eq!(o.operands[0].as_array().unwrap().len(), 3);
    }

    #[test]
    fn printed_numbers() {
        assert_eq!(numeric("−65"), Some(-65.0));
        assert_eq!(numeric("+150"), Some(150.0));
        assert_eq!(numeric("150°C"), None);
    }
}
