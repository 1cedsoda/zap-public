//! What kind of document it is, guessed by script from its text layer: the strata of the quotas. How often the
//! guess is right is in `data/truth/COLLECTION.md`.

use super::category;
use super::sheet::{page_string, word_count};
use super::site::re;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use zs_extract::facts::DocumentFacts;
use zs_extract::{Extractor, Hint, OrderingTable, PageText, PinTable};

/// Raise it when a rule changes: the guesses are kept by document.
pub const VERSION: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinsIn {
    Table,
    Drawing,
    Picture,
    Scan,
    /// Two leads or a connector: nothing to assign.
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Strata {
    /// Of data/truth/taxonomy.toml, or `unknown`.
    pub category: String,
    pub pins_in: PinsIn,
    /// The most pins of any package named; 0 is unknown.
    pub pins: u32,
    pub packages: u32,
    pub pages: u32,
    /// The main one first.
    pub languages: Vec<String>,
    pub scan: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    /// The year is the file's, not one the sheet prints.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub year_of_file: bool,
}

impl Strata {
    pub fn decade(&self) -> String {
        match self.year {
            None => "unknown".into(),
            Some(y) if y < 1990 => "before 1990".into(),
            Some(y) => format!("{}s", y / 10 * 10),
        }
    }

    pub fn old(&self) -> bool {
        self.year.is_some_and(|y| y < 2000)
    }

    pub fn foreign(&self) -> bool {
        self.languages
            .first()
            .is_some_and(|l| matches!(l.as_str(), "zh" | "ja" | "de"))
    }
}

/// How many balls a pin list names (`A1` to `AE25`): many processors print the size of the package and not the
/// count. 0 when the names are no grid.
fn ball_map(text: &str) -> u32 {
    let mut rows: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    for c in re!(r"\b([A-HJ-NPRT-WY]|A[A-HJ-NPRT-WY])([1-9]|[1-4]\d)\b").captures_iter(text) {
        rows.entry(c[1].to_owned())
            .or_default()
            .insert(c[2].parse().unwrap_or(0));
    }
    rows.retain(|_, n| n.len() >= 6);
    let balls: usize = rows.values().map(BTreeSet::len).sum();
    if rows.len() >= 10 && balls > 100 {
        balls as u32
    } else {
        0
    }
}
/// What a family of packages has at most: `DFN2626` and `TSOP343` are sizes and part numbers.
fn most_leads(family: &str) -> u32 {
    let ends = |s: &str| family.ends_with(s);
    if ends("map") || ends("BGA") || ends("CSP") || ends("LGA") || ends("PGA") {
        3000
    } else if ends("QFP") {
        304
    } else if ends("QFN") || ends("MLF") {
        200
    } else if ends("DIP") {
        64
    } else {
        100
    }
}
/// Packages by name with their lead count, as (family, count).
fn packages(text: &str) -> BTreeMap<(String, u32), usize> {
    let after = re!(
        r"\b([A-Z]{0,3}BGA|[A-Z]{0,3}QFP|[A-Z]{0,2}QFN|[A-Z]{0,2}SON|DFN|[A-Z]{0,2}SSOP|TSOP|MSOP|SOIC|SOP|SOJ|PLCC|LCC|LGA|P?DIP|PGA|WLCSP|CSP|CLCC|MLF)[- _]?(\d{1,4})\b"
    );
    let before = re!(
        r"\b(\d{1,4})(?:[- ]?(?:pin|Pin|lead|Lead|ball|Ball|bump|PIN|LEAD|BALL)s?)?[- ]?(?:[A-Za-z-]{0,14} )?([A-Z]{0,3}BGA|[A-Z]{0,3}QFP|[A-Z]{0,2}QFN|[A-Z]{0,2}SON|DFN|[A-Z]{0,2}SSOP|TSOP|MSOP|SOIC|SOP|SOJ|PLCC|LGA|P?DIP|PGA|WLCSP|CSP|MLF)\b"
    );
    let alone = re!(r"\b(SOT|TO|SC|DO|SOD)-?(\d{2,3}[A-Z]{0,2}(?:-\d{1,2})?)\b");
    let mut out: BTreeMap<(String, u32), usize> = BTreeMap::new();
    for c in after.captures_iter(text) {
        *out.entry((c[1].to_owned(), c[2].parse().unwrap_or(0)))
            .or_default() += 1;
    }
    for c in before.captures_iter(text) {
        *out.entry((c[2].to_owned(), c[1].parse().unwrap_or(0)))
            .or_default() += 1;
    }
    for c in alone.captures_iter(text) {
        *out.entry((format!("{}{}", &c[1], &c[2]), 0)).or_default() += 1;
    }

    for c in re!(r"BGA-N(\d{2,4})\b").captures_iter(text) {
        *out.entry(("BGA".to_owned(), c[1].parse().unwrap_or(0)))
            .or_default() += 2;
    }
    // The package table and the older addendum of TI: `NFBGA (ZCA) | 113 |` and `ZQW 113 250 Green`.
    for c in re!(r"\b([A-Z]{0,3}(?:BGA|QFP|QFN))\s?\([A-Z]{2,4}\) ?\| ?(\d{2,4}) ?\|").captures_iter(text) {
        *out.entry((c[1].to_owned(), c[2].parse().unwrap_or(0)))
            .or_default() += 2;
    }
    for c in re!(r"\b[A-Z]{2,3} (\d{3,4}) \d{1,4} (?:Green|RoHS|ROHS|Non-|TBD|Pb-)").captures_iter(text) {
        *out.entry(("PBGA".to_owned(), c[1].parse().unwrap_or(0)))
            .or_default() += 2;
    }
    let grid = ball_map(text);
    if grid > 0 {
        *out.entry(("ball map".to_owned(), grid)).or_default() += 2;
    }
    out.retain(|(f, n), _| *n != 1 && *n <= most_leads(f));
    // `BGA2817` is an amplifier, `BGA256` a package: a bare name needs a second witness.
    let counted = stated_pins(&text.to_lowercase());
    let glued = |n: u32| {
        !counted.contains(&n)
            && !text.contains(&format!("BGA-{n}"))
            && !text.contains(&format!("BGA-N{n}"))
            && !text.contains(&format!("BGA {n}"))
            && !text.contains(&format!("{n}-BGA"))
            && !text.contains(&format!("{n} BGA"))
    };
    out.retain(|(f, n), _| f != "BGA" || *n < 1000 && !(*n > 100 && glued(*n)));
    out
}

fn stated_pins(low: &str) -> Vec<u32> {
    re!(r"\b(\d{2,4})[- ]?(?:pins?|leads?|balls?|bumps|pads|positions?|contacts|poles?)\b|\b(\d{2,4}) ?(?:引脚|管脚|脚|ピン|端子|芯|polig)")
        .captures_iter(low)
        .filter_map(|c| c.get(1).or(c.get(2))?.as_str().parse().ok())
        .filter(|n| (2..=3000).contains(n))
        .collect()
}

fn languages(t: &PageText) -> Vec<String> {
    let (mut han, mut kana, mut hangul, mut cyrillic, mut latin) = (0usize, 0, 0, 0, 0);
    let (mut de, mut en) = (0usize, 0usize);
    for l in t.pages.iter().take(12).flat_map(|p| &p.lines) {
        for c in l.text.chars() {
            match c as u32 {
                0x4E00..=0x9FFF => han += 1,
                0x3040..=0x30FF => kana += 1,
                0xAC00..=0xD7AF => hangul += 1,
                0x0400..=0x04FF => cyrillic += 1,
                _ if c.is_alphabetic() => latin += 1,
                _ => {}
            }
        }
        for w in l.text.split(|c: char| !c.is_alphabetic()) {
            match w.to_lowercase().as_str() {
                "der" | "die" | "das" | "und" | "für" | "mit" | "von" | "ist" | "nicht" | "auf" | "bei"
                | "werden" | "oder" | "eine" | "zur" | "nach" | "nennspannung" | "abmessungen"
                | "bestellnummer" | "gehäuse" | "anschluss" | "technische" | "daten" | "ausführung" => {
                    de += 1
                }
                "the" | "of" | "and" | "to" | "is" | "for" | "with" | "are" | "be" | "by" | "this"
                | "from" | "at" | "or" => en += 1,
                _ => {}
            }
        }
    }
    let letters = han + kana + hangul + cyrillic + latin;
    let mut out: Vec<(usize, &str)> = Vec::new();
    let part = |n: usize| n * 100 / letters.max(1);
    if part(han + kana) >= 8 {
        let ja = kana * 8 >= han + kana;
        out.push((1_000_000, if ja { "ja" } else { "zh" }));
    }
    if part(hangul) >= 8 {
        out.push((900_000, "ko"));
    }
    if part(cyrillic) >= 15 {
        out.push((800_000, "ru"));
    }
    if de >= 4 && de * 4 >= en {
        out.push((de * 2, "de"));
    }
    if en >= 8 || out.is_empty() && latin >= 20 {
        out.push((en, "en"));
    }
    out.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    out.into_iter().map(|(_, l)| l.to_owned()).collect()
}

fn output(cmd: &mut Command, input: Option<&[u8]>) -> Option<Vec<u8>> {
    let mut child = cmd
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let (Some(i), Some(mut pipe)) = (input, child.stdin.take()) {
        // tesseract reads all of it before it writes.
        let _ = pipe.write_all(i);
    }
    let out = child.wait_with_output().ok()?;
    (!out.stdout.is_empty()).then_some(out.stdout)
}

/// Whether most of the first pages are one picture from edge to edge. A picture under real text is a page
/// background unless it is stored the way scanners do.
fn scanned(pdf: &Path, t: &PageText) -> bool {
    let list = output(
        Command::new("pdfimages").args(["-list", "-l", "6"]).arg(pdf),
        None,
    )
    .unwrap_or_default();
    let mut covered: BTreeMap<usize, (f64, bool)> = BTreeMap::new();
    for l in String::from_utf8_lossy(&list).lines().skip(2) {
        let f: Vec<&str> = l.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|x| x.parse::<f64>().ok());
        let (Some(page), Some(w), Some(h), Some(xppi), Some(yppi)) =
            (num(0), num(3), num(4), num(12), num(13))
        else {
            continue;
        };
        if f.get(2) != Some(&"image") && f.get(2) != Some(&"stencil") || xppi < 1.0 || yppi < 1.0 {
            continue;
        }
        let e = covered.entry(page as usize).or_default();
        e.0 += w / xppi * 72.0 * h / yppi * 72.0;
        e.1 |= f.get(7) == Some(&"1") || matches!(f.get(8), Some(&"ccitt" | &"jbig2"));
    }
    let pages = t.pages.len().min(6);
    let hits = t
        .pages
        .iter()
        .take(6)
        .enumerate()
        .filter(|(i, p)| {
            let words: usize = p.lines.iter().map(|l| l.words.len()).sum();
            covered.get(&(i + 1)).is_some_and(|(area, bilevel)| {
                *area > 0.7 * f64::from(p.width * p.height) && (words < 25 || *bilevel)
            })
        })
        .count();
    hits * 2 > pages
}

/// The latest year a text dates itself with.
pub fn printed_year(text: &str) -> Option<u16> {
    let low = text.to_lowercase();
    let long = re!(
        r"(?:©|\(c\)|copyright|rev(?:ised|ision)?\.?|dated?|issued?|printed|jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t|tember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?|\d{1,2}[./-]|日期|年月)[ .,:/-]{0,3}(?:\d{1,2}[ .,/-]{1,2}){0,2}((?:19[6-9]|20[0-2])\d)\b"
    );
    let first = re!(r"\b((?:19[6-9]|20[0-2])\d)(?:[-/. ]{1,2}\d{1,2}[-/. ]{1,2}\d{1,2}\b| ?年)");
    let short = re!(r"\b\d{1,2}[/-]\d{1,2}[/-]([6-9]\d)\b");
    long.captures_iter(&low)
        .chain(first.captures_iter(&low))
        .filter_map(|c| c[1].parse().ok())
        .chain(
            short
                .captures_iter(&low)
                .filter_map(|c| c[1].parse::<u16>().ok().map(|y| 1900 + y)),
        )
        .filter(|y| *y <= 2026)
        .max()
}

/// The latest date that is one beyond doubt. A year before 2000 is rare enough that most of the first guesses are
/// something else: `1850-1990` MHz, `DIN EN 1993-1-8`, the first year of `©1999-2019`.
fn surely_dated(text: &str) -> Option<u16> {
    let long = re!(
        r"(?i)(?:(?:©|\(c\)|copyright)\s*(?:\d{4}\s*[-–]\s*)?|\b(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]{0,6}\.?,?\s*(?:\d{1,2}(?:st|nd|rd|th)?,?\s+)?|\b\d{1,2}[/.-]\d{1,2}[/.-]|\b(?:0[1-9]|1[0-2])/)((?:19[6-9]|20[0-2])\d)\b"
    );
    let short = re!(r"\b(?:0?[1-9]|[12]\d|3[01])([/-])(?:0?[1-9]|[12]\d|3[01])[/-]([6-9]\d|[0-2]\d)\b");
    let year = |c: &regex::Captures<'_>, i: usize| c[i].parse::<u16>().ok();
    long.captures_iter(text)
        .filter_map(|c| year(&c, 1))
        .chain(
            short
                .captures_iter(text)
                .filter_map(|c| year(&c, 2).map(|y| if y < 60 { 2000 + y } else { 1900 + y })),
        )
        .filter(|y| *y <= 2026)
        .max()
}
fn ocr(pdf: &Path, page: usize) -> String {
    let n = page.to_string();
    output(
        Command::new("pdftoppm")
            .args(["-r", "200", "-gray", "-f", &n, "-l", &n])
            .arg(pdf),
        None,
    )
    .and_then(|image| {
        output(
            // A page of hatching or noise keeps it busy for a quarter of an hour and more.
            Command::new("timeout")
                .args(["90", "tesseract", "-", "-", "--psm", "11", "-l", "eng+deu"])
                .env("OMP_THREAD_LIMIT", "1"),
            Some(&image),
        )
    })
    .map(|o| String::from_utf8_lossy(&o).into_owned())
    .unwrap_or_default()
}

/// Where the pins are assigned: the extractor finds a table; else a page with a pinout heading has the names
/// as text around a body, or has them in a picture.
fn pins_in(t: &PageText, pins: u32, scan: bool) -> Option<PinsIn> {
    if scan {
        return Some(PinsIn::Scan);
    }
    let table = PinTable.extract(t, &Hint::default()).map_or(0, |x| x.pins.len());
    if table >= 3 {
        return Some(PinsIn::Table);
    }
    let heading = re!(
        r"pin ?(?:configuration|assignment|out|description|function|connection|definition|name)|connection diagram|terminal (?:assignment|connection|function)|pinning|引脚|管脚|脚位|端子接続|端子配置|ピン配置|ピン接続|anschlussbelegung|pinbelegung"
    );
    let row = re!(r"(?m)^\s*[A-Z]?\d{1,3}(?:\s*[,/-]\s*\d{1,3})*\s+[A-Za-z][A-Za-z0-9_+/#-]{0,11}\b");
    let mut best = None;
    for (i, p) in t.pages.iter().enumerate().take(60) {
        let text = page_string(t, i);
        if !heading.is_match(&text.to_lowercase()) {
            continue;
        }
        let rows = zs_extract::page_rows(p).join("\n");
        if row.find_iter(&rows).count() >= 4 {
            return Some(PinsIn::Table);
        }
        // The numbers one after the other, each a word of its own.
        let words: BTreeSet<&str> = p
            .lines
            .iter()
            .flat_map(|l| &l.words)
            .map(|w| w.text.as_str())
            .collect();
        let run = (1..=200u32)
            .take_while(|n| words.contains(n.to_string().as_str()))
            .count();
        let enough = if pins > 2 { pins.min(8) as usize } else { 3 };
        best = Some(if run >= enough {
            PinsIn::Drawing
        } else {
            best.unwrap_or(PinsIn::Picture)
        });
        if best == Some(PinsIn::Drawing) {
            break;
        }
    }
    best
}

fn read_page(pdf: &Path, page: usize) -> Option<zs_extract::Page> {
    let text = ocr(pdf, page);
    let lines: Vec<zs_extract::Line> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let bbox = [0.0, 400.0, 600.0, 410.0];
            zs_extract::Line {
                text: l.to_owned(),
                bbox,
                words: l
                    .split_whitespace()
                    .map(|w| zs_extract::Word {
                        text: w.to_owned(),
                        bbox,
                    })
                    .collect(),
            }
        })
        .collect();
    (!lines.is_empty()).then_some(zs_extract::Page {
        number: 1,
        width: 600.0,
        height: 800.0,
        lines,
    })
}

/// The first page as OCR reads it. Tesseract has English and German here, so a Japanese or Chinese scan
/// yields only its Latin words and numbers.
pub fn read_first_page(pdf: &Path) -> PageText {
    PageText {
        pages: vec![read_page(pdf, 1).unwrap_or(zs_extract::Page {
            number: 1,
            width: 600.0,
            height: 800.0,
            lines: Vec::new(),
        })],
        ocr: Vec::new(),
    }
}

/// The slow half, which knows no category yet.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Raw {
    strata: Strata,
    /// Whether the place of the pins was seen and not only supposed.
    assigned: bool,
    /// What OCR read in a scan.
    read: Option<PageText>,
}

/// The guess of the category on top, which is quick and changes more often.
pub fn finish(raw: &Raw, t: &PageText, name: &str, trail: &str, kind: &str) -> Strata {
    let mut s = raw.strata.clone();
    let seen = raw.read.as_ref().unwrap_or(t);
    s.category = category::guess(seen, name, trail, kind, s.pins).0;
    if category::few_pins(&s.category) && s.pins > 100 {
        s.pins = 0;
    }
    let two_leads = matches!(
        s.category.as_str(),
        "diode_rectifier_zener"
            | "tvs_esd_gdt"
            | "led_display"
            | "crystal_resonator_oscillator"
            | "buzzer_speaker_microphone_motor"
            | "switch_button_encoder"
            | "potentiometer_trimmer"
    );
    if s.old() {
        let seen = raw.read.as_ref().unwrap_or(t);
        let last = seen.pages.len().saturating_sub(1);
        let text: String = (0..3.min(last))
            .chain([last])
            .map(|p| page_string(seen, p) + "\n")
            .collect();
        let sure = surely_dated(&text);
        if sure.is_some() || !s.year_of_file {
            s.year = sure;
            s.year_of_file = false;
        }
    }
    if !s.scan && (category::without_pins(&s.category) || two_leads && !raw.assigned) {
        s.pins_in = PinsIn::None;
    }
    s
}

pub fn raw(pdf: &Path, t: &PageText, facts: &DocumentFacts) -> Raw {
    let words = word_count(t);
    let scan = scanned(pdf, t);
    let read = (scan && words < 25 * t.pages.len()).then(|| {
        // One page of a scan is enough to know what it is about; the last one often has the date.
        let mut p = read_first_page(pdf);
        p.pages.extend(read_page(pdf, t.pages.len()));
        p
    });
    let seen = read.as_ref().unwrap_or(t);
    let all: String = (0..seen.pages.len().min(150))
        .map(|p| page_string(seen, p) + "\n")
        .collect();
    let named = packages(&all);
    let most_named = named
        .iter()
        .filter(|((_, n), times)| *n <= 100 || **times >= 2)
        .map(|((_, n), _)| *n)
        .max()
        .unwrap_or(0);
    let front: String = (0..seen.pages.len().min(3))
        .map(|p| page_string(seen, p).to_lowercase() + "\n")
        .collect();
    let mut stated = stated_pins(&front);
    stated.sort_unstable();
    // `100 pins` once may be an order quantity or a test load; a package name is not.
    let most_stated = stated.last().copied().unwrap_or(0);
    let most_stated = if most_stated > 100 && stated.iter().filter(|n| **n == most_stated).count() < 2 {
        0
    } else {
        most_stated
    };

    let pins = most_named.max(most_stated);
    let ordered: BTreeSet<String> = OrderingTable
        .extract(t, &Hint::default())
        .map(|x| x.ordering)
        .unwrap_or_default()
        .into_iter()
        .map(|r| r.package)
        .filter(|p| !p.is_empty())
        .collect();
    let printed = facts.date.as_ref().filter(|d| d.page > 0);
    let of_file = facts.date.as_ref().filter(|d| d.page == 0);
    let year_of = |v: &str| v.get(..4).and_then(|y| y.parse::<u16>().ok());
    let edges = if t.pages.is_empty() {
        String::new()
    } else {
        format!(
            "{}\n{}",
            page_string(seen, 0),
            page_string(seen, seen.pages.len() - 1)
        )
    };
    let year = printed
        .and_then(|d| year_of(&d.value))
        .or_else(|| printed_year(&edges));
    // The date of a scan's file is the day it was scanned.
    let file_year = of_file.filter(|_| !scan).and_then(|d| year_of(&d.value));
    let place = pins_in(t, pins, scan);
    let strata = Strata {
        category: category::UNKNOWN.into(),
        pins_in: place.unwrap_or(PinsIn::Picture),
        pins,
        packages: (named.keys().filter(|(f, _)| f != "ball map").count().min(50) as u32)
            .max(ordered.len() as u32),
        pages: t.pages.len() as u32,
        languages: languages(seen),
        scan,
        year: year.or(file_year),
        year_of_file: year.is_none() && file_year.is_some(),
    };
    Raw {
        strata,
        assigned: place.is_some(),
        read,
    }
}

#[cfg(test)]
mod tests {
    use super::super::sheet::text_of;
    use super::*;

    #[test]
    fn languages_and_years() {
        let t =
            text_of(&["XR5 Leistungsrelais\nDas Relais ist für die Montage auf der Platine und mit Spule"]);
        assert_eq!(languages(&t), ["de"]);
        let t = text_of(&["贴片电阻 规格书\n额定功率 0.1W Chip Resistor"]);
        assert_eq!(languages(&t), ["zh"]);
        assert_eq!(
            printed_year("SDLS001 - OCTOBER 1976 - REVISED MARCH 1988"),
            Some(1988)
        );
        assert_eq!(printed_year("DRAWN 11-5-87 SCALE 1999 pcs"), Some(1987));
        assert_eq!(printed_year("2003 年 5 月"), Some(2003));
        assert_eq!(printed_year("order 1998 pieces"), None);
        assert_eq!(surely_dated("1850-1990 MHz, DIN EN 1993-1-8"), None);
        assert_eq!(surely_dated("©1999-2019 Code"), Some(2019));
        assert_eq!(surely_dated("©1999 V1.0.5 December 5th 2019"), Some(2019));
        assert_eq!(surely_dated("10-29-99 and 04-07-03"), Some(2003));
        assert_eq!(surely_dated("July 1993\n© NXP B.V. 2010"), Some(1993));
    }

    #[test]
    fn pins_by_package_name() {
        let p = packages("in a 144-pin LQFP, LQFP100 or FBGA-256 package; SOT-23");
        let have = |f: &str, n: u32| p.contains_key(&(f.to_owned(), n));
        assert!(have("LQFP", 144) && have("LQFP", 100) && have("FBGA", 256) && have("SOT23", 0));
        assert_eq!(stated_pins("a 48-pin and 100 引脚 part"), [48, 100]);
        let p = packages("BGA2817 amplifier, DFN2626 and TSOP343; ZQW (S-PBGA-N113)");
        assert_eq!(p.keys().collect::<Vec<_>>(), [&("BGA".to_owned(), 113)]);
        let p = packages("NFBGA (ZCA) | 113 | 250\nACTIVE LQFP PGE 144 60 RoHS & Green");
        assert!(p.contains_key(&("NFBGA".to_owned(), 113)));
        assert!(p.keys().any(|(_, n)| *n == 144));
        let list: String = "ABCDEFGHJKLM"
            .chars()
            .flat_map(|r| (1..=12).map(move |c| format!("{r}{c} VSS\n")))
            .collect();
        assert_eq!(ball_map(&list), 144);
        assert_eq!(ball_map("A1 B2 C3 pads of 12"), 0);
    }
}
