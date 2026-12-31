//! Pin lists that no table header announces: a name beside its numbers (`GROUND | 2, 4, 5, 6`), a caption
//! at a lead of a package picture (`Drain` over `Pin 5-8`), a line of assignments (`1 = OUT, 2 = GND`).
//! What makes them a pinout is that their numbers are exactly the package's, each given once: figures,
//! contents and rating tables do not divide 1..=n among names of pins.

use crate::layout::{self, Row, union};
use crate::{PageText, PinRow, pin_type};
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;
use zs_identity::PackageName;

struct Entry {
    name: String,
    numbers: Vec<u32>,
    page: u32,
    bbox: [f32; 4],
}

macro_rules! rx {
    ($pat:expr) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new($pat).expect("valid regex"))
    }};
}

/// The numbers of a cell that holds nothing else: `3`, `2,4`, `1, 3 and 5`, `1-3`, `15,16,`.
fn number_list(text: &str) -> Option<Vec<u32>> {
    let t = text.trim().trim_end_matches([',', ';', '.']).trim();
    if !rx!(r"^\d{1,3}(?:(?:\s*[,&/]\s*|\s+and\s+|\s+to\s+|\s+through\s+|\s*[-–−~]\s*|\s+)\d{1,3})*$")
        .is_match(t)
    {
        return None;
    }
    let mut out = Vec::new();
    for c in rx!(r"(\d{1,3})(?:(?:\s*[-–−~]\s*|\s+to\s+|\s+through\s+)(\d{1,3}))?").captures_iter(t) {
        let a: u32 = c[1].parse().ok()?;
        match c.get(2) {
            Some(b) => {
                let b: u32 = b.as_str().parse().ok()?;
                if b <= a || b - a > 200 {
                    return None;
                }
                out.extend(a..=b);
            }
            None => out.push(a),
        }
    }
    (!out.contains(&0)).then_some(out)
}

/// Whether a text reads as the name of a pin rather than as prose: capitals (`RF_IN`, `VCC`), a supply or
/// signal with its sign (`+Vout`), or the plain words terminals are called by.
pub(crate) fn pin_like(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "gate",
        "drain",
        "source",
        "anode",
        "cathode",
        "base",
        "collector",
        "emitter",
        "input",
        "output",
        "ground",
        "supply",
        "common",
        "enable",
        "sense",
        "remote",
        "trim",
        "adjust",
        "no",
        "not",
        "connected",
        "connection",
        "connect",
        "used",
        "in",
        "out",
        "on",
        "off",
        "pin",
        "kelvin",
        "voltage",
        "inverting",
        "non-inverting",
        "reset",
        "bias",
        "control",
        "power",
        "unused",
        "internal",
        "internally",
        "substrate",
        "shield",
        "tab",
        "vin",
        "vout",
        "vcc",
        "vdd",
        "vss",
        "vee",
        "return",
        "line",
        "neutral",
        "do",
        "tie",
        "case",
        "driver",
        "reference",
        "ref",
        "feedback",
        "bypass",
        "test",
        "analog",
        "digital",
        "signal",
        "primary",
        "secondary",
        "dot",
        "phase",
    ];
    // Names of dimensions in a table of them.
    if text.to_lowercase().contains("dimension") {
        return false;
    }
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 32 || !t.chars().any(char::is_alphabetic) {
        return false;
    }
    // Bit patterns of a register table (`1b`, `0x3F`).
    if t.starts_with(|c: char| c.is_ascii_digit()) && !t.contains(|c: char| c.is_ascii_uppercase()) {
        return false;
    }
    let words: Vec<&str> = t
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '/' | ','))
        .filter(|w| !w.is_empty())
        .collect();
    words.len() <= 5
        && words.iter().all(|w| {
            let bare = w.trim_matches(|c: char| !c.is_alphanumeric());
            let upper = bare.chars().filter(char::is_ascii_uppercase).count();
            let lower = bare.chars().filter(char::is_ascii_lowercase).count();
            WORDS.contains(&bare.to_lowercase().as_str())
                || upper > 0 && upper >= lower
                || bare.chars().all(|c| c.is_ascii_digit())
                || rx!(r"^V(?:in|out|cc|dd|ss|ee|ref|bb|s|o|i|adj|bias)\d?$").is_match(bare)
                // Subscripts and single letters of a schematic: `V bb`, `g`.
                || bare.chars().count() <= 2
        })
}

/// The pin name a cell starts with: all of it, or the capitals before a description (`VCC Power supply`).
fn leading_name(text: &str) -> Option<String> {
    let t = crate::pins::clean_name(text);
    if pin_like(&t) {
        return Some(t);
    }
    let first = t.split_whitespace().next()?;
    (first.chars().count() >= 2
        && first.chars().any(|c| c.is_ascii_uppercase())
        && !first.chars().any(|c| c.is_ascii_lowercase()))
    .then(|| first.trim_end_matches([':', ',', ';']).to_owned())
}

/// The entries from `i` on that give each number of 1..=k once, for the longest such run.
fn partition(entries: &[Entry], accept: &dyn Fn(u32) -> bool) -> Option<Vec<usize>> {
    for i in 0..entries.len() {
        let mut seen: BTreeSet<u32> = BTreeSet::new();
        let mut best = None;
        for (j, e) in entries.iter().enumerate().skip(i) {
            if e.page != entries[i].page || !e.numbers.iter().all(|n| seen.insert(*n)) {
                break;
            }
            let k = seen.len() as u32;
            let whole = seen.first() == Some(&1) && seen.last() == Some(&k);
            if j > i && whole && accept(k) {
                best = Some((i..=j).collect());
            }
        }
        // Pins have names of their own: not all one, not rows of a table of letters or bits.
        let distinct = |r: &Vec<usize>| {
            let names: BTreeSet<&str> = r.iter().map(|&x| entries[x].name.as_str()).collect();
            let letter = |n: &str| n.chars().filter(|c| c.is_alphabetic()).count() < 2;
            let terminals =
                |n: &str| ["G", "D", "S", "B", "C", "E", "A", "K"].contains(&n.to_uppercase().as_str());
            names.len() >= 2
                && (!names.iter().all(|n| letter(n)) || {
                    let sets: [&[&str]; 3] = [&["G", "D", "S"], &["B", "C", "E"], &["A", "K"]];
                    names.iter().all(|n| terminals(n))
                        && sets
                            .iter()
                            .any(|s| names.iter().all(|n| s.contains(&n.to_uppercase().as_str())))
                })
        };
        if let Some(b) = best.filter(distinct) {
            return Some(b);
        }
    }
    None
}

/// All entries of a column headed `Pin`, when they number `n` pins in rising order and name each.
fn ascending(entries: &[Entry], n: u32) -> Option<Vec<usize>> {
    // The list ends where a number has no name or falls back (the next table).
    let len = entries
        .iter()
        .scan(0, |last, e| {
            let up = !e.name.is_empty()
                && e.numbers.windows(2).all(|w| w[0] < w[1])
                && e.numbers.first().is_some_and(|f| f > last);
            *last = e.numbers.last().copied().unwrap_or(0);
            up.then_some(())
        })
        .count();
    let numbers: usize = entries[..len].iter().map(|e| e.numbers.len()).sum();
    (len >= 2 && numbers as u32 == n).then(|| (0..len).collect())
}

fn rows_of(entries: &[Entry], picked: &[usize]) -> Vec<PinRow> {
    let mut out: Vec<PinRow> = picked
        .iter()
        .flat_map(|&i| {
            let e = &entries[i];
            // `A0–A1` beside `7,6`: one name each, in the order written.
            let group = crate::pins::group_names(&e.name, e.numbers.len());
            e.numbers.iter().enumerate().map(move |(k, n)| {
                let name = match &group {
                    Some(g) if g.len() > 1 => g[k].clone(),
                    _ => e.name.clone(),
                };
                PinRow {
                    number: n.to_string(),
                    pin_type: pin_type(&name, ""),
                    name,
                    description: String::new(),
                    page: e.page,
                    bbox: Some(e.bbox),
                }
            })
        })
        .collect();
    out.sort_by_key(|r| r.number.parse::<u32>().unwrap_or(u32::MAX));
    out
}

fn mid(r: &Row) -> f32 {
    r.center()
}

/// Lists in columns: number cells one under the other, each with the name of its pin right before or right
/// after it, on the same side throughout. A list that ends in a comma goes on in the next cell below.
fn columns(doc: &PageText, count: u32, accept: &dyn Fn(u32) -> bool) -> Option<Vec<PinRow>> {
    let pin_head = rx!(r"(?i)^(?:pin|pins|pin\s*(?:no\.?|number|#|nr\.?)|terminal)$");
    struct Cell {
        numbers: Vec<u32>,
        open: bool,
        x: [f32; 2],
        y: f32,
        left: Option<String>,
        right: Option<String>,
        bbox: [f32; 4],
    }
    for page in &doc.pages {
        let mut cells: Vec<Cell> = Vec::new();
        let mut heads: Vec<[f32; 4]> = Vec::new();
        for r in crate::drawing::subscripts_joined(&layout::rows(page)) {
            let cs = layout::cells(&r.words);
            heads.extend(
                cs.iter()
                    .filter(|c| pin_head.is_match(c.text().trim()))
                    .filter_map(|c| union(&c.words)),
            );
            for (i, c) in cs.iter().enumerate() {
                let text = c.text();
                let Some(numbers) = number_list(&text) else {
                    continue;
                };
                let name = |j: Option<usize>| {
                    j.and_then(|j| cs.get(j))
                        .map(layout::Cell::text)
                        .filter(|t| number_list(t).is_none())
                        .and_then(|t| leading_name(&t))
                };
                cells.push(Cell {
                    numbers,
                    open: text.trim_end().ends_with(','),
                    x: [c.x0, c.x1],
                    y: mid(&r),
                    left: name(i.checked_sub(1)),
                    right: name(Some(i + 1)),
                    bbox: union(&c.words).unwrap_or([0.0; 4]),
                });
            }
        }
        let mut used = vec![false; cells.len()];
        for start in 0..cells.len() {
            if used[start] {
                continue;
            }
            let mut column = vec![start];
            for i in start + 1..cells.len() {
                let (last, c) = (&cells[column[column.len() - 1]], &cells[i]);
                let aligned = (last.x[0] - c.x[0]).abs() <= 6.0
                    || (last.x[1] - c.x[1]).abs() <= 6.0
                    || ((last.x[0] + last.x[1]) - (c.x[0] + c.x[1])).abs() <= 12.0;
                if !used[i] && aligned && c.y - last.y > 3.0 && c.y - last.y <= 60.0 {
                    column.push(i);
                }
            }
            if column.len() < 2 {
                continue;
            }
            for left in [true, false] {
                let mut entries: Vec<Entry> = Vec::new();
                let mut open = false;
                for &i in &column {
                    let c = &cells[i];
                    let name = if left { &c.left } else { &c.right };
                    match (name, entries.last_mut()) {
                        (None, Some(e)) if open => e.numbers.extend(&c.numbers),
                        (_, Some(e)) if open && name.as_deref() == Some(e.name.as_str()) => {
                            e.numbers.extend(&c.numbers)
                        }
                        // The words beside a wrapped list belong to the description.
                        (Some(_), Some(e)) if open && !left => e.numbers.extend(&c.numbers),
                        (Some(n), _) => entries.push(Entry {
                            name: n.clone(),
                            numbers: c.numbers.clone(),
                            page: page.number,
                            bbox: c.bbox,
                        }),
                        // A number without a name ends the list.
                        (None, _) => entries.push(Entry {
                            name: String::new(),
                            numbers: vec![0],
                            page: page.number,
                            bbox: c.bbox,
                        }),
                    }
                    open = c.open;
                }
                // Under `Pin` the numbers may leave out leads the case does not have (`1, 2, 4, 6` of a module).
                let headed = heads.iter().any(|h| {
                    let first = &cells[column[0]];
                    (h[0] - 6.0..h[2] + 6.0).contains(&((first.x[0] + first.x[1]) / 2.0))
                        && (0.0..30.0).contains(&(first.bbox[1] - h[3]))
                });
                if headed && let Some(p) = ascending(&entries, count) {
                    return Some(rows_of(&entries, &p));
                }
                if let Some(p) = partition(&entries, accept) {
                    return Some(rows_of(&entries, &p));
                }
            }
            for i in column {
                used[i] = true;
            }
        }
    }
    None
}

/// Captions at the leads of a package picture: `Gate` over, under or before `Pin 4`.
fn captions(doc: &PageText, accept: &dyn Fn(u32) -> bool) -> Option<Vec<PinRow>> {
    let caption = rx!(r"^(.*?)\s*\bPins?\s*(\d[\d\s,&~–−-]*?)(?:\s*(?:,|and|&)?\s*\(?[Tt]ab\)?)?$");
    for page in &doc.pages {
        // Phrases, not rows: the caption stands beside a drawing whose own words share its height.
        let cells: Vec<layout::Cell> = layout::rows(page)
            .iter()
            .flat_map(|r| layout::cells(&r.words))
            .collect();
        let boxes: Vec<[f32; 4]> = cells
            .iter()
            .map(|c| union(&c.words).unwrap_or([0.0; 4]))
            .collect();
        let mut entries: Vec<Entry> = Vec::new();
        for (i, c) in cells.iter().enumerate() {
            let text = c.text();
            let Some(m) = caption.captures(text.trim()) else {
                continue;
            };
            let Some(numbers) = number_list(&m[2]) else {
                continue;
            };
            let b = boxes[i];
            let h = (b[3] - b[1]).max(4.0);
            let name = if m[1].trim().is_empty() {
                (0..cells.len())
                    .filter(|&j| j != i)
                    .filter(|&j| {
                        let o = boxes[j];
                        let gap = (o[1] - b[3]).max(b[1] - o[3]);
                        o[0] < b[2] && b[0] < o[2] && gap < 1.2 * h && pin_like(&cells[j].text())
                    })
                    .filter(|&j| caption.captures(cells[j].text().trim()).is_none())
                    .min_by(|&p, &q| {
                        let d = |j: usize| (boxes[j][1] - b[1]).abs();
                        d(p).total_cmp(&d(q))
                    })
                    .map(|j| {
                        // `Driver` over `Source`: the sense lead, which must not carry the load.
                        let name = cells[j].text();
                        let over = |o: &[f32; 4]| {
                            o[0] < boxes[j][2]
                                && boxes[j][0] < o[2]
                                && (-2.0..0.8 * h).contains(&(boxes[j][1] - o[3]))
                        };
                        let first = (0..cells.len())
                            .filter(|&k| over(&boxes[k]))
                            .map(|k| cells[k].text())
                            .find(|t| rx!(r"(?i)^(?:driver|kelvin|power|signal)$").is_match(t.trim()));
                        match first {
                            Some(q) => format!("{} {name}", q.trim()),
                            None => name,
                        }
                    })
            } else {
                Some(m[1].to_owned()).filter(|t| pin_like(t))
            };
            let Some(name) = name else { continue };
            entries.push(Entry {
                name: crate::pins::clean_name(&name),
                numbers,
                page: page.number,
                bbox: b,
            });
        }
        entries.sort_by_key(|e| e.numbers.first().copied());
        entries.dedup_by(|a, b| a.numbers == b.numbers && a.name == b.name);
        if let Some(p) = partition(&entries, accept) {
            let mut rows = rows_of(&entries, &p);
            // `Drain` over `Tab`: a terminal without a number.
            let tab = (0..cells.len()).find_map(|i| {
                if !cells[i].text().trim().eq_ignore_ascii_case("tab") {
                    return None;
                }
                let j = (0..cells.len()).find(|&j| {
                    let gap = boxes[i][1] - boxes[j][3];
                    boxes[j][0] < boxes[i][2]
                        && boxes[i][0] < boxes[j][2]
                        && (-2.0..8.0).contains(&gap)
                        && pin_like(&cells[j].text())
                })?;
                Some((crate::pins::clean_name(&cells[j].text()), boxes[i]))
            });
            if let Some((name, bbox)) = tab
                && !rows.iter().any(|r| r.name == name)
            {
                rows.push(PinRow {
                    number: "TAB".into(),
                    pin_type: pin_type(&name, ""),
                    name,
                    description: String::new(),
                    page: page.number,
                    bbox: Some(bbox),
                });
            }
            return Some(rows);
        }
    }
    None
}

/// Assignments in one line: `1 = OUT, 2 = GND, 3 = V S`, `1=B 2=C 3=E`. A document of several series has one
/// line for each; the line that names the part, or the line above it, decides (`Pinning for TSOP25..:`).
fn assignments(doc: &PageText, mpn: &str, accept: &dyn Fn(u32) -> bool) -> Option<Vec<PinRow>> {
    let one = rx!(r"\b(\d{1,2})\s*=\s*([A-Za-z+\-−–][A-Za-z0-9+\-−–./()]*(?:\s[A-Za-z][A-Za-z.]*)?)");
    let up = mpn.to_uppercase();
    let names_part = |text: &str| {
        text.to_uppercase()
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | ';' | '/'))
            .map(|w| w.trim_end_matches(['.', '…', 'X']))
            .any(|w| w.len() >= 5 && w.chars().any(|c| c.is_ascii_digit()) && up.starts_with(w))
    };
    let mut found: Vec<(bool, Vec<PinRow>)> = Vec::new();
    for page in &doc.pages {
        let rows = crate::drawing::subscripts_joined(&layout::rows(page));
        for (i, r) in rows.iter().enumerate() {
            let text = r.text();
            let entries: Vec<Entry> = one
                .captures_iter(&text)
                .filter_map(|c| {
                    Some(Entry {
                        name: crate::pins::clean_name(&c[2]),
                        numbers: vec![c[1].parse().ok()?],
                        page: page.number,
                        bbox: r.bbox()?,
                    })
                })
                .filter(|e| pin_like(&e.name))
                .collect();
            if let Some(p) = partition(&entries, accept) {
                let named = names_part(&text) || i > 0 && names_part(&rows[i - 1].text());
                found.push((named, rows_of(&entries, &p)));
            }
        }
    }
    let same = |a: &[PinRow], b: &[PinRow]| {
        a.iter()
            .map(|r| (&r.number, &r.name))
            .eq(b.iter().map(|r| (&r.number, &r.name)))
    };
    let named: Vec<&Vec<PinRow>> = found.iter().filter(|f| f.0).map(|f| &f.1).collect();
    let all: Vec<&Vec<PinRow>> = found.iter().map(|f| &f.1).collect();
    let pick = if named.is_empty() { all } else { named };
    let first = pick.first()?;
    pick.iter().all(|p| same(p, first)).then(|| (*first).clone())
}
/// The pins of an `n`-terminal package where the document states them as such: a line of assignments or
/// captions that say `Pin`. A caption may number more leads than the caller counts (a library merges the
/// leads of one terminal).
pub(crate) fn stated(doc: &PageText, mpn: &str, n: u32) -> Option<Vec<PinRow>> {
    let at_least = |k: u32| k >= n.min(3) && k <= 64;
    assignments(doc, mpn, &|k| counts(k, n)).or_else(|| captions(doc, &at_least))
}

/// One sheet for several packages with a list each (`1 − Source`, `2 − Gate` over `TO-92`, `1 − Gate`,
/// `2 − Source` over `SOT-23`): the list whose nearest package name is the wanted one.
pub(crate) fn captioned(doc: &PageText, n: u32, want: &PackageName) -> Option<Vec<PinRow>> {
    let item = rx!(r"^(\d{1,2})\s*[.:)=\-–−]\s*([A-Za-z][A-Za-z0-9 +\-/]*)$");
    let middle = |b: &[f32; 4]| ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    for page in &doc.pages {
        let cells: Vec<(String, [f32; 4])> = layout::rows(page)
            .iter()
            .flat_map(|r| layout::cells(&r.words))
            .filter_map(|c| Some((c.text().trim().to_owned(), union(&c.words)?)))
            .collect();
        let items: Vec<(u32, String, [f32; 4])> = cells
            .iter()
            .filter_map(|(t, b)| {
                let m = item.captures(t)?;
                Some((m[1].parse().ok()?, m[2].trim().to_owned(), *b))
            })
            .filter(|(_, name, _)| pin_like(name))
            .collect();
        let mut lists: Vec<Vec<Entry>> = Vec::new();
        for first in items.iter().filter(|i| i.0 == 1) {
            let mut run = vec![first];
            for k in 2..=n {
                let last = run[run.len() - 1].2;
                let next = items.iter().find(|(m, _, b)| {
                    *m == k && (b[0] - last[0]).abs() < 6.0 && (3.0..20.0).contains(&(b[1] - last[1]))
                });
                run.extend(next);
            }
            if run.len() as u32 == n {
                lists.push(
                    run.into_iter()
                        .map(|(k, name, b)| Entry {
                            name: name.clone(),
                            numbers: vec![*k],
                            page: page.number,
                            bbox: *b,
                        })
                        .collect(),
                );
            }
        }
        let names = |l: &[Entry]| l.iter().map(|e| e.name.to_uppercase()).collect::<Vec<_>>();
        if lists.iter().all(|l| names(l) == names(&lists[0])) {
            continue;
        }
        let packages: Vec<(PackageName, (f32, f32))> = cells
            .iter()
            .filter_map(|(t, b)| {
                let key = crate::package::package_keys(t).into_iter().next()?.2;
                Some((key, middle(b)))
            })
            .collect();
        let of_want = |l: &&Vec<Entry>| {
            let (x, y) = middle(&l[l.len() / 2].bbox);
            let far = |p: &(PackageName, (f32, f32))| (p.1.0 - x).hypot(p.1.1 - y);
            packages
                .iter()
                .min_by(|a, b| far(a).total_cmp(&far(b)))
                .is_some_and(|p| p.0.agrees(want))
        };
        let mut fit = lists.iter().filter(of_want);
        if let Some(one) = fit.next()
            && fit.all(|l| names(l) == names(one))
        {
            return Some(rows_of(one, &(0..one.len()).collect::<Vec<_>>()));
        }
    }
    None
}
/// The pins of an `n`-terminal package as a list in columns.
pub(crate) fn listed(doc: &PageText, n: u32) -> Option<Vec<PinRow>> {
    columns(doc, n, &|k| counts(k, n))
}

/// A list of more leads than the `n` terminals the caller counts.
pub(crate) fn leads(doc: &PageText, n: u32) -> Option<Vec<PinRow>> {
    columns(doc, n, &|k| k > n && k <= 32)
}
/// The pad may be numbered or left out.
fn counts(k: u32, n: u32) -> bool {
    k == n || k == n + 1 && n >= 4 || k + 1 == n && n > 4
}
