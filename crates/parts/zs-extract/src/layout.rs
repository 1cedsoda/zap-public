//! Rows, cells and tables rebuilt from word boxes. pdftotext's own lines follow its reading-order flows,
//! which cut one table row into several pieces, so tables are recovered from word positions instead.

use crate::{Page, PageText, Word};
use regex::Regex;
use std::sync::OnceLock;

/// Words whose vertical centres fall into one band: one visual row of a page.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub page: u32,
    pub words: Vec<Word>,
    top: f32,
    bottom: f32,
}

impl Row {
    pub fn text(&self) -> String {
        join(&self.words)
    }
    pub fn center(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }
    pub fn bbox(&self) -> Option<[f32; 4]> {
        union(&self.words)
    }
    /// This row with the words of `other` (a value wrapped onto the next line).
    pub fn merged(&self, other: &Row) -> Row {
        let mut words = self.words.clone();
        words.extend(other.words.iter().cloned());
        Row {
            page: self.page,
            words,
            top: self.top.min(other.top),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

pub(crate) fn join<'a>(words: impl IntoIterator<Item = &'a Word>) -> String {
    words
        .into_iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn union<'a>(words: impl IntoIterator<Item = &'a Word>) -> Option<[f32; 4]> {
    words.into_iter().fold(None, |acc, w| {
        Some(match acc {
            None => w.bbox,
            Some(b) => [
                b[0].min(w.bbox[0]),
                b[1].min(w.bbox[1]),
                b[2].max(w.bbox[2]),
                b[3].max(w.bbox[3]),
            ],
        })
    })
}

fn yc(w: &Word) -> f32 {
    (w.bbox[1] + w.bbox[3]) / 2.0
}

pub(crate) fn rows(page: &Page) -> Vec<Row> {
    let mut words: Vec<Word> = page
        .lines
        .iter()
        .flat_map(|l| l.words.iter().cloned())
        // onsemi's older tables draw their rules with a font whose glyph reads as `Á`.
        .filter(|w| !w.text.trim().is_empty() && !w.text.chars().all(|c| c == 'Á'))
        .collect();
    words.sort_by(|a, b| yc(a).total_cmp(&yc(b)).then(a.bbox[0].total_cmp(&b.bbox[0])));
    let mut rows: Vec<Row> = Vec::new();
    for w in words {
        let c = yc(&w);
        let same = rows.last().is_some_and(|r| c <= r.bottom);
        if same {
            if let Some(r) = rows.last_mut() {
                r.words.push(w);
            }
        } else {
            rows.push(Row {
                page: page.number,
                top: w.bbox[1],
                bottom: w.bbox[3],
                words: vec![w],
            });
        }
    }
    for r in &mut rows {
        r.words.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
    }
    rows
}

/// Words of a row separated by less than a wide gap: one table cell or one phrase.
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub words: Vec<Word>,
    pub x0: f32,
    pub x1: f32,
}

impl Cell {
    pub fn text(&self) -> String {
        join(&self.words)
    }
    fn center(&self) -> f32 {
        (self.x0 + self.x1) / 2.0
    }
}

/// A word set along the page's height (package names over narrow columns).
fn upright(w: &Word) -> bool {
    w.bbox[3] - w.bbox[1] > 2.0 * (w.bbox[2] - w.bbox[0]) && w.text.chars().count() >= 4
}

pub(crate) fn cells(words: &[Word]) -> Vec<Cell> {
    let mut out: Vec<Cell> = Vec::new();
    for w in words {
        // A word set upright is as tall as it is long; its line height is its width.
        let h = if upright(w) {
            w.bbox[2] - w.bbox[0]
        } else {
            w.bbox[3] - w.bbox[1]
        }
        .max(4.0);
        let gap = (0.6 * h).max(4.0);
        let n = out.len();
        if n > 0 && w.bbox[0] - out[n - 1].x1 <= gap {
            out[n - 1].x1 = out[n - 1].x1.max(w.bbox[2]);
            out[n - 1].words.push(w.clone());
        } else {
            out.push(Cell {
                words: vec![w.clone()],
                x0: w.bbox[0],
                x1: w.bbox[2],
            });
        }
    }
    out
}

fn title_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(concat!(
            // A section number may stand before up to two words (`12.2 Atmel AT24C02C Ordering
            // Information`, `6.2 5V Electrical Parameters`); a plain title before one.
            r"(?i)^(?:\d+(?:\.\d+)*\.?\s*(?:\S+\s+){0,2}|(?:\S+\s+)?)(?:absolute maximum (?:ratings?|values?)|maximum ratings|limiting values|handling ratings|esd (?:ratings|performance)|pinning information|pin list|recommended operating conditions|operating conditions|",
            r"operating ratings|operating ranges?|electrical (?:characteristics|parameters)|thermal (?:information|characteristics|performance)|",
            r"ordering (?:information|code|guide)|order information|",
            r"pin (?:descriptions?|functions?|configurations?|assignments?|definitions?|information|out)|pinout|",
            r"(?:functional )?block diagram|typical (?:applications?|performance|characteristics|operating characteristics)|",
            r"application (?:information|notes?|circuit)|package (?:outline|information|dimensions)|marking information|",
            r"features|applications|description|detailed description|tape and reel|revision history|important notice|",
            r"mechanical data|suggested pad layout|极限参数|绝对最大(?:额定)?值|\p{Han}{0,4}工作条件|电气特性|电特性|电气参数|电参数)\b"
        ))
        .expect("valid regex")
    })
}

fn footer_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b\d+\s+of\s+\d+\b|©|document number").expect("valid regex"))
}

/// The first cell's text when it opens a known datasheet section. A one-word first cell of a row with
/// more cells is a column header (`Description`), not a title.
pub(crate) fn section_title(row: &Row) -> Option<String> {
    static NUM: OnceLock<Regex> = OnceLock::new();
    let num = NUM.get_or_init(|| Regex::new(r"^\d+(?:\.\d+)*\.?$").expect("valid regex"));
    let cs = cells(&row.words);
    let first = cs.first()?;
    let mut text = first.text();
    let mut rest = cs.len();
    let mut words = first.words.len();
    // TI sets the section number apart: `7.1` | `Absolute Maximum Ratings`.
    if num.is_match(text.trim())
        && let Some(second) = cs.get(1)
    {
        text = format!("{text} {}", second.text());
        rest -= 1;
        words += second.words.len();
    }
    let m = title_re().find(&text)?;
    // A sentence that quotes a title (`… under “Absolute Maximum Ratings” may cause …`) is no title.
    let quoted = text[m.end()..].starts_with(['”', '"', '’']) || text[..m.start()].contains(['“', '"']);
    // A row of short cells is a column header (`Ordering Code | Package | Voltage`), not a title.
    let header_row =
        !num.is_match(first.text().trim()) && cs.len() >= 3 && cs.iter().all(|c| c.words.len() <= 3);
    // A long title goes on in parentheses (`6.1 Absolute Maximum Value (Critical or exceeding …`).
    let paren = text[m.end()..].trim_start().starts_with('(');
    let titled = !quoted && !header_row && (words <= 10 || paren) && (rest == 1 || words >= 2);
    titled.then_some(text)
}

/// The section a row opens: a known title, or a numbered heading of any wording. Without the second a
/// table under `6.3.16 ADC 特性` would count to the last title known, pages before. A subheading of the
/// current section (`6.2.1 Voltage characteristics` under `6.2 Absolute maximum ratings`) opens none.
pub(crate) fn section_change(current: &str, row: &Row) -> Option<String> {
    static HEADING: OnceLock<Regex> = OnceLock::new();
    let re = HEADING.get_or_init(|| {
        Regex::new(r"^([1-9]\d?(?:\.[1-9]\d?){1,3})\.?\s+(?:\p{Han}|\p{L}{3})").expect("valid regex")
    });
    if let Some(t) = section_title(row) {
        return Some(t);
    }
    let text = row.text();
    if row.words.len() > 12 || cells(&row.words).len() > 3 {
        return None;
    }
    let number = re.captures(&text)?.get(1)?.as_str();
    let parent = re
        .captures(current)
        .is_some_and(|c| number.starts_with(&format!("{}.", &c[1])));
    (!parent).then_some(text)
}

fn is_title(row: &Row) -> bool {
    cells(&row.words).len() <= 2 && section_title(row).is_some()
}

fn is_stop(row: &Row, page_height: f32) -> bool {
    let t = row.text();
    let lower = t.trim_start_matches('*').to_lowercase();
    // Running footers sit in the bottom few percent of a page; a table never continues into them.
    is_title(row) || lower.starts_with("note") || row.top > page_height * 0.93 || footer_re().is_match(&t)
}

#[derive(Clone, Debug)]
pub(crate) struct Column {
    pub x0: f32,
    pub x1: f32,
    pub label: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Table {
    pub page: u32,
    /// The text of the last section title before the table (`Absolute Maximum Ratings (Note 5)`).
    pub section: String,
    pub columns: Vec<Column>,
    pub body: Vec<Row>,
}

impl Table {
    pub fn labels(&self) -> Vec<String> {
        self.columns.iter().map(|c| c.label.clone()).collect()
    }

    pub fn column_of(&self, w: &Word) -> usize {
        let c = (w.bbox[0] + w.bbox[2]) / 2.0;
        let dist = |col: &Column| {
            if c < col.x0 {
                col.x0 - c
            } else if c > col.x1 {
                c - col.x1
            } else {
                0.0
            }
        };
        let mut best = 0;
        for (i, col) in self.columns.iter().enumerate() {
            if dist(col) < dist(&self.columns[best]) {
                best = i;
            }
        }
        best
    }

    pub fn cell<'a>(&self, row: &'a Row, col: usize) -> Vec<&'a Word> {
        row.words.iter().filter(|w| self.column_of(w) == col).collect()
    }

    pub fn text(&self, row: &Row, col: usize) -> String {
        join(self.cell(row, col))
    }
}

/// Columns from the header cells and the body words: x ranges no word crosses separate columns. A span
/// that still holds several header cells of one header row is cut between them.
fn columns(header: &[Row], body: &[Row]) -> Vec<Column> {
    let hcells: Vec<(usize, Cell)> = header
        .iter()
        .enumerate()
        .flat_map(|(i, r)| cells(&r.words).into_iter().map(move |c| (i, c)))
        .collect();
    // A header cell over several cells of another header row (`Pin Number` over the package names)
    // groups columns; its width must not merge them.
    let mut spans: Vec<(f32, f32)> = hcells
        .iter()
        .filter(|(r, c)| {
            hcells
                .iter()
                .filter(|(r2, o)| r2 != r && o.center() >= c.x0 && o.center() <= c.x1)
                .count()
                < 2
        })
        .map(|(_, c)| (c.x0, c.x1))
        .collect();
    // A line of running text under or between the rows (a note, a group's title) crosses the columns
    // without saying anything about them.
    let running = |r: &Row| {
        let cs = cells(&r.words);
        let [c] = cs.as_slice() else { return false };
        c.words.len() >= 4
            && (0..header.len()).any(|h| {
                hcells
                    .iter()
                    .filter(|(i, o)| *i == h && o.center() >= c.x0 && o.center() <= c.x1)
                    .count()
                    >= 2
            })
    };
    spans.extend(
        body.iter()
            .filter(|r| !running(r))
            .flat_map(|r| r.words.iter().map(|w| (w.bbox[0], w.bbox[2]))),
    );
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (a, b) in spans {
        let n = merged.len();
        if n > 0 && a <= merged[n - 1].1 + 3.0 {
            merged[n - 1].1 = merged[n - 1].1.max(b);
        } else {
            merged.push((a, b));
        }
    }
    let mut cols = Vec::new();
    for (a, b) in merged {
        let inside: Vec<usize> = (0..hcells.len())
            .filter(|&k| {
                let m = hcells[k].1.center();
                m >= a && m <= b
            })
            .collect();
        let mut best: Vec<usize> = Vec::new();
        for r in 0..header.len() {
            let in_row: Vec<usize> = inside.iter().copied().filter(|&k| hcells[k].0 == r).collect();
            if in_row.len() > best.len() {
                best = in_row;
            }
        }
        best.sort_by(|&p, &q| hcells[p].1.x0.total_cmp(&hcells[q].1.x0));
        let mut x = a;
        for pair in best.windows(2) {
            let cut = (hcells[pair[0]].1.x1 + hcells[pair[1]].1.x0) / 2.0;
            cols.push(Column {
                x0: x,
                x1: cut,
                label: String::new(),
            });
            x = cut;
        }
        cols.push(Column {
            x0: x,
            x1: b,
            label: String::new(),
        });
    }
    // A header cell whose centre falls between columns (a group header over a gap) labels the
    // nearest one.
    let home: Vec<Option<usize>> = hcells
        .iter()
        .map(|(_, c)| {
            let m = c.center();
            let dist = |col: &Column| {
                if m < col.x0 {
                    col.x0 - m
                } else if m > col.x1 {
                    m - col.x1
                } else {
                    0.0
                }
            };
            (0..cols.len()).min_by(|&a, &b| dist(&cols[a]).total_cmp(&dist(&cols[b])))
        })
        .collect();
    for (ci, col) in cols.iter_mut().enumerate() {
        let mut parts: Vec<usize> = (0..hcells.len()).filter(|&k| home[k] == Some(ci)).collect();
        parts.sort_by(|&p, &q| {
            hcells[p]
                .0
                .cmp(&hcells[q].0)
                .then(hcells[p].1.x0.total_cmp(&hcells[q].1.x0))
        });
        col.label = parts
            .iter()
            .map(|&k| hcells[k].1.text())
            .collect::<Vec<_>>()
            .join(" ");
    }
    cols
}

/// A column of a pin multiplexing table that is neither number nor name.
pub(crate) fn is_mux(label: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:(?:ALT|AF)\s?\d{1,2}|default|ezport)$").expect("valid regex"))
        .is_match(label.trim())
}

fn header_like(row: &Row, kw: &dyn Fn(&str) -> bool) -> bool {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    // A signed or decimal number is a value (`V SS -0.3~V SS +9.0`): the row is the first of the
    // body, even when its symbol cells look like keywords.
    let value = VALUE
        .get_or_init(|| Regex::new(r"(?:^|[\s~(])(?:[-+−–±]\d|\d+\.\d+(?:$|[\s~)]))").expect("valid regex"));
    let cs = cells(&row.words);
    // `Table 4-1. Pin Functions` over the header is the table's caption.
    static CAPTION: OnceLock<Regex> = OnceLock::new();
    let caption = CAPTION.get_or_init(|| Regex::new(r"(?i)^(?:table\s+\d|表\s*\d)").expect("valid regex"));
    if cs.len() == 1 && caption.is_match(&cs[0].text()) {
        return false;
    }
    if cs.is_empty() || is_title(row) || cs.iter().any(|c| value.is_match(&c.text())) {
        return false;
    }
    // A header may hold a cell of its own (`N−Channel`, `Power Domain`, a long description heading)
    // among enough keyword cells; a cell of several keywords (`SSOP20 SOP16 ESSOP10 SOP8`) counts
    // each.
    // A multiplexing table heads its columns `80 | 64 | Pin Name | Default | ALT0 | ALT1` over the packages'
    // families: the counts belong to it.
    let mux = cs.iter().filter(|c| is_mux(&c.text())).count() >= 2;
    let mut known = 0;
    let mut other = 0;
    for c in &cs {
        let t = c.text();
        if mux && (is_mux(&t) || t.parse::<u32>().is_ok()) {
            known += 1;
        } else if c.words.len() <= 4 && kw(&t) {
            known += c.words.iter().filter(|w| kw(&w.text)).count().max(1);
        } else {
            other += 1;
        }
    }
    known > 0 && (other == 0 || known >= 3 && 2 * other <= known)
}

/// A row of the body whose description reads like a header (`14 | I | BF, CL | Input pin for …`): it has
/// a number of its own beside cells that are no keywords.
fn first_pin(row: &Row, kw: &dyn Fn(&str) -> bool) -> bool {
    let texts: Vec<String> = cells(&row.words).iter().map(Cell::text).collect();
    let number = |t: &String| t.trim().parse::<u32>().is_ok();
    texts.iter().any(number)
        && texts
            .iter()
            .any(|t| !number(t) && !is_mux(t) && (!kw(t) || t.split_whitespace().count() > 4))
}

/// `Pin Symbol` set so close that its cells `1 GND` read as one column: a column of numbers and one of names.
fn parted(mut t: Table) -> Table {
    static PAIR: OnceLock<Regex> = OnceLock::new();
    let pair =
        PAIR.get_or_init(|| Regex::new(r"(?i)^(pin|no\.?|pin no\.?) (symbol|name)$").expect("valid regex"));
    let number = |w: &Word| w.text.parse::<u32>().is_ok();
    for i in (0..t.columns.len()).rev() {
        let Some(m) = pair.captures(&t.columns[i].label) else {
            continue;
        };
        let (left, right) = (m[1].to_owned(), m[2].to_owned());
        let cells: Vec<Vec<&Word>> = t
            .body
            .iter()
            .map(|r| t.cell(r, i))
            .filter(|c| !c.is_empty())
            .collect();
        let firsts: Vec<&Word> = cells
            .iter()
            .filter(|c| c.len() >= 2 && number(c[0]) && !number(c[1]))
            .map(|c| c[0])
            .collect();
        if firsts.len() < 3 || 4 * firsts.len() < 3 * cells.len() {
            continue;
        }
        let edge = firsts.iter().map(|w| w.bbox[2]).fold(f32::MIN, f32::max);
        // Every name has to stand right of every number, or there is one column.
        let names = cells
            .iter()
            .flat_map(|c| c.iter().filter(|w| !number(w)))
            .map(|w| w.bbox[0])
            .fold(f32::MAX, f32::min);
        if names <= edge {
            continue;
        }
        let whole = t.columns[i].clone();
        t.columns[i] = Column {
            x0: whole.x0,
            x1: edge,
            label: left,
        };
        t.columns.insert(
            i + 1,
            Column {
                x0: names,
                x1: whole.x1.max(names),
                label: right,
            },
        );
    }
    t
}
/// A table set in halves or thirds under a repeated header (`Ball | Symbol | Ball | Symbol`) as one table each.
pub(crate) fn unfolded(tables: Vec<Table>) -> Vec<Table> {
    tables
        .into_iter()
        .flat_map(|t| {
            let t = parted(t);
            let labels = t.labels();
            let period = |ls: &[String]| {
                (2..=ls.len() / 2)
                    .find(|k| ls.len().is_multiple_of(*k) && ls.chunks(*k).all(|c| *c == ls[..*k]))
            };
            // Running text beside the table is no column of it.
            let beside =
                usize::from(labels.first().is_some_and(|l| l.trim().is_empty()) && period(&labels).is_none());
            let Some(k) = period(&labels[beside.min(labels.len())..]) else {
                return vec![t];
            };
            (0..(labels.len() - beside) / k)
                .map(|i| {
                    let first = beside + i * k;
                    let from = if first == 0 {
                        f32::MIN
                    } else {
                        t.columns[first].x0 - 2.0
                    };
                    let to = t.columns.get(first + k).map_or(f32::MAX, |c| c.x0 - 2.0);
                    let part = |r: &Row| {
                        let words: Vec<Word> = r
                            .words
                            .iter()
                            .filter(|w| (from..to).contains(&w.bbox[0]))
                            .cloned()
                            .collect();
                        (!words.is_empty()).then(|| Row { words, ..r.clone() })
                    };
                    Table {
                        page: t.page,
                        section: t.section.clone(),
                        columns: t.columns[first..first + k].to_vec(),
                        body: t.body.iter().filter_map(part).collect(),
                    }
                })
                .collect()
        })
        .collect()
}
/// The header band starting at row `i`: up to five keyword rows close together.
fn band_end(rows: &[Row], i: usize, kw: &dyn Fn(&str) -> bool) -> usize {
    let mut end = i;
    while end < rows.len() && end - i < 5 && rows[end].top - rows[i].top <= 45.0 {
        if header_like(&rows[end], kw) && !(end > i && first_pin(&rows[end], kw)) {
            end += 1;
        } else if end > i
            && rows.get(end + 1).is_some_and(|r| {
                r.top < rows[end].bottom && r.words.iter().any(upright) && header_like(r, kw)
            })
        {
            // The second line of a cell (`Reset` / `state`) beside upright package names, whose middle
            // lies lower.
            end += 2;
        } else {
            break;
        }
    }
    end
}

fn band_texts(band: &[Row]) -> Vec<String> {
    band.iter()
        .flat_map(|r| cells(&r.words))
        .map(|c| c.text())
        .collect()
}

fn body_end(
    rows: &[Row],
    start: usize,
    page_height: f32,
    band_x1: f32,
    kw: &dyn Fn(&str) -> bool,
    header: &dyn Fn(&[String]) -> bool,
) -> usize {
    let mut j = start;
    let mut dists: Vec<f32> = Vec::new();
    // Upright labels make a header taller than a line.
    let mut prev = start
        .checked_sub(1)
        .map_or(0.0, |i| rows[i].top.max(rows[i].bottom - 14.0));
    while j < rows.len() {
        let r = &rows[j];
        // A caption beside the table (`MARKING DIAGRAM & PIN ASSIGNMENT` right of it, RP2040's
        // `Table 627. Absolute maximum ratings for …` in the left margin) does not end it.
        let beside = (r.words.first().is_some_and(|w| w.bbox[0] > band_x1)
            || r.words.last().is_some_and(|w| {
                rows[start.saturating_sub(1)..j]
                    .iter()
                    .filter_map(|p| p.words.first())
                    .all(|p| w.bbox[2] < p.bbox[0])
            }))
            && section_title(r).is_some();
        // A note inside a description column (`Note: LOW on RTCK …`) is part of its cell.
        let edge = start
            .checked_sub(1)
            .and_then(|i| rows[i].words.first())
            .map_or(0.0, |w| w.bbox[0]);
        let in_cell = r
            .words
            .first()
            .is_some_and(|w| w.bbox[0] > edge + 60.0 && w.text.to_lowercase().starts_with("note"))
            && !is_title(r)
            && r.top <= page_height * 0.93;
        // The header may start further right (`MIN | MAX | UNIT`) than the rows.
        let left = rows[start..j]
            .iter()
            .filter_map(|r| r.words.first())
            .map(|w| w.bbox[0])
            .fold(edge, f32::min);
        // `(1) I = input, O = output`: a footnote at the table's edge runs across its columns.
        let footnote = j > start
            && r.words.len() >= 5
            && r.words.first().is_some_and(|w| {
                w.bbox[0] < left + 12.0
                    && w.text
                        .strip_prefix(['(', '['])
                        .and_then(|s| s.strip_suffix([')', ']']))
                        .is_some_and(|s| s.len() <= 2 && s.parse::<u32>().is_ok())
            });
        if footnote || is_stop(r, page_height) && !beside && !in_cell {
            break;
        }
        // The header of the next table (a second package's pin table right below the first).
        if j > start && cells(&r.words).len() >= 2 {
            let end = band_end(rows, j, kw);
            if end > j && header(&band_texts(&rows[j..end])) {
                break;
            }
        }
        let d = r.top - prev;
        let mut ds: Vec<f32> = dists.iter().copied().filter(|&x| x >= 4.0).collect();
        ds.sort_by(f32::total_cmp);
        let med = if ds.is_empty() { 14.0 } else { ds[ds.len() / 2] };
        if d > (3.0 * med).clamp(32.0, 48.0) {
            break;
        }
        dists.push(d);
        prev = r.top;
        j += 1;
    }
    j
}

/// `Table 2. Operating conditions` right over a header says what the values are, whatever the chapter
/// (`Absolute maximum ratings and operating conditions`) is called.
fn captioned(rows: &[Row], header: usize) -> Option<String> {
    static CAPTION: OnceLock<Regex> = OnceLock::new();
    let caption = CAPTION.get_or_init(|| {
        Regex::new(r"(?i)^table\s+\d+[.:]?\s+((?:recommended\s+)?operating\s+conditions|absolute\s+maximum\s+ratings)\b.*$")
            .expect("valid regex")
    });
    let above = rows.get(header.checked_sub(1)?)?;
    (rows[header].top - above.bottom < 20.0)
        .then(|| caption.captures(above.text().trim()).map(|c| c[1].to_owned()))
        .flatten()
}
/// Every table in the document whose header band (up to three rows of keyword cells, `kw`) satisfies
/// `header` (given the band's cell texts).
pub(crate) fn tables(
    doc: &PageText,
    kw: &dyn Fn(&str) -> bool,
    header: &dyn Fn(&[String]) -> bool,
) -> Vec<Table> {
    let mut out = Vec::new();
    let mut section = String::new();
    for page in &doc.pages {
        let rows = rows(page);
        let mut i = 0;
        while i < rows.len() {
            if let Some(t) = section_change(&section, &rows[i]) {
                section = t;
                i += 1;
                continue;
            }
            let end = band_end(&rows, i, kw);
            if end > i {
                let band = &rows[i..end];
                let texts = band_texts(band);
                if header(&texts) {
                    let band_x1 = band
                        .iter()
                        .flat_map(|r| r.words.iter())
                        .map(|w| w.bbox[2])
                        .fold(f32::MIN, f32::max);
                    let stop = body_end(&rows, end, page.height, band_x1, kw, header);
                    let body = rows[end..stop].to_vec();
                    out.push(Table {
                        page: page.number,
                        section: captioned(&rows, i).unwrap_or_else(|| section.clone()),
                        columns: columns(band, &body),
                        body,
                    });
                    i = stop.max(i + 1);
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

/// Tables as text, one block per table with its columns: for the accuracy harness's dumps.
pub(crate) fn describe(tables: &[Table]) -> String {
    let mut s = String::new();
    for t in tables {
        s.push_str(&format!("== p{} [{}] {:?}\n", t.page, t.section, t.labels()));
        for r in &t.body {
            let cells: Vec<String> = (0..t.columns.len()).map(|c| t.text(r, c)).collect();
            s.push_str(&format!("   {cells:?}\n"));
        }
    }
    s
}

/// Rows of one page as their cells: for the accuracy harness's dumps.
pub(crate) fn describe_rows(doc: &PageText, page: u32) -> String {
    let mut s = String::new();
    for p in doc.pages.iter().filter(|p| p.number == page) {
        for r in rows(p) {
            let cs: Vec<String> = cells(&r.words).iter().map(Cell::text).collect();
            s.push_str(&format!("{:6.1} {cs:?}\n", r.top));
        }
    }
    s
}
