//! The package and its pitch from the text: every package name the document mentions, normalized by
//! `zs-identity`, the one the hint (or the ordering row of the hint's MPN) names preferred.

use crate::confidence::{Judged, PACKAGE, PITCH};
use crate::layout::{self, union};
use crate::ordering::{self, OrderRow};
use crate::{Extracted, Extraction, Extractor, Hint, Line, PageText, Word};
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use zs_identity::{PackageName, Stated, base_mpn};
use zs_model::{Unit, Value};

/// The confidence of a pitch nobody stated: the usual one of the package's name. It says no more than the
/// name, so it must not settle which outline an ambiguous name means.
pub const NOMINAL_CONFIDENCE: f32 = 0.5;
pub struct PackageText;

impl Extractor for PackageText {
    fn name(&self) -> &str {
        "package"
    }
    fn version(&self) -> u32 {
        8
    }
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String> {
        let (values, judged) = judged_values(doc, &trusted(doc, hint));
        Ok(Extraction {
            values,
            judged,
            ..Extraction::default()
        })
    }
}

/// Family words that take their count behind them (`TSSOP-20`), before them (`20-Lead TSSOP`, `20-TSSOP`)
/// or in another column. The longer word first: a regex takes the first that fits.
const COUNTED_FAMILIES: &str = "SOICN|SOICW|SOIC|ESOP|HSOP|SOP|SO|HTSSOP|TSSOP|HVSSOP|VSSOP|MSOP|QSOP|SSOP|D?[HVWUXS]{0,3}QFN|[VWUXT]?DFN|H?LQFP|H?TQFP|QFP|[HVWUX]{0,2}SON|LGA|P?DIP|SIP|PLCC|(?:TF|VF|XF|UF|LF|MAP|F)?BGA|WLCSP|DSBGA|TSOP[- ]I{1,2}|TSOP";

fn package_re() -> &'static Regex {
    {
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| {
            Regex::new(&format!(
                concat!(
                    r"\b(?:[UVWX]-[QD]FN\d{{4}}-\d{{1,2}}|(?:PG-|P-)DSO-?\d{{1,2}}|SOIC\d{{1,2}}N|(?i:D[2²D]?-?PAK)(?:\s?-\s?[57])?|T?SOT[-−–‑]?\d{{2,3}}[A-Z]?(?:[-−–‑]\d{{1,2}}L?)?|SOD[-−–‑]?\d{{3}}[A-Z]?|SC[-−–‑]?\d{{2}}(?:[-−–‑]\d{{1,2}})?",
                    r"|TO[-−–‑]?(?:220|247|262|92|18)(?:AB|AC|F|S)?(?:[-−–‑]\d{{1,2}})?|TO[-−–‑]?(?:269AA|277A)|TO[-−–‑]?2\d{{2}}(?:[-−–‑]\d{{1,2}})?|TO[-−–‑]\d{{2,3}}(?:[-−–‑]\d{{1,2}})?|DO[-−–‑]?214A[ABC]",
                    r"|(?:{})[-−–‑]?\d{{1,3}}(?:[-−–‑]?1?EP)?(?:[ _(]{{0,2}}\d+(?:\.\d+)?\s?[xX×*]\s?\d+(?:\.\d+)?(?:\s?mm)?\)?)?",
                    // Power packages and diode cases whose name says the count.
                    r"|DO[-−–‑]?(?:41|35|34|201(?:A[DE])?|204A[LH]|219(?:AB)?)|(?i:mini|micro)[- ]?MELF",
                    r"|(?i:DirectFET)|LFPAK(?:56|88)|TS?DSON(?:[-−–‑]?8)?|(?i:PowerPAK)\s?®?\s?(?:SO[-−–‑]8|1212[-−–‑]8|SC[-−–‑]?70)L?",
                    r"|SM[ABC]F?|SMF|SO\dL)\b"
                ),
                COUNTED_FAMILIES
            ))
            .expect("valid regex")
        })
    }
}

/// `8-lead SOIC`, `8-lead, 4.4mm body, Plastic Thin Shrink Small Outline (TSSOP)`: the count first.
fn lead_re() -> &'static Regex {
    {
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| {
            Regex::new(&format!(
                concat!(
                    r"\b(\d{{1,3}})(?:[- ](?i:leads?|pins?|ld|terminals?|contacts?)\b[^;]{{0,70}}?|-)",
                    r"\b({}|T?SOT[-−–‑]?23|SC[-−–‑]?70|SOT[-−–‑]?\d{{3}}|(?i:dual[- ]in[- ]?line))\b"
                ),
                COUNTED_FAMILIES
            ))
            .expect("valid regex")
        })
    }
}

pub(crate) fn key_of(raw: &str) -> Option<PackageName> {
    let t = raw
        .replace(['−', '–', '‑'], "-")
        .replace('×', "x")
        .replace('®', " ");
    // Infineon's `PG-DSO` is the SOIC; Diodes writes the body into the name (`W-QFN4040-24`).
    static SPELLED: OnceLock<Vec<(Regex, &str)>> = OnceLock::new();
    let spelled = SPELLED.get_or_init(|| {
        [
            (r"^PG?-DSO-?(8|14|16|20)$", "SOIC-$1"),
            (r"^SOIC(\d+)N$", "SOIC-$1"),
            (
                r"^[UVWX]-([QD]FN)(\d)(\d)(\d)(\d)-(\d+)$",
                "$1-$6 $2.${3}x$4.${5}mm",
            ),
            (r"(?i)^D(?:2|²|D)-?PAK(?:\s?-\s?(\d))?$", "TO-263-$1"),
            (r"(?i)^D-?PAK(?:\s?-\s?(\d))?$", "TO-252-$1"),
            (r"^TSOT-?2([56])$", "TSOT-23-$1"),
            (r"^SOT143", "SOT-143"),
            (r"^TO(\d{3})-(\d+)$", "TO-$1-$2"),
            // Toshiba's `SO6L`: the small outline with long leads.
            (r"^SO(\d)L$", "SO-${1}L"),
            (r"^SOT23W", "SOT-23W"),
            (r"(?i)^dual[- ]in[- ]?line", "DIP"),
        ]
        .into_iter()
        .map(|(p, r)| (Regex::new(p).expect("valid regex"), r))
        .collect()
    });
    let t = match spelled.iter().find(|(p, _)| p.is_match(&t)) {
        Some((p, r)) => p.replace(&t, *r).trim_end_matches('-').to_owned(),
        None => t,
    };
    // `FBGA` says fine pitch only; `TSOP II` and `Mini-MELF` have the hyphen where the maker likes it.
    let t = if let Some(rest) = t.strip_prefix("FBGA") {
        format!("BGA{rest}")
    } else if let Some(rest) = t.strip_prefix("TSOP I") {
        format!("TSOP-I{rest}")
    } else if t.to_uppercase().ends_with("MELF") {
        t.replace(['-', ' '], "")
    } else if t.to_uppercase().starts_with("POWERPAK") {
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        t
    };
    PackageName::parse(match t.to_uppercase().replace('-', "").as_str() {
        "DO214AC" => "SMA",
        "DO214AA" => "SMB",
        "DO214AB" => "SMC",
        _ => &t,
    })
}

/// The chip size a maker's part number states by its documented code (`GRM188…`: 0603), and the document
/// that defines the code.
pub(crate) fn chip_code(mpn: &str) -> Option<ChipCode> {
    let mpn = mpn.trim().to_uppercase();
    chip_series().iter().find_map(|(re, s)| {
        let code = re.captures(&mpn)?.get(1)?.as_str();
        let size = if s.sizes.is_empty() {
            code
        } else {
            s.sizes.get(code)?
        };
        Some(ChipCode {
            size: PackageName::parse(size)?,
            source: &s.source,
            verified: !s.unverified,
        })
    })
}

pub(crate) struct ChipCode {
    pub size: PackageName,
    pub source: &'static str,
    /// Whether the maker's document was read, or the code is from memory.
    pub verified: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChipSeries {
    pub source: String,
    /// URL and date of the reading.
    #[cfg_attr(not(test), allow(dead_code))]
    pub checked: Option<String>,
    #[serde(default)]
    pub unverified: bool,
    pattern: String,
    #[serde(default)]
    sizes: BTreeMap<String, String>,
}

pub(crate) fn chip_series() -> &'static [(Regex, ChipSeries)] {
    #[derive(serde::Deserialize)]
    struct File {
        series: Vec<ChipSeries>,
    }
    static CODES: OnceLock<Vec<(Regex, ChipSeries)>> = OnceLock::new();
    CODES.get_or_init(|| {
        let file: File = toml::from_str(include_str!("../../../../parts/data/packages/chip_codes.toml"))
            .expect("data/packages/chip_codes.toml is valid");
        file.series
            .into_iter()
            .map(|s| (Regex::new(&s.pattern).expect("valid pattern"), s))
            .collect()
    })
}
/// Package names in a text: byte range and normalized key.
pub(crate) fn package_keys(text: &str) -> Vec<(usize, usize, PackageName)> {
    let mut out: Vec<(usize, usize, PackageName)> = package_re()
        .find_iter(text)
        .filter_map(|m| key_of(m.as_str()).map(|k| (m.start(), m.end(), k)))
        .collect();
    for c in lead_re().captures_iter(text) {
        let (Some(all), Some(n), Some(fam)) = (c.get(0), c.get(1), c.get(2)) else {
            continue;
        };
        let fam = fam.as_str().replace(['−', '–'], "-");
        if let Some(k) = key_of(&format!("{fam}-{}", n.as_str())) {
            // `5-Pin SOT23` counts what `SOT23` alone leaves open.
            out.retain(|(s, e, _)| *e <= all.start() || *s >= all.end());
            out.push((all.start(), all.end(), k));
        }
    }
    // TI's `SOT-23 (5)`, `SOIC (16)`: the pin count in parentheses.
    static COUNTED: OnceLock<Regex> = OnceLock::new();
    let counted = COUNTED.get_or_init(|| {
        // Since 2023 with the designator before it: `SOIC (DW, 20)`.
        Regex::new(&format!(
            r"\b(SOT[-−–‑]?23|SC[-−–‑]?70|SOT|{COUNTED_FAMILIES})\s?\((?:[A-Z]{{1,4}},\s?)?(\d{{1,3}})\)"
        ))
        .expect("valid regex")
    });
    for c in counted.captures_iter(text) {
        let (Some(all), Some(fam), Some(n)) = (c.get(0), c.get(1), c.get(2)) else {
            continue;
        };
        let fam = match fam.as_str() {
            "SOT" => "SOT-23".to_owned(),
            f => f.replace(['−', '–'], "-"),
        };
        if let Some(k) = key_of(&format!("{fam}-{}", n.as_str())) {
            out.retain(|(s, e, _)| *e <= all.start() || *s >= all.end());
            out.push((all.start(), all.end(), k));
        }
    }
    // `QFN-56 7x7mm (reduced ePad size)`, `SOP8(带散热底座)`, `SOP8-PP`: a pad the name leaves out.
    static PAD: OnceLock<Regex> = OnceLock::new();
    let pad = PAD.get_or_init(|| {
        Regex::new(
            r"(?i)^(?:[-_]?PP\b|[^,;.]{0,30}?(?:e-?pad|exposed[- ](?:thermal[- ])?pad|thermal[- ]pad|power[- ]?pad|散热))",
        )
        .expect("valid regex")
    });
    for (_, e, k) in &mut out {
        let padded = matches!(
            k.family.as_str(),
            "QFN" | "DFN" | "SOIC" | "TSSOP" | "MSOP" | "SSOP" | "HTSSOP"
        );
        if padded && !k.exposed_pad() && pad.is_match(&text[*e..]) {
            k.stated.exposed_pad = Some(true);
        }
    }
    out.sort_by_key(|(s, _, _)| *s);
    out
}

/// The ordering row of the hint's MPN and the package it names.
pub(crate) fn ordering_key(doc: &PageText, hint: &Hint) -> Option<(PackageName, OrderRow)> {
    let want = zs_identity::mpn(&hint.mpn);
    if want.is_empty() {
        return None;
    }
    let rows = ordering::rows(doc);
    let row = rows
        .iter()
        .find(|r| zs_identity::mpn(&r.mpn) == want)
        .or_else(|| rows.iter().find(|r| base_mpn(&r.mpn) == base_mpn(&hint.mpn)))?;
    let key = package_keys(&row.package)
        .into_iter()
        .next()
        .map(|k| k.2)
        .or_else(|| code_key(doc, &row.package))?;
    Some((key, row.clone()))
}

/// The canonical package name a cell of an ordering row gives (`SO16` → `SOIC-16`), through the
/// document's legend for codes (`8S1`); none for text the package grammar does not read.
pub(crate) fn package_name(doc: &PageText, text: &str) -> Option<String> {
    package_keys(text)
        .into_iter()
        .next()
        .map(|k| k.2)
        .or_else(|| code_key(doc, text))
        .map(|k| k.name())
}

/// A package code of an ordering row (`8S1`) through the legend line that spells it out
/// (`8S1 8-lead, 0.150" wide, Plastic Gull Wing Small Outline (JEDEC SOIC)`).
fn code_key(doc: &PageText, package: &str) -> Option<PackageName> {
    let code = package.split_whitespace().next()?;
    if code.len() < 2 || !code.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    doc.pages
        .iter()
        .flat_map(|p| p.lines.iter())
        .map(|l| layout::join(&l.words))
        .filter(|t| {
            t.strip_prefix(code)
                .is_some_and(|rest| rest.starts_with([' ', ',', '—', '-']))
        })
        .find_map(|t| package_keys(&t).into_iter().next().map(|k| k.2))
}

/// The hint without a package (and its pin count) the document never mentions: a store package can
/// be wrong (`SOT-23-3` for an SOIC-8 EEPROM), the datasheet then knows better. The family alone
/// counts as a mention when no count of that family is spelled out: TI ordering pages write `SOIC`
/// with the pin count in its own column.
pub(crate) fn trusted(doc: &PageText, hint: &Hint) -> Hint {
    let Some(want) = hint.package.as_deref().and_then(key_of) else {
        return hint.clone();
    };
    let seen = seen_packages(doc);
    let named = seen.iter().any(|s| s.key.agrees(&want));
    let counted = seen.iter().any(|s| s.key.family == want.family);
    if named || (!counted && mentions_family(doc, &want)) {
        return hint.clone();
    }
    Hint {
        mpn: hint.mpn.clone(),
        package: None,
        pin_count: None,
    }
}

/// Whether a line names the key's family as a word (`SOIC`, `SOT23`, `SOT-23`, not `SOP` in `SSOP`), under
/// any of the words for it (`HVQFN` for a QFN).
fn mentions_family(doc: &PageText, key: &PackageName) -> bool {
    if key.size.is_some() {
        return false;
    }
    let word = |w: &str| {
        w.split(['-', ' '])
            .map(regex::escape)
            .collect::<Vec<_>>()
            .join("[-−– ]?")
    };
    let words: Vec<String> = zs_identity::family_words(&key.family)
        .into_iter()
        .map(word)
        .collect();
    let words = words.join("|");
    let Ok(re) = Regex::new(&format!(r"(?i)(?:^|[^A-Z0-9])(?:{words})(?:[^A-Z]|$)")) else {
        return false;
    };
    doc.pages
        .iter()
        .flat_map(|p| p.lines.iter())
        .any(|l| re.is_match(&l.text))
}

/// The package the caller means: the hint's, else the one the ordering table gives the hint's MPN.
pub(crate) fn hint_key(doc: &PageText, hint: &Hint) -> Option<PackageName> {
    hint.package
        .as_deref()
        .and_then(key_of)
        .or_else(|| ordering_key(doc, hint).map(|(k, _)| k))
        .or_else(|| ti_key(doc, hint))
}

/// TI's package designator at the end of the MPN (`LMV321IDBVR`: DBV, a 5-pin SOT-23), for TI
/// documents whose ordering table is an addendum the PDF does not carry.
fn ti_key(doc: &PageText, hint: &Hint) -> Option<PackageName> {
    let ti = doc.pages.iter().flat_map(|p| p.lines.iter()).any(|l| {
        let t = l.text.to_lowercase();
        t.contains("texas instruments") || t.contains("www.ti.com")
    });
    if !ti {
        return None;
    }
    // An exposed pad counts in `pin_count` and not in the name.
    let named = |n| zs_identity::maker_package("ti", &hint.mpn, n);
    match hint.pin_count {
        Some(n) => named(Some(n)).or_else(|| named(None).filter(|k| k.terminals + 1 == n)),
        None => named(None),
    }
}

/// Box of the words of `line` that the byte range of its joined text covers.
fn span_bbox(line: &Line, start: usize, end: usize) -> Option<[f32; 4]> {
    let mut off = 0;
    let mut sel = Vec::new();
    for w in &line.words {
        let (ws, we) = (off, off + w.text.len());
        if we > start && ws < end {
            sel.push(w);
        }
        off = we + 1;
    }
    union(sel).or(Some(line.bbox))
}

#[derive(Clone)]
struct Seen {
    key: PackageName,
    count: usize,
    page: u32,
    bbox: Option<[f32; 4]>,
    text: String,
}

fn continues_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^\s*(?:\d+(?:\.\d+)?\s?[xX×*]\s?\d|\(?[^)]{0,20}?(?:e-?pad|exposed|thermal pad|散热))",
        )
        .expect("valid regex")
    })
}

/// The packages the document names with their pin count, each once.
pub(crate) fn counted_packages(doc: &PageText) -> Vec<PackageName> {
    let mut out: Vec<PackageName> = Vec::new();
    for s in seen_packages(doc) {
        if !out.iter().any(|k| k.agrees(&s.key)) {
            out.push(s.key);
        }
    }
    out
}

fn seen_packages(doc: &PageText) -> Vec<Seen> {
    let mut seen: Vec<Seen> = Vec::new();
    for page in &doc.pages {
        for (li, line) in page.lines.iter().enumerate() {
            let text = layout::join(&line.words);
            // A name whose size and pad went on to the next line (`Pinout for QFN-56` / `7x7mm (reduced
            // ePad`): read with it, keep only the names that start on this line.
            let joined = page
                .lines
                .get(li + 1)
                .map(|n| layout::join(&n.words))
                .filter(|n| continues_re().is_match(n))
                .map_or_else(|| text.clone(), |n| format!("{text} {n}"));
            for (s, e, key) in package_keys(&joined)
                .into_iter()
                .filter(|(s, _, _)| *s < text.len())
            {
                let name = key.name();
                match seen.iter().position(|x| x.key.name() == name) {
                    Some(i) => seen[i].count += 1,
                    None => seen.push(Seen {
                        key,
                        count: 1,
                        page: page.number,
                        bbox: span_bbox(line, s, e.min(text.len())),
                        text: text.clone(),
                    }),
                }
            }
        }
    }
    if seen.is_empty() {
        // Chip sizes are plain numbers; only trusted on a line that says it is talking about a package. Sizes
        // without an outline (2220) are read too: they tell a range of sizes from the size of one part.
        static CHIP: OnceLock<Regex> = OnceLock::new();
        let chip = CHIP.get_or_init(|| {
            Regex::new(r"\b(01005|0201|0402|0603|0805|1206|1210|1808|1812|2010|2220|2225|2512)\b")
                .expect("valid regex")
        });
        for page in &doc.pages {
            for line in &page.lines {
                let text = layout::join(&line.words);
                let lower = text.to_lowercase();
                if !(lower.contains("package") || lower.contains("case") || lower.contains("size")) {
                    continue;
                }
                for m in chip.find_iter(&text) {
                    let key = key_of(m.as_str()).unwrap_or_else(|| unknown_chip(m.as_str()));
                    let name = key.name();
                    match seen.iter().position(|x| x.key.name() == name) {
                        Some(i) => seen[i].count += 1,
                        None => seen.push(Seen {
                            key,
                            count: 1,
                            page: page.number,
                            bbox: span_bbox(line, m.start(), m.end()),
                            text: text.clone(),
                        }),
                    }
                }
            }
        }
    }
    seen
}

/// A chip size no outline is known for.
fn unknown_chip(size: &str) -> PackageName {
    PackageName {
        family: "chip".into(),
        terminals: 2,
        counted: true,
        size: Some(size.to_owned()),
        stated: Stated::default(),
    }
}

/// The name mentioned most. One with a known outline goes before a bare word (`TO-92` beside `SOT-23` in a
/// regulator's datasheet): such parts are what the distributors here sell, and what can be drawn.
fn most<'a>(it: impl Iterator<Item = &'a Seen>) -> Option<&'a Seen> {
    let known = |s: &Seen| s.key.resolve(&Stated::default()).candidates().next().is_some();
    let mut best: Option<((bool, usize), &Seen)> = None;
    for s in it {
        let rank = (known(s), s.count);
        if best.as_ref().is_none_or(|(b, _)| rank > *b) {
            best = Some((rank, s));
        }
    }
    best.map(|(_, s)| s)
}

/// The part number as a pattern: a library writes the letters that do not matter as `x` (`PCA9539xPW`).
pub(crate) fn part_pattern(mpn: &str) -> Option<Regex> {
    let pattern: String = mpn
        .chars()
        .map(|c| match c {
            'x' => "[A-Z0-9]{0,2}".to_owned(),
            c => regex::escape(&c.to_uppercase().to_string()),
        })
        .collect();
    Regex::new(&format!("^{pattern}")).ok()
}

/// The package the rows give that name the part itself, or the end of its number as a code (`MR-G | SOT-23`),
/// when they give one: a line of features or a drawing names every package of the family.
fn own_package(doc: &PageText, hint: &Hint) -> Option<Seen> {
    let part = part_pattern(&hint.mpn)?;
    let mpn = hint.mpn.to_uppercase();
    let base = base_mpn(&hint.mpn).len();
    let mut found: Vec<Seen> = Vec::new();
    for page in &doc.pages {
        for r in layout::rows(page) {
            let names = r.words.iter().any(|w| {
                let w = w.text.to_uppercase();
                let w = w.trim_matches(|c: char| !c.is_alphanumeric());
                mpn.len() >= 5 && part.is_match(w)
                    || w.len() >= 2
                        && w.len() < mpn.len()
                        && w.chars().any(|c| c.is_ascii_alphabetic())
                        && (w.len() >= 3 || w.chars().all(|c| c.is_ascii_uppercase()))
                        && mpn.ends_with(w)
                        && mpn.len() - w.len() >= 5.min(base)
            });
            if !names {
                continue;
            }
            let text = layout::join(&r.words);
            let keys = package_keys(&text);
            let mut one: Vec<PackageName> = keys.into_iter().map(|k| k.2).collect();
            one.retain(|k| hint.pin_count.is_none_or(|n| k.leads() == n || !k.counted));
            one.dedup_by(|a, b| a.agrees(b));
            let [key] = one.as_slice() else { continue };
            match found.iter_mut().find(|s| s.key.agrees(key)) {
                Some(s) => s.count += 1,
                None => found.push(Seen {
                    key: key.clone(),
                    count: 1,
                    page: page.number,
                    bbox: union(&r.words),
                    text,
                }),
            }
        }
    }
    found.sort_by_key(|s| std::cmp::Reverse(s.count));
    match found.as_slice() {
        [one] => Some(one.clone()),
        [one, two, ..] if one.count > 2 * two.count => Some(one.clone()),
        _ => None,
    }
}
pub(crate) fn package_values(doc: &PageText, hint: &Hint) -> Vec<Extracted> {
    judged_values(doc, hint).0
}

/// Package and pitch with their judgements.
fn judged_values(doc: &PageText, hint: &Hint) -> (Vec<Extracted>, BTreeMap<String, Judged>) {
    if let Some(code) = chip_code(&hint.mpn) {
        let confidence = if code.verified { 0.95 } else { 0.6 };
        let facts = [("size_code".to_owned(), 1.0)].into_iter().collect();
        let value = Extracted {
            property: "package".into(),
            value: Value::text(code.size.name()),
            conditions: Vec::new(),
            page: 1,
            bbox: None,
            text: format!("size code in {} ({})", hint.mpn, code.source),
            confidence,
        };
        let judged = Judged { confidence, facts };
        return (vec![value], [(PACKAGE.to_owned(), judged)].into());
    }
    let seen = seen_packages(doc);
    let want = hint.package.as_deref().and_then(key_of);
    let ord = ordering_key(doc, hint);
    let want = want.or_else(|| ti_key(doc, hint));
    let anchor_of = |s: &Seen| (s.key.clone(), s.page, s.bbox, s.text.clone());
    let ord_anchor = |k: &PackageName, r: &OrderRow| (k.clone(), r.page, r.bbox, r.text.clone());

    let chosen = if let Some(w) = &want
        && let Some(s) = seen
            .iter()
            .find(|s| s.key.name() == w.name())
            .or_else(|| seen.iter().find(|s| s.key.agrees(w)))
    {
        match &ord {
            Some((k, r)) if k.agrees(w) => Some((ord_anchor(k, r), "confirmed")),
            _ => Some((anchor_of(s), "confirmed")),
        }
    } else if let Some((k, r)) = &ord {
        Some((ord_anchor(k, r), "ordering_row"))
    } else if let Some(s) = own_package(doc, hint) {
        Some((anchor_of(&s), "own_row"))
    } else if let Some(s) = legend_package(doc, hint) {
        Some((anchor_of(&s), "legend"))
    } else if seen.len() > 1 && seen.iter().all(|s| s.key.size.is_some()) {
        // A family datasheet (`from 0402 to 2220`): nothing says which size this part has.
        None
    } else if let Some(n) = hint.pin_count
        && let Some(s) = most(seen.iter().filter(|s| s.key.leads() == n))
    {
        Some((anchor_of(s), "by_count"))
    } else if let Some(w) = want.as_ref().filter(|_| hint.package.is_none()) {
        // A TI designator the text never spells out (`DDC (6)`): the family from the MPN.
        Some((
            (w.clone(), 1, None, format!("package designator in {}", hint.mpn)),
            "designator",
        ))
    } else {
        most(seen.iter())
            .map(|s| (anchor_of(s), "most_named"))
            .or_else(|| {
                let s = bare_family(doc, hint.pin_count?)?;
                Some((anchor_of(&s), "bare_family"))
            })
    };
    let Some(((key, page, bbox, text), source)) = chosen else {
        let found = crate::pitch::drawn(doc, None, hint.pin_count).map(|f| (drawn_pitch(f), "drawing"));
        return match found {
            Some((p, source)) => {
                let (p, j) = judged_pitch(doc, None, p, source, 0.0);
                (vec![p], [(PITCH.to_owned(), j)].into())
            }
            None => (Vec::new(), BTreeMap::new()),
        };
    };
    let total: usize = seen.iter().map(|s| s.count).sum();
    let own: usize = seen.iter().filter(|s| s.key.agrees(&key)).map(|s| s.count).sum();
    let kinds = counted_packages(doc);
    // `LQFP48` named often, `LQFP48 7 × 7 mm` once: the fuller name of the same package.
    let key = most(seen.iter().filter(|s| {
        s.key.family == key.family
            && s.key.terminals == key.terminals
            && (s.key.stated.body.is_some() && key.stated.body.is_none()
                || s.key.exposed_pad() && !key.exposed_pad())
    }))
    .map_or(key, |s| s.key.clone());

    // A word without a count (`SOT-23` for five leads) takes the caller's.
    let key = match hint.pin_count {
        Some(n) if !key.counted && key.terminals != n => {
            key_of(&format!("{}-{n}", key.family)).unwrap_or(key)
        }
        _ => key,
    };
    let key = with_width(doc, &hint.mpn, key);
    let is = |b: bool| f32::from(u8::from(b));
    let facts = [
        (source, 1.0),
        ("share", own as f32 / total.max(1) as f32),
        ("alone", is(kinds.len() <= 1)),
        (
            "rivals",
            is(kinds
                .iter()
                .filter(|k| k.leads() == key.leads() && !k.agrees(&key))
                .count()
                > 0),
        ),
        // Other packages the sheet offers, which the part may come in as well.
        ("offered", (kinds.len().saturating_sub(1) as f32 / 4.0).min(1.0)),
        ("fits", is(hint.pin_count == Some(key.leads()))),
        ("misfits", is(hint.pin_count.is_some_and(|n| n != key.leads()))),
        ("outline", is(key.resolve(&Stated::default()).chosen().is_some())),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let j = if source == "confirmed" {
        // The caller named it and the document does too: two independent sources, which the labels cannot
        // measure since they are the hint.
        Judged {
            confidence: 0.95,
            facts,
        }
    } else {
        crate::confidence::judge(PACKAGE, facts)
    };
    let sure = j.confidence;
    let mut out = vec![Extracted {
        property: "package".into(),
        value: Value::text(key.name()),
        conditions: Vec::new(),
        page,
        bbox,
        text,
        confidence: sure,
    }];
    let mut judged: BTreeMap<String, Judged> = [(PACKAGE.to_owned(), j)].into();
    if let Some((p, source)) = pitch(doc, &key, page) {
        let (p, j) = judged_pitch(doc, Some(&key), p, source, sure);
        out.push(p);
        judged.insert(PITCH.to_owned(), j);
    }
    (out, judged)
}

fn judged_pitch(
    doc: &PageText,
    key: Option<&PackageName>,
    mut p: Extracted,
    source: &str,
    package: f32,
) -> (Extracted, Judged) {
    let mm = p.value.as_f64().unwrap_or_default() * 1000.0;
    let same = |x: Option<f64>| x.is_some_and(|x| (x - mm).abs() < 0.011);
    let drawn = crate::pitch::drawn(doc, key, None).map(|f| f.mm);
    let named = key.and_then(|k| {
        k.stated.pitch.or_else(|| {
            let all = k.resolve(&Stated::default());
            all.candidates().next().and_then(|o| o.pitch)
        })
    });
    let is = |b: bool| f32::from(u8::from(b));
    let facts = [
        (source, 1.0),
        ("package", package),
        ("drawing_agrees", is(source != "drawing" && same(drawn))),
        ("drawing_differs", is(drawn.is_some() && !same(drawn))),
        ("name_agrees", is(source != "nominal" && same(named))),
        ("name_differs", is(named.is_some() && !same(named))),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let j = crate::confidence::judge(PITCH, facts);
    // A pitch nobody stated must not settle an ambiguous name, however usual it is.
    p.confidence = if source == "nominal" {
        j.confidence.min(NOMINAL_CONFIDENCE)
    } else {
        j.confidence.max(NOMINAL_CONFIDENCE + 0.01)
    };
    (p, j)
}

/// The body width a line gives beside the package's name, which tells the narrow outline from the wide one:
/// `SO16 … body width 7.5 mm`, `16-Lead SOICW`, `300 mil`. Lines that disagree tell nothing.
fn with_width(doc: &PageText, mpn: &str, mut key: PackageName) -> PackageName {
    if key.stated.body.is_some()
        || key.stated.across.is_some()
        || !["SOIC", "TSSOP"].contains(&key.family.as_str())
    {
        return key;
    }
    static MM: OnceLock<Regex> = OnceLock::new();
    static MIL: OnceLock<Regex> = OnceLock::new();
    static WIDE: OnceLock<Regex> = OnceLock::new();
    let mm = MM.get_or_init(|| Regex::new(r"(?i)body width\s*(\d+(?:\.\d+)?)\s*mm").expect("valid regex"));
    let mil =
        MIL.get_or_init(|| Regex::new(r"(?i)\b(150|200|208|209|300)[- ]?mils?\b").expect("valid regex"));
    let wide =
        WIDE.get_or_init(|| Regex::new(r"\bSOICW\b|\bSOIC-\d+W\b|(?i:wide[- ]body)").expect("valid regex"));
    let part = part_pattern(mpn).filter(|_| mpn.len() >= 5);
    let mut widths: Vec<f64> = Vec::new();
    // Those of the rows that name the part itself (`MX25R3235FM2IL0 … 8-SOP (200mil)`) come first.
    let mut own: Vec<f64> = Vec::new();
    for page in &doc.pages {
        let rows = layout::rows(page);
        for (i, r) in rows.iter().enumerate() {
            let text = layout::join(&r.words);
            let keys = package_keys(&text);
            // One package on the line, or the width is another's.
            if keys.is_empty() || !keys.iter().all(|(_, _, k)| k.agrees(&key)) {
                continue;
            }
            let next = rows
                .get(i + 1)
                .map(|n| layout::join(&n.words))
                .filter(|n| package_keys(n).is_empty())
                .unwrap_or_default();
            let both = format!("{text} {next}");
            let before = widths.len();
            if let Some(c) = mm.captures(&both) {
                widths.extend(c[1].parse::<f64>());
            } else if let Some(c) = mil.captures(&text) {
                // `200mil` is the EIAJ body of 5.3 mm.
                widths.extend(c[1].parse::<f64>().map(|w| match w {
                    200.0 => 5.3,
                    w => w * 0.0254,
                }));
            } else if key.family == "SOIC" && wide.is_match(&text) {
                widths.push(7.5);
            }
            if key.family == "SOIC" && text.to_lowercase().contains("narrow") {
                widths.push(3.9);
            }
            let names = |w: &Word| part.as_ref().is_some_and(|p| p.is_match(&w.text.to_uppercase()));
            if r.words.iter().any(names) {
                own.extend_from_slice(&widths[before..]);
            }
        }
    }
    let widths = if own.is_empty() { widths } else { own };
    let Some(&first) = widths.first() else {
        return key;
    };
    if widths.iter().all(|w| (w - first).abs() < 0.3) {
        let mut stated = key.clone();
        stated.stated.across = Some(first);
        // The name carries a body, not a width alone: that of the outline the width tells.
        if let Some(o) = stated.resolve(&Stated::default()).chosen() {
            key.stated.body = Some(o.body);
        }
    }
    key
}

/// The package the legend of the part number's codes gives (`MD = 144 MAPBGA`, or `T = LQFP` with
/// `C = 48 pins`), when one of its codes stands in the number.
fn legend_package(doc: &PageText, hint: &Hint) -> Option<Seen> {
    static CODE: OnceLock<Regex> = OnceLock::new();
    let code = CODE
        .get_or_init(|| Regex::new(r"(?:^|[\s•])([A-Z][A-Z0-9]{0,2}) = ([^=•]{3,60})").expect("valid regex"));
    static WORD: OnceLock<Regex> = OnceLock::new();
    let word = WORD.get_or_init(|| Regex::new(&format!(r"\b({COUNTED_FAMILIES})\b")).expect("valid regex"));
    static PINS: OnceLock<Regex> = OnceLock::new();
    let pins = PINS.get_or_init(|| Regex::new(r"^(\d{2,3})\b.*\bpins?\b").expect("valid regex"));
    let mpn = hint.mpn.to_uppercase();
    let tail = mpn.get(5..)?;
    let mut families: Vec<(String, String, u32, Line)> = Vec::new();
    let mut counts: Vec<(String, u32)> = Vec::new();
    for page in &doc.pages {
        for line in &page.lines {
            let text = layout::join(&line.words);
            for c in code.captures_iter(&text) {
                if !tail.contains(&c[1]) {
                    continue;
                }
                if let Some(n) = pins.captures(c[2].trim()) {
                    counts.push((c[1].to_owned(), n[1].parse().ok()?));
                } else if let Some(f) = word.captures(&c[2]) {
                    let one = (c[1].to_owned(), c[2].to_owned(), page.number, line.clone());
                    if !families.iter().any(|o| o.0 == one.0 && o.1 == one.1) && f[1].len() >= 3 {
                        families.push(one);
                    }
                }
            }
        }
    }
    let [(own, text, page, line)] = families.as_slice() else {
        return None;
    };
    let key = package_keys(text).into_iter().next().map(|k| k.2).or_else(|| {
        // The package's letter may count pins elsewhere in the legend (`T = 36 pins`).
        counts.retain(|(c, _)| c != own);
        counts.dedup();
        let n = match (counts.as_slice(), hint.pin_count) {
            (_, Some(n)) => n,
            ([(_, n)], None) => *n,
            _ => return None,
        };
        key_of(&format!("{}-{n}", &word.captures(text)?[1]))
    })?;
    Some(Seen {
        key,
        count: 1,
        page: *page,
        bbox: Some(line.bbox),
        text: line.text.clone(),
    })
}
/// The only family the document names, without a count (`QFN package`): with the count of the caller.
fn bare_family(doc: &PageText, n: u32) -> Option<Seen> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(&format!(r"\b({COUNTED_FAMILIES})\b")).expect("valid regex"));
    let mut found: Vec<Seen> = Vec::new();
    for page in &doc.pages {
        for line in &page.lines {
            let text = layout::join(&line.words);
            for c in re.captures_iter(&text) {
                // `SO 2`, `SON` in prose: two letters are too few.
                let Some(m) = c.get(1).filter(|m| m.len() >= 3) else {
                    continue;
                };
                let Some(key) = key_of(&format!("{}-{n}", m.as_str())) else {
                    continue;
                };
                match found.iter_mut().find(|s| s.key.family == key.family) {
                    Some(s) => s.count += 1,
                    None => found.push(Seen {
                        key,
                        count: 1,
                        page: page.number,
                        bbox: span_bbox(line, m.start(), m.end()),
                        text: text.clone(),
                    }),
                }
            }
        }
    }
    match found.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}
fn drawn_pitch(f: crate::pitch::Found) -> Extracted {
    Extracted {
        property: "pitch".into(),
        value: Value::qty(f.mm / 1000.0, Unit::Metre),
        conditions: Vec::new(),
        page: f.page,
        bbox: f.bbox,
        text: f.text,
        confidence: if f.named { 0.8 } else { 0.6 },
    }
}

fn pitch_res() -> &'static [Regex; 3] {
    static RE: OnceLock<[Regex; 3]> = OnceLock::new();
    RE.get_or_init(|| {
        [
            Regex::new(r"(?i)\bpitch\b[^0-9]{0,20}?(\d+(?:\.\d+)?)\s*(mm|mil)?").expect("valid regex"),
            Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*(mm|mil)?\s*pitch\b").expect("valid regex"),
            Regex::new(r"(?:^|\s)e\s+(\d\.\d{1,3})\s*(?:BSC|TYP|Typ)\b()").expect("valid regex"),
        ]
    })
}

/// Pitch in mm: written in the text (`0.5mm pitch`, `Pitch 0.65`, `e 0.95 BSC`), else the name's own
/// pitch, else the usual one of the outlines the name can mean ([`NOMINAL_CONFIDENCE`]).
fn pitch(doc: &PageText, key: &PackageName, page: u32) -> Option<(Extracted, &'static str)> {
    let name = key.name();
    let mut found: Vec<(f64, bool, Extracted)> = Vec::new();
    for p in &doc.pages {
        for line in &p.lines {
            let text = layout::join(&line.words);
            let mentions = package_keys(&text).iter().any(|(_, _, k)| k.agrees(key));
            for re in pitch_res() {
                for c in re.captures_iter(&text) {
                    let (Some(all), Some(v)) = (c.get(0), c.get(1)) else {
                        continue;
                    };
                    let Ok(mut mm) = v.as_str().parse::<f64>() else {
                        continue;
                    };
                    // `leads having a pitch smaller than ~0.6 mm`: a bound, not this package's.
                    if all.as_str().contains('~') || all.as_str().to_lowercase().contains("than") {
                        continue;
                    }
                    // `pitch; 2.9 mm x 1.3 mm x 1 mm body` is the body after the pitch.
                    let after = &text[v.end()..];
                    let after = after.trim_start_matches([' ', 'm']);
                    if after.starts_with(['x', 'X', '×']) {
                        continue;
                    }
                    if c.get(2).is_some_and(|u| u.as_str().eq_ignore_ascii_case("mil")) {
                        mm *= 0.0254;
                    }
                    if !(0.2..=5.08).contains(&mm) {
                        continue;
                    }
                    found.push((
                        mm,
                        mentions,
                        Extracted {
                            property: "pitch".into(),
                            value: Value::qty(mm / 1000.0, Unit::Metre),
                            conditions: Vec::new(),
                            page: p.number,
                            bbox: span_bbox(line, all.start(), all.end()),
                            text: text.clone(),
                            confidence: if mentions { 0.85 } else { 0.7 },
                        },
                    ));
                }
            }
        }
    }
    let resolved = key.resolve(&Stated::default());
    let nominal = match key.stated.pitch {
        Some(p) => Some((p, format!("pitch in the package name {name}"), 0.8)),
        None => resolved
            .candidates()
            .next()
            .and_then(|o| o.pitch)
            .map(|p| (p, format!("nominal pitch of {name}"), NOMINAL_CONFIDENCE)),
    };
    // Nexperia gives a SOT23's `1.9 mm pitch` between pins 1 and 2: twice the lead pitch.
    let doubled = |mm: f64| {
        nominal
            .as_ref()
            .is_some_and(|(p, _, _)| (mm - 2.0 * p).abs() < 0.01)
    };
    if let Some((_, _, e)) = found.iter().find(|(mm, m, _)| *m && !doubled(*mm)) {
        return Some((e.clone(), "named_line"));
    }
    // Several outlines share the name: the drawing says which pitch this one has.
    let settled = key.stated.pitch.is_some() || resolved.chosen().is_some();
    if (nominal.is_none() || !settled)
        && let Some(f) = crate::pitch::drawn(doc, Some(key), None).filter(|f| !doubled(f.mm))
    {
        return Some((drawn_pitch(f), "drawing"));
    }
    // A pitch on a line that names no package may be another package's: the name's own comes first.
    if nominal.is_none()
        && let Some((first, _, e)) = found.first()
        && found.iter().all(|(mm, _, _)| (mm - first).abs() < 0.01)
    {
        return Some((e.clone(), "line"));
    }
    // The usual pitch of several outlines is a guess: no pitch is better than an assumed one.
    let (mm, text, confidence) = nominal.filter(|_| settled)?;
    let source = if key.stated.pitch.is_some() {
        "in_the_name"
    } else {
        "nominal"
    };
    let p = Extracted {
        property: "pitch".into(),
        value: Value::qty(mm / 1000.0, Unit::Metre),
        conditions: Vec::new(),
        page,
        bbox: None,
        text,
        confidence,
    };
    Some((p, source))
}
