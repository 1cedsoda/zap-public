//! What a document says about itself: language, revision and date, each with the place it was read
//! from. Nothing is stored here; a caller that has several documents for a part compares these.

use crate::{Line, Page, PageText, layout, pdf};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Bump when the same document can give another answer.
pub const FACTS_VERSION: u32 = 2;

/// The PDF's information dictionary as `pdfinfo` prints it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    pub fields: BTreeMap<String, String>,
}

/// One fact and its anchor: a line of a page, or a metadata field (`page` 0, no box).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocumentFact {
    /// Language as ISO 639-1, date as `2016`, `2016-10` or `2016-10-20`, revision as printed.
    pub value: String,
    pub page: u32,
    pub bbox: Option<[f32; 4]>,
    pub text: String,
    pub confidence: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DocumentFacts {
    pub language: Option<DocumentFact>,
    pub revision: Option<DocumentFact>,
    pub date: Option<DocumentFact>,
}

/// The metadata of a PDF (via poppler's `pdfinfo`).
pub fn metadata(bytes: &[u8]) -> Result<Metadata, String> {
    let out = pdf::run("pdfinfo", &["-isodates", "-"], bytes)?;
    Ok(parse_info(&String::from_utf8_lossy(&out)))
}

/// The information dictionary and the XMP packet as text: where an owner can reserve rights.
pub fn raw_metadata(bytes: &[u8]) -> Result<String, String> {
    let mut out = pdf::run("pdfinfo", &["-custom", "-"], bytes)?;
    out.extend(pdf::run("pdfinfo", &["-meta", "-"], bytes)?);
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn parse_info(text: &str) -> Metadata {
    Metadata {
        fields: text
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .filter(|(_, v)| !v.is_empty())
            .collect(),
    }
}

pub fn document_facts(doc: &PageText, meta: &Metadata) -> DocumentFacts {
    let revision = revision(doc);
    let date = date(doc, revision.as_ref()).or_else(|| metadata_date(meta));
    DocumentFacts {
        language: language(doc),
        revision,
        date,
    }
}

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).expect("valid regex"))
}

/// Pages that carry the imprint: the first two and the last two.
fn imprint(doc: &PageText) -> Vec<&Page> {
    let n = doc.pages.len();
    let mut out: Vec<&Page> = doc.pages.iter().take(2).collect();
    out.extend(doc.pages.iter().skip(n.saturating_sub(2).max(2)));
    out
}

fn in_margin(page: &Page, line: &Line) -> bool {
    line.bbox[1] < page.height * 0.12 || line.bbox[3] > page.height * 0.88
}

fn text_of(line: &Line) -> String {
    if line.words.is_empty() {
        line.text.clone()
    } else {
        layout::join(&line.words)
    }
}

/// Words that are frequent in one language and absent or rare in the others.
const STOPWORDS: &[(&str, &[&str])] = &[
    (
        "en",
        &["the", "of", "and", "is", "for", "with", "this", "are", "be", "or"],
    ),
    (
        "de",
        &[
            "der", "die", "und", "ist", "mit", "für", "das", "von", "werden", "nicht",
        ],
    ),
    (
        "fr",
        &[
            "le", "les", "des", "est", "et", "pour", "une", "du", "dans", "avec",
        ],
    ),
    (
        "es",
        &[
            "el", "los", "una", "para", "con", "las", "por", "del", "como", "puede",
        ],
    ),
    (
        "it",
        &[
            "il", "di", "della", "per", "sono", "che", "gli", "una", "con", "nel",
        ],
    ),
];

/// The language most of the text is written in. CJK documents quote many English terms, so a tenth of
/// the letters in a CJK script decides; kana and hangul tell Japanese and Korean from Chinese.
fn language(doc: &PageText) -> Option<DocumentFact> {
    let (mut han, mut kana, mut hangul, mut cyrillic, mut latin) = (0usize, 0, 0, 0, 0);
    let mut words: BTreeMap<&str, usize> = BTreeMap::new();
    let mut total_words = 0usize;
    for l in doc.pages.iter().take(12).flat_map(|p| &p.lines) {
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
            if w.is_empty() {
                continue;
            }
            total_words += 1;
            let w = w.to_lowercase();
            for (lang, list) in STOPWORDS {
                if list.contains(&w.as_str()) {
                    *words.entry(lang).or_default() += 1;
                }
            }
        }
    }
    let letters = han + kana + hangul + cyrillic + latin;
    if letters < 20 {
        return None;
    }
    let is = |n: usize| n * 10 >= letters;
    let (value, confidence, wanted): (&str, f32, fn(char) -> bool) = if is(hangul) {
        ("ko", 0.95, |c| ('\u{AC00}'..='\u{D7AF}').contains(&c))
    } else if kana * 5 >= han + kana && is(han + kana) {
        ("ja", 0.95, |c| ('\u{3040}'..='\u{30FF}').contains(&c))
    } else if is(han) {
        ("zh", 0.95, |c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
    } else if is(cyrillic) {
        ("ru", 0.9, |c| ('\u{0400}'..='\u{04FF}').contains(&c))
    } else {
        let mut ranked: Vec<(usize, &str)> = words.iter().map(|(l, n)| (*n, *l)).collect();
        ranked.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        let (n, lang) = *ranked.first()?;
        let second = ranked.get(1).map_or(0, |r| r.0);
        // Short transistor sheets are tables with hardly a sentence, and some PDFs map their glyphs to
        // the wrong letters: a few chance hits are no language.
        if n < 3 || n * 50 < total_words {
            return None;
        }
        let sure = n >= 2 * second && n * 20 >= total_words;
        (lang, if sure { 0.95 } else { 0.6 }, char::is_alphabetic)
    };
    let (page, line) = doc.pages.iter().find_map(|p| {
        p.lines
            .iter()
            .filter(|l| l.text.chars().any(wanted))
            .max_by_key(|l| l.text.chars().filter(|c| wanted(*c)).count())
            .map(|l| (p, l))
    })?;
    Some(DocumentFact {
        value: value.to_owned(),
        page: page.number,
        bbox: Some(line.bbox),
        text: text_of(line),
        confidence,
    })
}

/// A revision mark in a line, with how specific the notation is.
fn revision_in(text: &str) -> Option<(String, f32)> {
    static TI: OnceLock<Regex> = OnceLock::new();
    static REV: OnceLock<Regex> = OnceLock::new();
    static DS: OnceLock<Regex> = OnceLock::new();
    static VER: OnceLock<Regex> = OnceLock::new();
    static BARE: OnceLock<Regex> = OnceLock::new();
    // TI literature numbers end in the revision letter; the original issue has none.
    if let Some(c) = re(
        &TI,
        r"\b((?:ZHC|JAJ|KOK)?S[A-Z]{2,3}\d{3,4}[A-Z]{0,2})\b\s*(?:[-−–—]|\(|$)",
    )
    .captures(text)
    {
        return Some((c[1].to_owned(), 0.9));
    }
    if let Some(c) = re(
        &REV,
        r"(?i)\brev(?:ision|\.)?\s*(?:no\.?)?\s*[:.]?\s*(\d{1,3}(?:\s?[-.]\s?\d{1,3})*[a-z]?|[A-Z]\d?)(?:$|[\s,;)/_—–-])",
    )
    .captures(text)
    {
        return Some((c[1].split_whitespace().collect(), 0.9));
    }
    if let Some(c) = re(&DS, r"\bDS\d{5,8}([A-Z])\b").captures(text) {
        return Some((c[1].to_owned(), 0.85));
    }
    if let Some(c) = re(
        &VER,
        r"(?i)\bver(?:sion|\.)?\s*[:.]?\s*(\d{1,2}(?:\.\d{1,2}){0,2})\b",
    )
    .captures(text)
    {
        return Some((c[1].to_owned(), 0.85));
    }
    // `V1.3` alone on its line; inside a sentence it is as likely a voltage.
    re(&BARE, r"^[Vv](\d{1,2}\.\d{1,2}[A-Za-z]?)$")
        .captures(text.trim())
        .map(|c| (c[1].to_owned(), 0.6))
}

fn revision(doc: &PageText) -> Option<DocumentFact> {
    let mut best: Option<(f32, DocumentFact)> = None;
    for (i, p) in imprint(doc).into_iter().enumerate() {
        for l in &p.lines {
            let text = text_of(l);
            let Some((value, confidence)) = revision_in(&text) else {
                continue;
            };
            // A body line can cite another document's revision; the header and footer are its own.
            let rank = confidence + if in_margin(p, l) { 0.3 } else { 0.0 } - i as f32 * 0.02;
            if best.as_ref().is_none_or(|(r, _)| rank > *r) {
                best = Some((
                    rank,
                    DocumentFact {
                        value,
                        page: p.number,
                        bbox: Some(l.bbox),
                        text,
                        confidence: if in_margin(p, l) {
                            confidence
                        } else {
                            confidence - 0.2
                        },
                    },
                ));
            }
        }
    }
    best.map(|(_, f)| f)
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

fn iso(year: &str, month: Option<u32>, day: Option<u32>) -> Option<String> {
    let y: u32 = year.parse().ok()?;
    if !(1970..=2099).contains(&y) {
        return None;
    }
    Some(match (month, day) {
        (Some(m @ 1..=12), Some(d @ 1..=31)) => format!("{y}-{m:02}-{d:02}"),
        (Some(m @ 1..=12), _) => format!("{y}-{m:02}"),
        _ => format!("{y}"),
    })
}

/// Every date in a line. `03/04/2016` has no readable order, so only its year is taken.
fn dates_in(text: &str) -> Vec<String> {
    static NAMED: OnceLock<Regex> = OnceLock::new();
    static YMD: OnceLock<Regex> = OnceLock::new();
    static DMY: OnceLock<Regex> = OnceLock::new();
    static CJK: OnceLock<Regex> = OnceLock::new();
    let int = |m: Option<regex::Match>| m.and_then(|m| m.as_str().parse::<u32>().ok());
    let mut out = Vec::new();
    let named = re(
        &NAMED,
        r"(?i)(?:\b(\d{1,2})(?:st|nd|rd|th)?[\s.-]*)?\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]{0,6}\.?[\s,/-]*(?:(\d{1,2})(?:st|nd|rd|th)?\s*,\s*)?((?:19|20)\d{2})\b",
    );
    for c in named.captures_iter(text) {
        let month = MONTHS
            .iter()
            .position(|m| c[2].eq_ignore_ascii_case(m))
            .map(|i| i as u32 + 1);
        out.extend(iso(&c[4], month, int(c.get(1)).or(int(c.get(3)))));
    }
    let ymd = re(
        &YMD,
        r"\b((?:19|20)\d{2})[-/.](0?[1-9]|1[0-2])(?:[-/.](0?[1-9]|[12]\d|3[01]))?\b",
    );
    for c in ymd.captures_iter(text) {
        out.extend(iso(&c[1], int(c.get(2)), int(c.get(3))));
    }
    for c in re(
        &CJK,
        r"((?:19|20)\d{2})\s*年\s*(\d{1,2})\s*月(?:\s*(\d{1,2})\s*日)?",
    )
    .captures_iter(text)
    {
        out.extend(iso(&c[1], int(c.get(2)), int(c.get(3))));
    }
    for c in re(&DMY, r"\b(\d{1,2})[-/.](\d{1,2})[-/.]((?:19|20)\d{2})\b").captures_iter(text) {
        let (a, b) = (int(c.get(1)), int(c.get(2)));
        out.extend(match (a, b) {
            (Some(d @ 13..=31), m) => iso(&c[3], m, Some(d)),
            (m, Some(d @ 13..=31)) => iso(&c[3], m, Some(d)),
            _ => iso(&c[3], None, None),
        });
    }
    out
}

fn date(doc: &PageText, revision: Option<&DocumentFact>) -> Option<DocumentFact> {
    let mut best: Option<((i32, String), DocumentFact)> = None;
    for p in imprint(doc) {
        for l in &p.lines {
            let text = text_of(l);
            let Some(value) = dates_in(&text).into_iter().max() else {
                continue;
            };
            let low = text.to_lowercase();
            let mut score = 0;
            if revision.is_some_and(|r| {
                r.page == p.number && r.bbox.is_some_and(|b| (b[1] - l.bbox[1]).abs() < 14.0)
            }) {
                score += 3;
            }
            if ["revis", "release", "updated", "issue", "date"]
                .iter()
                .any(|k| low.contains(k))
            {
                score += 2;
            }
            if in_margin(p, l) {
                score += 1;
            }
            // `© 2016` in the footer is the year the template was made.
            if low.contains('©') || low.contains("copyright") || value.len() == 4 {
                score -= 2;
            }
            let rank = (score, value.clone());
            if best.as_ref().is_none_or(|(r, _)| rank > *r) {
                best = Some((
                    rank,
                    DocumentFact {
                        value,
                        page: p.number,
                        bbox: Some(l.bbox),
                        text,
                        confidence: if score >= 3 { 0.9 } else { 0.7 },
                    },
                ));
            }
        }
    }
    best.map(|(_, f)| f)
}

/// The PDF's own dates are weak: distributors and archives rewrite files years later.
fn metadata_date(meta: &Metadata) -> Option<DocumentFact> {
    let (field, raw) = ["CreationDate", "ModDate"]
        .iter()
        .find_map(|k| meta.fields.get(*k).map(|v| (*k, v)))?;
    let value = dates_in(raw.get(..10)?).into_iter().next()?;
    Some(DocumentFact {
        value,
        page: 0,
        bbox: None,
        text: format!("{field}: {raw}"),
        confidence: 0.4,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of lines at the given height on an 800 pt page.
    fn page(number: u32, lines: &[(f32, &str)]) -> Page {
        Page {
            number,
            width: 600.0,
            height: 800.0,
            lines: lines
                .iter()
                .map(|(y, t)| Line {
                    text: (*t).to_owned(),
                    bbox: [50.0, *y, 500.0, *y + 10.0],
                    words: Vec::new(),
                })
                .collect(),
        }
    }

    fn doc(pages: Vec<Page>) -> PageText {
        PageText {
            pages,
            ocr: Vec::new(),
        }
    }

    fn facts(lines: &[(f32, &str)]) -> DocumentFacts {
        document_facts(&doc(vec![page(1, lines)]), &Metadata::default())
    }

    fn val(f: &Option<DocumentFact>) -> Option<&str> {
        f.as_ref().map(|f| f.value.as_str())
    }

    #[test]
    fn the_header_gives_revision_and_the_revised_date() {
        let f = facts(&[
            (20.0, "SXYZ123C – AUGUST 1999 – REVISED OCTOBER 2014"),
            (300.0, "The device is for use with the supply of the board"),
        ]);
        assert_eq!(val(&f.revision), Some("SXYZ123C"));
        assert_eq!(val(&f.date), Some("2014-10"));
        assert_eq!(val(&f.language), Some("en"));
        let r = f.revision.unwrap();
        assert_eq!((r.page, r.bbox.unwrap()[1]), (1, 20.0));
    }

    #[test]
    fn revision_notations() {
        for (text, want) in [
            ("Document number: DS99999 Rev. 25 - 2", "25-2"),
            ("Rev 7", "7"),
            ("Rev.O", "O"),
            ("DocID12345 Rev 8", "8"),
            ("DS20009999F-page 1", "F"),
            ("Ver1.3", "1.3"),
            ("V1.4", "1.4"),
        ] {
            assert_eq!(revision_in(text).map(|r| r.0).as_deref(), Some(want), "{text}");
        }
        for text in ["Reverse voltage 30 V", "Revised", "supply of V3.3 rail", "VR 5.0"] {
            assert_eq!(revision_in(text), None, "{text}");
        }
    }

    #[test]
    fn date_notations() {
        for (text, want) in [
            ("20 March 2024", "2024-03-20"),
            ("October, 2016", "2016-10"),
            ("Oct. 3, 2016", "2016-10-03"),
            ("2022-07-01", "2022-07-01"),
            ("2009年5月", "2009-05"),
            ("25/12/2019", "2019-12-25"),
            ("03/04/2016", "2016"),
        ] {
            assert_eq!(dates_in(text), vec![want.to_owned()], "{text}");
        }
        assert!(dates_in("2000 mA, 1.5 V, 20.05 mm").is_empty());
    }

    #[test]
    fn a_copyright_year_loses_to_the_release_date() {
        let f = facts(&[
            (780.0, "© 2023 Example Semiconductor"),
            (100.0, "Release date: June 2019"),
        ]);
        assert_eq!(val(&f.date), Some("2019-06"));
    }

    #[test]
    fn the_last_page_answers_when_the_first_does_not() {
        let d = doc(vec![
            page(1, &[(100.0, "Example regulator")]),
            page(2, &[(100.0, "Curves")]),
            page(3, &[(100.0, "More curves")]),
            page(4, &[(780.0, "Rev. 3, May 2020")]),
        ]);
        let f = document_facts(&d, &Metadata::default());
        assert_eq!(val(&f.revision), Some("3"));
        assert_eq!(val(&f.date), Some("2020-05"));
        assert_eq!(f.date.unwrap().page, 4);
    }

    #[test]
    fn languages() {
        for (text, want) in [
            ("本产品是一款低压差线性稳压器 LDO，输入电压 6V", "zh"),
            ("この製品は低飽和型レギュレータです。入力電圧は", "ja"),
            ("이 제품은 저전압 강하 레귤레이터입니다 입력 전압", "ko"),
            ("Микросхема представляет собой стабилизатор", "ru"),
            ("Der Regler ist für die Versorgung mit 5 V und das Gerät", "de"),
        ] {
            assert_eq!(val(&facts(&[(100.0, text)]).language), Some(want), "{text}");
        }
        assert_eq!(facts(&[(100.0, "VCE 30 V IC 200 mA")]).language, None);
    }

    #[test]
    fn metadata_is_the_last_resort_for_the_date() {
        let meta = parse_info("Title: x\nCreationDate:    2011-02-03T04:05:06+01\nAuthor:\n");
        assert_eq!(meta.fields.len(), 2);
        let f = document_facts(&doc(vec![page(1, &[(100.0, "no date here")])]), &meta);
        let d = f.date.unwrap();
        assert_eq!((d.value.as_str(), d.page), ("2011-02-03", 0));
        assert!(d.confidence < 0.5);
    }
}
