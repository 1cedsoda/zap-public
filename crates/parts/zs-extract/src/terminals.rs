//! Terminals named beside a picture where neither a table nor a two-column drawing holds them: the leads
//! of a transistor seen in perspective, letters under a package, and a module's `Pin | Function` box.
//! Each is accepted only when the geometry repeats (one step from number to number, one offset from
//! number to name), which the dimensions around the picture do not.

use crate::layout::{self, union};
use crate::package::package_keys;
use crate::{Page, PageText, PinRow, Word, pin_type};
use std::collections::BTreeMap;
use zs_identity::PackageName;

fn at(w: &Word) -> (f32, f32) {
    ((w.bbox[0] + w.bbox[2]) / 2.0, (w.bbox[1] + w.bbox[3]) / 2.0)
}

/// `G`, `D`, `S`, also numbered in a dual transistor (`S1`).
fn terminal(text: &str) -> bool {
    let mut c = text.chars();
    c.next().is_some_and(|c| "GDS".contains(c))
        && c.next().is_none_or(|c| matches!(c, '1' | '2'))
        && c.next().is_none()
}

fn row(number: u32, name: &str, page: u32, bbox: Option<[f32; 4]>) -> PinRow {
    PinRow {
        number: number.to_string(),
        name: name.to_owned(),
        pin_type: pin_type(name, ""),
        description: String::new(),
        page,
        bbox,
    }
}

type Lead<'a> = (u32, &'a Word);

/// The numbers `from`, `from + 1`, … on one line at one step, each with a letter at one offset.
fn chain<'a>(digits: &[Lead<'a>], letters: &[&'a Word], from: u32) -> Vec<Lead<'a>> {
    let mut best: (Vec<Lead<'a>>, f32) = (Vec::new(), f32::MAX);
    let starts = digits.iter().filter(|d| d.0 == from);
    for &(_, first) in starts {
        for &(_, second) in digits.iter().filter(|d| d.0 == from + 1) {
            let (a, b) = (at(first), at(second));
            let step = (b.0 - a.0, b.1 - a.1);
            if !(5.0..40.0).contains(&step.0.hypot(step.1)) {
                continue;
            }
            for letter in letters {
                let l = at(letter);
                let offset = (l.0 - a.0, l.1 - a.1);
                let far = offset.0.hypot(offset.1);
                if far > 14.0 {
                    continue;
                }
                let run: Vec<Lead<'a>> = (0u32..8)
                    .map_while(|k| {
                        let p = (a.0 + step.0 * k as f32, a.1 + step.1 * k as f32);
                        let near =
                            |w: &Word, x: f32, y: f32| (at(w).0 - x).abs() < 3.0 && (at(w).1 - y).abs() < 3.0;
                        digits.iter().find(|(n, w)| *n == from + k && near(w, p.0, p.1))?;
                        let name = letters.iter().find(|w| near(w, p.0 + offset.0, p.1 + offset.1))?;
                        Some((from + k, *name))
                    })
                    .collect();
                if run.len() > best.0.len() || run.len() == best.0.len() && far < best.1 {
                    best = (run, far);
                }
            }
        }
    }
    best.0
}

/// A power transistor in perspective: `1` to `4` along one edge with `S S S G` beside them, the other
/// edge numbered likewise or left as the drain.
pub(crate) fn perspective(doc: &PageText, n: u32) -> Option<Vec<PinRow>> {
    for page in doc.pages.iter().take(3) {
        let words: Vec<&Word> = page.lines.iter().flat_map(|l| l.words.iter()).collect();
        let letters: Vec<&Word> = words.iter().copied().filter(|w| terminal(&w.text)).collect();
        let digits: Vec<Lead> = words
            .iter()
            .filter_map(|w| {
                let k: u32 = w.text.parse().ok()?;
                (w.text.len() == 1 && (1..=8).contains(&k)).then_some((k, *w))
            })
            .collect();
        let mut leads = chain(&digits, &letters, 1);
        if leads.len() < 3 {
            continue;
        }
        let edge = leads.len() as u32;
        leads.extend(chain(&digits, &letters, edge + 1));
        let has = |c: char| leads.iter().any(|(_, w)| w.text.starts_with(c));
        if !has('G') || !has('S') && !has('D') {
            continue;
        }
        let bbox = union(leads.iter().map(|(_, w)| *w));
        let mut rows: Vec<PinRow> = leads
            .iter()
            .map(|(k, w)| row(*k, &w.text, page.number, bbox))
            .collect();
        // One transistor whose numbered leads are source and gate: what is left is the drain.
        let single = leads.iter().all(|(_, w)| w.text.len() == 1);
        if single && !has('D') {
            rows.extend((edge + 1..=n).map(|k| row(k, "D", page.number, bbox)));
        }
        if rows.len() as u32 >= n && rows.iter().any(|r| r.name.starts_with('D')) {
            return Some(rows);
        }
    }
    None
}

/// Leads with the number in the label on both sides of a picture: `S1 … 8D`, `S2 … 7D`.
pub(crate) fn flanking(doc: &PageText) -> Option<Vec<PinRow>> {
    let left = |w: &Word| {
        let (name, k) = w.text.split_at_checked(1)?;
        (terminal(name) && k.len() == 1).then(|| Some((k.parse::<u32>().ok()?, name.to_owned())))?
    };
    let right = |w: &Word| {
        let (k, name) = w.text.split_at_checked(1)?;
        (terminal(name) && name.len() == 1).then(|| Some((k.parse::<u32>().ok()?, name.to_owned())))?
    };
    for page in doc.pages.iter().take(3) {
        let words: Vec<&Word> = page.lines.iter().flat_map(|l| l.words.iter()).collect();
        let column = |read: &dyn Fn(&Word) -> Option<(u32, String)>, k: u32| {
            words
                .iter()
                .filter_map(|w| read(w).filter(|r| r.0 == k).map(|r| (*w, r.1)))
                .collect::<Vec<_>>()
        };
        for (first, _) in column(&left, 1) {
            let mut rows = Vec::new();
            for k in 1..=4u32 {
                let own = column(&left, k)
                    .into_iter()
                    .find(|(w, _)| (at(w).0 - at(first).0).abs() < 4.0);
                let Some((w, name)) = own else { break };
                let other = column(&right, 9 - k)
                    .into_iter()
                    .find(|(o, _)| (at(o).1 - at(w).1).abs() < 3.0 && at(o).0 > at(w).0);
                let Some((o, drain)) = other else { break };
                rows.push(row(k, &name, page.number, Some(w.bbox)));
                rows.push(row(9 - k, &drain, page.number, Some(o.bbox)));
            }
            if rows.len() == 8 {
                rows.sort_by_key(|r| r.number.parse::<u32>().unwrap_or(u32::MAX));
                return Some(rows);
            }
        }
    }
    None
}

/// `G D S` in a row under the leads with `Top View` below: a three-lead package is numbered from the left.
pub(crate) fn lettered(doc: &PageText) -> Option<Vec<PinRow>> {
    let page = doc.pages.first()?;
    let words: Vec<&Word> = page.lines.iter().flat_map(|l| l.words.iter()).collect();
    let letters: Vec<&Word> = words
        .iter()
        .copied()
        .filter(|w| terminal(&w.text) && w.text.len() == 1)
        .collect();
    let mut found: Vec<[&Word; 3]> = Vec::new();
    for a in &letters {
        for b in &letters {
            let step = at(b).0 - at(a).0;
            if !(8.0..40.0).contains(&step) || (at(b).1 - at(a).1).abs() > 1.0 {
                continue;
            }
            for c in &letters {
                if (at(c).0 - at(b).0 - step).abs() < 2.0 && (at(c).1 - at(b).1).abs() < 1.0 {
                    found.push([a, b, c]);
                }
            }
        }
    }
    let [one] = found.as_slice() else {
        return None;
    };
    let (x, y) = at(one[1]);
    let top_view = page.lines.iter().any(|l| {
        let t = l.text.to_lowercase();
        let c = (l.bbox[1] + l.bbox[3]) / 2.0;
        t.contains("top view")
            && l.bbox[0] < x + 20.0
            && l.bbox[2] > x - 20.0
            && (4.0..25.0).contains(&(c - y))
    });
    let mut kinds: Vec<&str> = one.iter().map(|w| w.text.as_str()).collect();
    kinds.sort_unstable();
    (top_view && kinds == ["D", "G", "S"]).then(|| {
        (1..)
            .zip(one)
            .map(|(k, w)| row(k, &w.text, page.number, Some(w.bbox)))
            .collect()
    })
}

/// The `Pin | Function` box beside a module's outline, or `Pin | Single | Dual` for a family with one and
/// two outputs, where the count tells which of the two the part is. The numbers follow the DIP grid and
/// leave gaps (`1, 2, 5, 7`); names are centred across the columns they hold for.
pub(crate) fn module_box(doc: &PageText, n: u32) -> Option<Vec<PinRow>> {
    const HEADS: &[&str] = &["function", "connection", "single", "dual", "triple"];
    for page in &doc.pages {
        let rows = layout::rows(page);
        for (i, head) in rows.iter().enumerate() {
            let cells = layout::cells(&head.words);
            for (c, pin) in cells.iter().enumerate() {
                if !matches!(
                    pin.text().trim().to_lowercase().as_str(),
                    "pin" | "pin#" | "pin #" | "pin no." | "pin no" | "pad #"
                ) {
                    continue;
                }
                let columns: Vec<f32> = cells[c + 1..]
                    .iter()
                    .take_while(|h| {
                        let t = h.text().to_lowercase();
                        HEADS.iter().any(|w| t.starts_with(w))
                    })
                    .map(|h| (h.x0 + h.x1) / 2.0)
                    .collect();
                if columns.is_empty() {
                    continue;
                }
                let x = (pin.x0 + pin.x1) / 2.0;
                let limit = cells
                    .get(c + 1 + columns.len())
                    .map_or(columns[columns.len() - 1] + 90.0, |h| h.x0 - 4.0);
                if let Some(rows) = read_box(&rows[i + 1..], head.center(), x, limit, &columns, n) {
                    return Some(rows);
                }
            }
        }
    }
    None
}

fn read_box(
    below: &[layout::Row],
    top: f32,
    x: f32,
    limit: f32,
    columns: &[f32],
    n: u32,
) -> Option<Vec<PinRow>> {
    let words: Vec<&Word> = below.iter().flat_map(|r| r.words.iter()).collect();
    let mut numbers: Vec<Lead> = Vec::new();
    let mut y = top;
    let mut under: Vec<&Word> = words
        .iter()
        .copied()
        .filter(|w| (at(w).0 - x).abs() < 8.0)
        .collect();
    under.sort_by(|a, b| at(a).1.total_cmp(&at(b).1));
    for w in under {
        let k = w.text.parse::<u32>().ok();
        let Some(k) = k.filter(|k| numbers.last().is_none_or(|l| *k > l.0)) else {
            break;
        };
        if at(w).1 - y > 32.0 {
            break;
        }
        y = at(w).1;
        numbers.push((k, w));
    }
    let page = below.first()?.page;
    let mut named: Vec<BTreeMap<u32, PinRow>> = vec![BTreeMap::new(); columns.len()];
    for (k, w) in &numbers {
        let mut beside: Vec<Word> = words
            .iter()
            .filter(|o| (at(o).1 - at(w).1).abs() < 5.5 && o.bbox[0] > w.bbox[2] + 2.0 && at(o).0 < limit)
            .map(|o| (*o).clone())
            .collect();
        beside.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
        for cell in layout::cells(&beside) {
            let mid = (cell.x0 + cell.x1) / 2.0;
            let name = cell.text().trim().trim_end_matches('*').trim().to_owned();
            let near = (0..columns.len())
                .min_by(|&a, &b| (columns[a] - mid).abs().total_cmp(&(columns[b] - mid).abs()))?;
            for (j, map) in named.iter_mut().enumerate() {
                let between = columns.len() == 2
                    && (mid - (columns[0] + columns[1]) / 2.0).abs() < 0.25 * (columns[1] - columns[0]);
                if j == near || between {
                    map.entry(*k)
                        .or_insert_with(|| row(*k, &name, page, union(cell.words.iter())));
                }
            }
        }
    }
    let absent = |r: &PinRow| {
        matches!(
            r.name.to_lowercase().as_str(),
            "no pin" | "omitted" | "not fitted" | "-" | "–" | "—"
        )
    };
    let mut fits: Vec<Vec<PinRow>> = named
        .into_iter()
        .map(|m| m.into_values().filter(|r| !absent(r)).collect::<Vec<_>>())
        .filter(|rows| {
            rows.len() as u32 == n
                && n >= 3
                // A sign drawn instead of written leaves `in` of `-Vin`.
                && !rows.iter().any(|r| r.name.starts_with(char::is_lowercase))
        })
        .collect();
    let same = |a: &[PinRow], b: &[PinRow]| {
        a.iter()
            .map(|r| (&r.number, &r.name))
            .eq(b.iter().map(|r| (&r.number, &r.name)))
    };
    let first = fits.pop()?;
    fits.iter().all(|o| same(o, &first)).then_some(first)
}

/// One drawing of a dual-row package.
struct Dual {
    page: u32,
    bbox: [f32; 4],
    names: BTreeMap<u32, String>,
}

/// The drawing of a dual-row package (SOIC, DIP, TSSOP, TSOP): `1` to `n/2` down one column at one pitch,
/// the rest up the other, the names outside (or inside) of both. The grid is the proof, so the names may
/// be anything. A high-voltage part leaves one lead out for the creepage (`4` over `2`).
pub(crate) fn dual(
    doc: &PageText,
    mpn: &str,
    n: u32,
    want: Option<&PackageName>,
    own: &[Vec<String>],
) -> Option<Vec<PinRow>> {
    let whole = |total: u32, absent: u32| {
        doc.pages
            .iter()
            .flat_map(|p| duals(p, total, absent))
            .collect::<Vec<_>>()
    };
    let mut found = Vec::new();
    if n.is_multiple_of(2) && (6..=100).contains(&n) {
        found = whole(n, 0);
    }
    // An exposed pad counts, but has no place in the grid.
    if found.is_empty() && n % 2 == 1 && n >= 9 {
        found = whole(n - 1, 0);
    }
    if found.is_empty() && n % 2 == 1 && (7..=15).contains(&n) {
        found = whole(n + 1, 1);
    }
    // Under the name of another package than the wanted one.
    if let Some(w) = want {
        found.retain(|f| {
            let text = |t: &str| package_keys(t).into_iter().map(|k| k.2).collect::<Vec<_>>();
            let named: Vec<PackageName> = doc
                .pages
                .iter()
                .filter(|p| p.number == f.page)
                .flat_map(|p| p.lines.iter())
                .filter(|l| {
                    l.bbox[0] < f.bbox[2]
                        && l.bbox[2] > f.bbox[0]
                        && l.bbox[1] < f.bbox[3] + 30.0
                        && l.bbox[3] > f.bbox[1] - 45.0
                })
                .flat_map(|l| text(&l.text))
                .collect();
            named.is_empty() || named.iter().any(|k| k.agrees(w))
        });
    }
    let first = found.first()?;
    let agree = found.iter().all(|f| f.names == first.names);
    let base = zs_identity::base_mpn(mpn).to_uppercase();
    let near = |f: &Dual, ok: &dyn Fn(&str) -> bool| {
        doc.pages
            .iter()
            .filter(|p| p.number == f.page)
            .flat_map(|p| p.lines.iter())
            .filter(|l| {
                l.bbox[0] < f.bbox[2]
                    && l.bbox[2] > f.bbox[0]
                    && l.bbox[1] < f.bbox[3] + 30.0
                    && l.bbox[3] > f.bbox[1] - 45.0
            })
            .any(|l| ok(&l.text))
    };
    let only = |ok: &dyn Fn(&str) -> bool| {
        let mut fit = found.iter().filter(|f| near(f, ok));
        let one = fit.next()?;
        fit.all(|f| f.names == one.names).then_some(one)
    };
    let pick = if agree {
        Some(first)
    } else {
        only(&|t| base.len() >= 5 && t.to_uppercase().contains(&base))
            .or_else(|| {
                let w = want?;
                only(&|t| package_keys(t).iter().any(|(_, _, k)| k.agrees(w)))
            })
            // The word of the part's ordering row (`32-pin TSOP`) in the drawing.
            .or_else(|| {
                only(&|t| {
                    t.split_whitespace().any(|x| {
                        let x = x.to_uppercase();
                        ["SOP", "SOIC", "DIP", "SON", "SO"].iter().any(|f| x.ends_with(f))
                            && own.iter().any(|r| r.contains(&x))
                    })
                })
            })
    }?;
    Some(
        pick.names
            .iter()
            .map(|(k, name)| row(*k, name, pick.page, Some(pick.bbox)))
            .collect(),
    )
}

fn duals(page: &Page, total: u32, absent: u32) -> Vec<Dual> {
    let words: Vec<&Word> = page
        .lines
        .iter()
        .flat_map(|l| l.words.iter())
        .filter(|w| !w.text.trim().is_empty())
        .collect();
    let numbers: Vec<Lead> = words
        .iter()
        .filter_map(|w| w.text.parse().ok().map(|k: u32| (k, *w)))
        .filter(|(k, _)| (1..=total).contains(k))
        .collect();
    let half = total / 2;
    let same_column = |a: &Word, b: &Word| {
        let d = |i: usize| (a.bbox[i] - b.bbox[i]).abs();
        d(0).min(d(2)).min((at(a).0 - at(b).0).abs()) < 2.5
    };
    let find = |k: u32, column: &Word, y: f32| {
        numbers
            .iter()
            .find(|(m, w)| *m == k && same_column(w, column) && (at(w).1 - y).abs() < 2.0)
            .map(|(_, w)| *w)
    };
    let mut out: Vec<Dual> = Vec::new();
    for &(_, one) in numbers.iter().filter(|x| x.0 == 1) {
        for &(_, last) in numbers.iter().filter(|x| x.0 == total) {
            let (a, b) = (at(one), at(last));
            if (a.1 - b.1).abs() > 2.0 || !(12.0..320.0).contains(&(b.0 - a.0)) {
                continue;
            }
            // The pitch, from the lowest pin of the first column.
            let Some(bottom) = numbers
                .iter()
                .find(|(k, w)| *k == half && same_column(w, one) && at(w).1 > a.1 + 5.0 * (half - 1) as f32)
            else {
                continue;
            };
            let pitch = (at(bottom.1).1 - a.1) / (half - 1) as f32;
            if pitch > 45.0 {
                continue;
            }
            let mut slots: Vec<(u32, &Word, bool)> = Vec::new();
            for i in 0..half {
                let y = a.1 + pitch * i as f32;
                slots.extend(find(i + 1, one, y).map(|w| (i + 1, w, true)));
                slots.extend(find(total - i, last, y).map(|w| (total - i, w, false)));
            }
            if slots.len() as u32 != total - absent {
                continue;
            }
            let label = |w: &Word, leftwards: bool| {
                let mut row: Vec<&Word> = words
                    .iter()
                    .copied()
                    .filter(|o| {
                        !std::ptr::eq(*o, w)
                            && (at(o).1 - at(w).1).abs() < 0.45 * pitch.min(16.0)
                            && if leftwards {
                                o.bbox[2] <= w.bbox[0] + 1.0
                            } else {
                                o.bbox[0] >= w.bbox[2] - 1.0
                            }
                    })
                    .collect();
                row.sort_by(|x, y| x.bbox[0].total_cmp(&y.bbox[0]));
                if leftwards {
                    row.reverse();
                }
                let h = (w.bbox[3] - w.bbox[1]).max(5.0);
                let mut edge = if leftwards { w.bbox[0] } else { w.bbox[2] };
                let mut reach = 4.0 * h;
                let mut name: Vec<&Word> = Vec::new();
                for o in row {
                    let gap = if leftwards {
                        edge - o.bbox[2]
                    } else {
                        o.bbox[0] - edge
                    };
                    // Names inside the body: each side has its half.
                    let inside = leftwards == (at(w).0 > (a.0 + b.0) / 2.0);
                    let across = inside && (at(o).0 > (a.0 + b.0) / 2.0) != (at(w).0 > (a.0 + b.0) / 2.0);
                    if gap > reach || across {
                        break;
                    }
                    edge = if leftwards { o.bbox[0] } else { o.bbox[2] };
                    reach = 0.5 * h;
                    name.push(o);
                }
                if leftwards {
                    name.reverse();
                }
                // An index set a line lower (`A` over `11`) is out of the row's reach.
                if let Some(last) = name.last()
                    && last.text.len() == 1
                    && last.text.chars().all(|c| c.is_ascii_uppercase())
                    && let Some(index) = words.iter().copied().find(|o| {
                        let (dx, dy) = (o.bbox[0] - last.bbox[2], at(o).1 - at(last).1);
                        (-1.0..2.5).contains(&dx)
                            && dy > 0.0
                            && dy < 0.8 * h
                            && o.text.len() <= 3
                            && o.text.chars().all(|c| c.is_ascii_alphanumeric())
                            && !slots.iter().any(|s| std::ptr::eq(s.1, *o))
                    })
                {
                    name.push(index);
                }
                let text = crate::pins::clean_name(&indexed(&name));
                (text.chars().any(|c| c.is_alphabetic() || "+-–−".contains(c)) && text.len() <= 40)
                    .then_some(text)
            };
            let read = |outside: bool| -> Option<BTreeMap<u32, String>> {
                slots
                    .iter()
                    .map(|(k, w, left)| label(w, *left == outside).map(|t| (*k, t)))
                    .collect()
            };
            let Some(names) = read(true).or_else(|| read(false)) else {
                continue;
            };
            let kinds: std::collections::BTreeSet<&String> = names.values().collect();
            if 3 * kinds.len() < names.len() {
                continue;
            }
            let bbox = union(slots.iter().map(|(_, w, _)| *w)).unwrap_or(one.bbox);
            out.push(Dual {
                page: page.number,
                bbox,
                names,
            });
        }
    }
    out
}

/// A ball grid seen from the top: the columns numbered in a row, the rows lettered in a column beside them,
/// a name at every crossing that holds a ball.
pub(crate) fn ball_map(doc: &PageText, n: u32) -> Option<Vec<PinRow>> {
    // JEDEC leaves out the letters that read as digits or as each other.
    const LETTERS: &[&str] = &[
        "A", "B", "C", "D", "E", "F", "G", "H", "J", "K", "L", "M", "N", "P", "R", "T", "U", "V", "W", "Y",
        "AA", "AB", "AC", "AD", "AE", "AF",
    ];
    for page in &doc.pages {
        let words: Vec<&Word> = page.lines.iter().flat_map(|l| l.words.iter()).collect();
        let letters: Vec<(usize, &Word)> = words
            .iter()
            .filter_map(|w| Some((LETTERS.iter().position(|l| *l == w.text)?, *w)))
            .collect();
        for one in words.iter().filter(|w| w.text == "1") {
            let columns = evenly(one, 0, &|k| {
                let k = k + 1;
                words
                    .iter()
                    .copied()
                    .filter(|w| w.text.parse() == Ok(k))
                    .collect()
            });
            if columns.len() < 3 {
                continue;
            }
            let step = (columns[columns.len() - 1] - columns[0]) / (columns.len() - 1) as f32;
            let head = at(one).1;
            for (_, a) in letters.iter().filter(|(i, w)| {
                *i == 0 && (at(w).1 - head).abs() < 3.0 * step.abs() && {
                    let x = at(w).0;
                    let (lo, hi) = (
                        columns[0].min(columns[columns.len() - 1]),
                        columns[0].max(columns[columns.len() - 1]),
                    );
                    x < lo && lo - x < 2.5 * step.abs() || x > hi && x - hi < 2.5 * step.abs()
                }
            }) {
                let rows = evenly(a, 1, &|k| {
                    letters
                        .iter()
                        .filter(|(i, _)| *i == k as usize)
                        .map(|(_, w)| *w)
                        .collect()
                });
                if rows.len() < 3 {
                    continue;
                }
                let height = (rows[rows.len() - 1] - rows[0]) / (rows.len() - 1) as f32;
                let mut out = Vec::new();
                for (r, y) in rows.iter().enumerate() {
                    for (c, x) in columns.iter().enumerate() {
                        let mut cell: Vec<&Word> = words
                            .iter()
                            .copied()
                            .filter(|w| {
                                (at(w).0 - x).abs() < 0.5 * step.abs()
                                    && (at(w).1 - y).abs() < 0.5 * height.abs()
                            })
                            .collect();
                        cell.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
                        let name = crate::pins::clean_name(&indexed(&cell));
                        if name.chars().any(char::is_alphabetic) && name.len() <= 40 {
                            let mut pin = row(0, &name, page.number, union(cell));
                            pin.number = format!("{}{}", LETTERS[r], c + 1);
                            out.push(pin);
                        }
                    }
                }
                if out.len() as u32 == n {
                    return Some(out);
                }
            }
        }
    }
    None
}

/// The positions along `axis` of a series (`1 2 3 …`, `A B C …`) that starts at `first` and goes on at one
/// step on one line; `nth` gives the words that could be its k-th member.
fn evenly<'a>(first: &Word, axis: usize, nth: &dyn Fn(u32) -> Vec<&'a Word>) -> Vec<f32> {
    let pos = |w: &Word| if axis == 0 { at(w) } else { (at(w).1, at(w).0) };
    let (start, line) = pos(first);
    let on_line = |w: &&&Word| (pos(w).1 - line).abs() < 3.0;
    let mut best = Vec::new();
    for second in nth(1).iter().filter(on_line) {
        let step = pos(second).0 - start;
        if !(8.0..80.0).contains(&step.abs()) {
            continue;
        }
        let mut line = vec![start, start + step];
        for k in 2.. {
            let expected = start + step * k as f32;
            let slack = 0.12 * step.abs() + 1.0;
            let Some(p) = nth(k)
                .iter()
                .filter(on_line)
                .map(|w| pos(w).0)
                .find(|p| (p - expected).abs() < slack * (1.0 + 0.15 * k as f32))
            else {
                break;
            };
            line.push(p);
        }
        if line.len() > best.len() {
            best = line;
        }
    }
    best
}

/// The words of a label as one name: an index (`A 16`, `V CC` set lower) belongs to its letter.
fn indexed(words: &[&Word]) -> String {
    let mut text = String::new();
    let mut before: Option<&Word> = None;
    for &o in words {
        if let Some(b) = before {
            let index = o.text.chars().all(|c| c.is_ascii_digit())
                || at(o).1 - at(b).1 > 1.0 && !o.text.starts_with('(');
            if !index || o.text.starts_with('[') {
                text.push(' ');
            }
        }
        text.push_str(&o.text);
        before = Some(o);
    }
    text
}
