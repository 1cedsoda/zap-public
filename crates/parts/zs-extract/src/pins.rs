//! Pin tables: a header with a number column (or one number column per package) and a name or function
//! column; rows that span several text lines are grouped around the line that carries the pin name.

use crate::layout::{self, Row, Table, union};
use crate::package::{hint_key, package_keys};
use crate::{Extraction, Extractor, Hint, PageText, PinRow};
use regex::Regex;
use std::sync::OnceLock;
use zs_identity::PackageName;
use zs_ir::PinType;

pub struct PinTable;

impl Extractor for PinTable {
    fn name(&self) -> &str {
        "pin_table"
    }
    fn version(&self) -> u32 {
        11
    }
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String> {
        // Chip passives have no pin table; what a table yields for them is an ordering-code chart.
        // Judged on the caller's hint: their datasheets rarely name the size as a package.
        let chip = hint
            .package
            .as_deref()
            .and_then(crate::package::key_of)
            .is_some_and(|k| k.size.is_some());
        if chip {
            return Ok(Extraction::default());
        }
        let hint = crate::package::trusted(doc, hint);
        let pins = indexed_names(pad_numbered(pins(doc, &hint), hint.pin_count));
        Ok(crate::confidence::with_pins(pins, |rows| {
            facts(doc, &hint, rows, false)
        }))
    }
}

fn words(label: &str) -> Vec<String> {
    label
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '#' || c == '/'))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn has(label: &str, any: &[&str]) -> bool {
    words(label).iter().any(|w| any.contains(&w.as_str()))
}

/// Chinese header words (LCSC copies of Chinese datasheets): no spaces between words, so by substring.
fn zh(label: &str, any: &[&str]) -> bool {
    any.iter().any(|k| label.contains(k))
}

fn is_number_label(label: &str) -> bool {
    if zh(label, &["引脚号", "管脚号", "引脚序号", "管脚序号", "脚位"]) {
        return true;
    }
    // `INPUT PIN NUMBER | DEVICE INPUT SIGNAL`: where a timer's signals come out, not the pinout.
    if has(label, &["input", "output"]) && has(label, &["number"]) {
        return false;
    }
    if has(label, &["part", "order", "ordering", "device", "marking"]) {
        return false;
    }
    let pin = has(label, &["pin", "pins", "terminal", "ball"]);
    let other = has(
        label,
        &[
            "name",
            "names",
            "function",
            "functions",
            "description",
            "type",
            "symbol",
        ],
    );
    (pin && !other) || has(label, &["no", "no.", "number", "#", "num", "nr"])
}

fn is_package_label(label: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\b(?:SOT|TSOP|SC|SOD|TO|DFN|WDFN|UDFN|XDFN|QFN|H?VQFN|H?WQFN|H?UQFN|SOP|SOIC|ESOP|MSOP|TSSOP|SSOP|ESSOP",
            r"|LQFP|TQFP|USP|SON|WSON|DIP|PDIP|BGA|LFBGA|UFBGA|TFBGA|WLCSP|CSP|UFQFPN|VFQFPN)[-\s]?\d"
        ))
        .expect("valid regex")
    });
    !package_keys(label).is_empty() || re.is_match(label)
}

/// TI-style package designators (`D, DDU,`, `DBV or DCK`, `SOIC, PDIP, SO,`) and part numbers heading
/// one number column each (`LMV321`).
fn is_designator_label(label: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^(?:[A-Z]{1,5}|[A-Z]{2,}\d{2,}[A-Z]*(?:-[A-Z0-9]{1,3})?)$").expect("valid regex")
    });
    let toks: Vec<&str> = label
        .split([',', ' '])
        .filter(|t| !t.is_empty() && *t != "or")
        .collect();
    !toks.is_empty() && toks.iter().all(|t| re.is_match(t))
}

/// How well a designator column fits the MPN: the letters of its tokens the MPN contains.
fn designator_fit(label: &str, mpn: &str) -> usize {
    let up = mpn.to_uppercase();
    label
        .split([',', ' ', '-'])
        .filter(|t| t.len() >= 2 && *t != "or" && up.contains(*t))
        .map(str::len)
        .sum()
}

/// The pin's function in one spelling, for comparing names: an op-amp input as `IN+A` / `IN-1` from
/// `Non-Inverting Input A`, `+IN A`, `IN A+`, `1IN+`, `Input A +`; any other name upper-cased without
/// spaces. Only spellings of the same function meet.
pub fn pin_role(name: &str) -> String {
    static RES: OnceLock<Vec<(Regex, Option<char>)>> = OnceLock::new();
    let res = RES.get_or_init(|| {
        [
            (r"^non-?\s?inverting\s+input\s*([a-d1-4])?$", Some('+')),
            (r"^inverting\s+input\s*([a-d1-4])?$", Some('-')),
            (r"^([+-])\s*in\s*([a-d1-4])?$", None),
            (r"^in\s*([a-d1-4])?\s*([+-])$", None),
            (r"^([1-4])\s*in\s*([+-])$", None),
            (r"^in\s*([+-])\s*([a-d1-4])?$", None),
            (r"^inputs?\s*([a-d1-4])?\s*([+-])$", None),
        ]
        .into_iter()
        .map(|(p, s)| (Regex::new(&format!("(?i){p}")).expect("valid regex"), s))
        .collect()
    });
    let t = name.trim().replace(['−', '–'], "-");
    for (re, sign) in res {
        if let Some(c) = re.captures(&t) {
            let mut sgn = *sign;
            let mut ch = String::new();
            for g in c.iter().skip(1).flatten() {
                match g.as_str() {
                    "+" => sgn = Some('+'),
                    "-" => sgn = Some('-'),
                    s => ch = s.to_uppercase(),
                }
            }
            if let Some(s) = sgn {
                return format!("IN{s}{ch}");
            }
        }
    }
    t.split_whitespace().collect::<String>().to_uppercase()
}

/// A pin name without footnote marks (`PC14-OSC32_IN(5)`) and with single spaces.
pub(crate) fn clean_name(name: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?:\s*\(\d{1,2}\))+$|\s*\[\d{1,2}\]$|\s+\d{2,3}$").expect("valid regex")
    });
    // A minus overstruck by the font comes out as `±`; no pin is called that.
    let n = name
        .replace('±', "−")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    // `NC.`: a full stop after a name is punctuation, not part of it.
    let s = re.replace(&n, "").trim().to_owned();
    match s.strip_suffix('.') {
        Some(head) if !head.contains('.') => head.to_owned(),
        _ => s,
    }
}

/// `PORT 1` and `PORT 2` are two pins; the 1 of a lone `VOUT 1` is the mark of a note.
fn indexed_names(mut rows: Vec<PinRow>) -> Vec<PinRow> {
    let split = |name: &str| {
        let (stem, k) = name.rsplit_once(' ')?;
        (k.len() == 1 && k.bytes().all(|b| b.is_ascii_digit())).then(|| (stem.to_owned(), k.to_owned()))
    };
    let found: std::collections::BTreeSet<(String, String)> =
        rows.iter().filter_map(|r| split(&r.name)).collect();
    for r in &mut rows {
        if let Some((stem, k)) = split(&r.name)
            && !found.iter().any(|(s, o)| *s == stem && *o != k)
        {
            r.name = stem;
        }
    }
    rows
}

/// A column of pictures: `Simplified outline`, `Graphic symbol`.
fn is_drawing_label(label: &str) -> bool {
    has(label, &["graphic", "graphics", "outline", "drawing"])
}

fn is_name_label(label: &str) -> bool {
    if is_drawing_label(label) {
        return false;
    }
    has(label, &["name", "names", "symbol", "signal", "mnemonic"])
        || zh(label, &["名称", "符号", "引脚名", "管脚名"])
}

fn is_desc_label(label: &str) -> bool {
    has(label, &["function", "functions", "description", "descriptions"])
        || zh(label, &["说明", "功能", "描述", "定义"])
}

fn is_type_label(label: &str) -> bool {
    has(label, &["type", "i/o", "io", "direction"]) || zh(label, &["类型"])
}

fn kw(label: &str) -> bool {
    is_drawing_label(label)
        || is_number_label(label)
        || is_package_label(label)
        || is_designator_label(label)
        || is_name_label(label)
        || is_desc_label(label)
        || is_type_label(label)
}

pub(crate) fn debug(doc: &PageText) -> String {
    layout::describe(&layout::tables(doc, &kw, &header))
}

fn header(cells: &[String]) -> bool {
    // `80 | 64 | Pin Name` over `LQFP | QFN`: counts and families in rows of their own.
    let named = cells.iter().any(|c| is_name_label(c));
    let family = |c: &String| {
        [
            "LQFP", "TQFP", "QFP", "QFN", "BGA", "MAP", "TSSOP", "SOIC", "DIP", "CSP", "WLCSP",
        ]
        .contains(&c.trim())
    };
    if named && cells.iter().any(family) && cells.iter().any(|c| c.trim().parse::<u32>().is_ok()) {
        return true;
    }
    let Some(num) = cells
        .iter()
        .position(|c| is_number_label(c) || is_package_label(c))
    else {
        return false;
    };
    cells
        .iter()
        .enumerate()
        .any(|(i, c)| i != num && !is_number_label(c) && (is_name_label(c) || is_desc_label(c)))
}

fn pin_name_ok(name: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9~/_+#!().\[\]\-]{1,24}$").expect("valid regex"));
    re.is_match(name) && name.chars().any(|c| c.is_ascii_alphabetic())
}

/// Whether a variant qualifier (`R5` in `3 (R5)`) is part of the MPN, as a whole token.
fn qualifier_in(mpn_upper: &str, q: &str) -> bool {
    let q = q.trim().to_uppercase();
    if q.is_empty() {
        return false;
    }
    mpn_upper.match_indices(&q).any(|(i, _)| {
        mpn_upper[i + q.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric())
    })
}

/// Pin numbers in a number cell: `1`, `6, 7`, `2-4`, `A1`, `EP`; `3 (R5) 1 (R5A)` lists variants, of
/// which the one the MPN names (else the first) is taken.
fn pin_numbers(text: &str, mpn: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"\(([^)]*)\)|\b(EP|EPAD|PAD|TAB|(?i:(?:cooling|exposed|thermal|heat)[ -]?(?:tab|pad|slug)))\b|\b([A-Z]{0,2}\d{1,3})(?:\s*[-~–∼～]\s*([A-Z]{0,2}\d{1,3}))?\b")
            .expect("valid regex")
    });
    // `33 [4]`: a reference to a note, not a pin.
    static NOTE: OnceLock<Regex> = OnceLock::new();
    let note = NOTE.get_or_init(|| Regex::new(r"\[\d{1,2}\]").expect("valid regex"));
    let text = &note.replace_all(text, " ");
    let mut groups: Vec<(Vec<String>, Option<String>)> = vec![(Vec::new(), None)];
    for c in re.captures_iter(text) {
        if let Some(q) = c.get(1) {
            if let Some(g) = groups.last_mut() {
                g.1 = Some(q.as_str().to_owned());
            }
            groups.push((Vec::new(), None));
            continue;
        }
        let Some(g) = groups.last_mut() else { continue };
        if let Some(m) = c.get(2) {
            let pad = m.as_str();
            g.0.push(if pad.len() > 4 { "EP" } else { pad }.to_owned());
        } else if let Some(a) = c.get(3) {
            let a = a.as_str();
            match c.get(4).map(|m| m.as_str()) {
                Some(b) => match (a.parse::<u32>(), b.parse::<u32>()) {
                    (Ok(lo), Ok(hi)) if lo < hi && hi - lo <= 64 => {
                        g.0.extend((lo..=hi).map(|n| n.to_string()))
                    }
                    _ => {
                        g.0.push(a.to_owned());
                        g.0.push(b.to_owned());
                    }
                },
                None => g.0.push(a.to_owned()),
            }
        }
    }
    groups.retain(|g| !g.0.is_empty());
    if groups.iter().any(|g| g.1.is_some()) {
        let up = mpn.to_uppercase();
        let pick = groups
            .iter()
            .find(|g| g.1.as_deref().is_some_and(|q| qualifier_in(&up, q)))
            .or(groups.first());
        return pick.map(|g| g.0.clone()).unwrap_or_default();
    }
    groups.into_iter().flat_map(|g| g.0).collect()
}

/// Electrical type from a type column code (`I`, `O`, `I/O`, `P`, `OD`).
fn type_code(code: &str) -> Option<PinType> {
    Some(match code.trim().to_uppercase().as_str() {
        "I" | "IN" | "INPUT" | "DI" | "AI" => PinType::Input,
        "O" | "OUT" | "OUTPUT" | "DO" | "AO" => PinType::Output,
        "I/O" | "IO" | "B" => PinType::Bidirectional,
        "P" | "PWR" | "POWER" | "S" | "G" | "GND" | "SUPPLY" => PinType::PowerIn,
        "OD" | "OC" => PinType::OpenCollector,
        "NC" => PinType::NoConnect,
        _ => return None,
    })
}

/// Electrical type inferred from a pin's name and description. Ground pins are `PowerIn`, as in KiCad.
pub fn pin_type(name: &str, description: &str) -> Option<PinType> {
    let n: String = name
        .to_uppercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '/' | '+'))
        .collect();
    let d = description.to_lowercase();
    let any = |ws: &[&str]| ws.iter().any(|w| d.contains(w));
    if matches!(n.as_str(), "NC" | "DNC" | "NU" | "N/C")
        || any(&[
            "no connect",
            "not connect",
            "no connection",
            "no internal connection",
            "do not connect",
        ])
    {
        return Some(PinType::NoConnect);
    }
    if matches!(n.as_str(), "EP" | "EPAD" | "PAD" | "TAB" | "THERMALPAD") {
        return Some(if any(&["ground", "gnd"]) {
            PinType::PowerIn
        } else {
            PinType::Passive
        });
    }
    if n.starts_with("GND")
        || n.ends_with("GND")
        || n.starts_with("VSS")
        || n == "GROUND"
        || d.starts_with("ground")
    {
        return Some(PinType::PowerIn);
    }
    let supply = [
        "VIN", "VCC", "VDD", "VBAT", "VS", "VDDA", "AVDD", "DVDD", "PVIN", "VCCA", "VBUS", "VSUP", "V+",
        "VDDIO",
    ];
    if supply.contains(&n.as_str())
        || (n == "IN" && any(&["supply", "input voltage", "power"]))
        || any(&[
            "power supply",
            "supply voltage",
            "supply input",
            "input voltage",
            "power input",
            "input supply",
        ])
    {
        return Some(PinType::PowerIn);
    }
    if any(&["open drain", "open-drain", "open collector", "open-collector"]) {
        return Some(PinType::OpenCollector);
    }
    if matches!(n.as_str(), "VOUT" | "VO" | "VREG")
        || (n == "OUT" && any(&["output voltage", "regulat"]))
        || any(&["output voltage", "regulated output"])
    {
        return Some(PinType::PowerOut);
    }
    if any(&["bidirectional", "bi-directional", "input/output"]) {
        return Some(PinType::Bidirectional);
    }
    if matches!(
        n.as_str(),
        "EN" | "CE" | "SHDN" | "ON/OFF" | "FB" | "ADJ" | "SET" | "SENSE"
    ) || any(&["enable", "shutdown", "feedback", "adjust"])
    {
        return Some(PinType::Input);
    }
    if d.starts_with("output") || d.contains(" output") {
        return Some(PinType::Output);
    }
    if d.starts_with("input") || d.contains(" input") {
        return Some(PinType::Input);
    }
    None
}

struct Layout {
    num: usize,
    name: usize,
    /// No name column: the name is the first word of the function column.
    split_name: bool,
    desc: Option<usize>,
    kind: Option<usize>,
    package: Option<PackageName>,
    matches_want: bool,
    /// Number columns set so close that several packages share a cell (`19 16` under `SSOP20 SOP16`):
    /// the columns in order and the position of the wanted package among their numbers.
    slots: Option<(Vec<usize>, usize)>,
}

/// What the document says about the part and its packages outside the pin table.
struct Mentions {
    /// The words of the rows that name the part itself (ordering and package tables).
    own: Vec<Vec<String>>,
    /// All text, upper case.
    all: String,
}

fn mentions(doc: &PageText, mpn: &str) -> Mentions {
    let part = crate::package::part_pattern(mpn);
    let mut own = Vec::new();
    let mut all = String::new();
    for page in &doc.pages {
        for r in layout::rows(page) {
            let words: Vec<String> = r.words.iter().map(|w| w.text.to_uppercase()).collect();
            all.push_str(&words.join(" "));
            all.push('\n');
            let names = |w: &String| part.as_ref().is_some_and(|p| p.is_match(w));
            if mpn.len() >= 5 && words.iter().any(names) {
                own.push(words);
            }
        }
    }
    Mentions { own, all }
}

/// How the document ties a column headed with a package or its code to the part: the part's own row in the
/// ordering table names it, or it is the one with the part's pin count (`SOT-23 (5)`, `8-pin SOIC`).
fn evidence(label: &str, said: &Mentions, hint: &Hint) -> u32 {
    let label = label.to_uppercase();
    let words: Vec<&str> = label
        .split([' ', ',', '/', '(', ')'])
        .filter(|w| w.len() >= 2 && !["PIN", "PINS", "NO", "NO.", "NUMBER", "OR"].contains(w))
        .collect();
    let same = |w: &str, t: &str| {
        w.trim_matches(|c: char| !c.is_alphanumeric())
            .strip_prefix(t)
            .is_some_and(|r| r.chars().all(|c| c.is_ascii_digit() || c == '-'))
    };
    // `MD = 144 MAPBGA`, `LH = 64 LQFP`: the legend of the part number's codes.
    static LEGEND: OnceLock<Regex> = OnceLock::new();
    let legend = LEGEND.get_or_init(|| Regex::new(r"\b([A-Z]{2,3}) = ([^=\n]{3,40})").expect("valid regex"));
    let tail = hint.mpn.to_uppercase();
    let tail = tail.get(4..).unwrap_or_default();
    let coded = |t: &str| {
        let own: String = t.chars().filter(char::is_ascii_digit).collect();
        if !own.is_empty() && hint.pin_count.is_some_and(|n| own != n.to_string()) {
            return false;
        }
        let family = t.trim_matches(|c: char| !c.is_ascii_alphabetic());
        family.len() >= 3
            && legend.captures_iter(&said.all).any(|c| {
                tail.contains(&c[1])
                    && c[2].contains(family)
                    && hint.pin_count.is_none_or(|n| c[2].contains(&n.to_string()))
            })
    };
    let row = |t: &str| said.own.iter().any(|r| r.iter().any(|w| same(w, t)));
    let counted = |t: &str| {
        hint.pin_count.is_some_and(|n| {
            [
                format!("{t} ({n})"),
                format!("{t}-{n} "),
                format!("{n}-PIN {t}"),
                format!("{n}-LEAD {t}"),
            ]
            .iter()
            .any(|p| said.all.contains(p.as_str()))
        })
    };
    // The code itself in the part number (`DRV` of `TLV75730PDRV`), or the family member's own column.
    let fit = designator_fit(&label.replace("NO.", ""), &hint.mpn);
    if fit > 0 {
        return 3 + fit as u32;
    }
    words
        .iter()
        .map(|t| {
            if row(t) || coded(t) {
                3
            } else if counted(t) {
                2
            } else {
                0
            }
        })
        .max()
        .unwrap_or(0)
}

fn layout_of(t: &Table, want: Option<&PackageName>, hint: &Hint, said: &Mentions) -> Option<Layout> {
    // The count over the family (`80` / `LQFP`) is the package's name turned round.
    static COUNT_FIRST: OnceLock<Regex> = OnceLock::new();
    let count_first = COUNT_FIRST
        .get_or_init(|| Regex::new(r"^(\d{1,3})\s+((?:MAP\s?)?[A-Z]{3,8})$").expect("valid regex"));
    static PIN_FIRST: OnceLock<Regex> = OnceLock::new();
    let pin_first = PIN_FIRST.get_or_init(|| {
        Regex::new(r"(?i)\b(\d{1,3})[\s-](?:pins?|leads?|balls?)\s+([A-Z]{3,8})\b").expect("valid regex")
    });
    // Beside a column of outlines a last column headed `Symbol` holds the schematic symbol.
    let mut labels = t.labels();
    for l in &mut labels {
        *l = pin_first.replace_all(l, "$2-$1").into_owned();
        if let Some(c) = count_first.captures(l.trim()) {
            *l = format!("{}-{}", c[2].replace(' ', ""), &c[1]);
        }
    }
    if let Some(i) = labels.iter().position(|l| is_drawing_label(l)) {
        for l in &mut labels[i + 1..] {
            if l.trim().eq_ignore_ascii_case("symbol") {
                *l = "Graphic symbol".into();
            }
        }
    }
    let find = |pred: &dyn Fn(&str) -> bool, not: &[Option<usize>]| {
        labels
            .iter()
            .enumerate()
            .find(|(i, l)| !not.contains(&Some(*i)) && pred(l))
            .map(|(i, _)| i)
    };
    let pkg_cols: Vec<(usize, PackageName)> = labels
        .iter()
        .enumerate()
        .flat_map(|(i, l)| package_keys(l).into_iter().map(move |(_, _, k)| (i, k)))
        .collect();
    let (num, package, matches_want) = if pkg_cols.is_empty() {
        let designated = labels
            .iter()
            .enumerate()
            .filter(|(_, l)| !is_name_label(l) && !is_desc_label(l) && !is_type_label(l))
            .filter(|(_, l)| {
                let rest: String = l
                    .split_whitespace()
                    .filter(|w| !w.eq_ignore_ascii_case("pin"))
                    .collect::<Vec<_>>()
                    .join(" ");
                !rest.is_empty() && is_designator_label(&rest)
            })
            .max_by_key(|(i, l)| (designator_fit(l, &hint.mpn), usize::MAX - i))
            .map(|(i, _)| i);
        (
            designated
                .or_else(|| {
                    // `Number` over `Pins`: a caption column (`Table 620. GPIO pins`) says `pins` too.
                    find(
                        &|l: &str| {
                            is_number_label(l)
                                && !l.to_lowercase().starts_with("table")
                                && has(l, &["no", "no.", "number", "#", "num", "nr"])
                        },
                        &[],
                    )
                })
                .or_else(|| {
                    find(
                        &|l: &str| is_number_label(l) && !l.to_lowercase().starts_with("table"),
                        &[],
                    )
                })?,
            None,
            false,
        )
    } else {
        // The column of that very name before one that could mean the same.
        let by_want = want.and_then(|w| {
            let same = pkg_cols.iter().find(|(_, k)| k.name() == w.name());
            same.or_else(|| pkg_cols.iter().find(|(_, k)| k.agrees(w)))
        });
        let pick = by_want
            .or_else(|| {
                // NXP counts the pad of a no-lead package (`HVQFN33`).
                hint.pin_count.and_then(|n| {
                    let of = |n| pkg_cols.iter().find(|(_, k)| k.leads() == n);
                    of(n).or_else(|| of(n + 1))
                })
            })
            .or(pkg_cols.first())?;
        (pick.0, Some(pick.1.clone()), by_want.is_some())
    };
    // Several package columns, none of which carries the wanted name: what the document says of the part.
    // Numbers of the wrong package are worse than none.
    let given = |c: usize| {
        t.body
            .iter()
            .map(|r| pin_numbers(&t.text(r, c), &hint.mpn))
            .collect::<Vec<_>>()
    };
    let rivals: Vec<usize> = (0..labels.len())
        .filter(|&i| {
            let l: String = labels[i]
                .split_whitespace()
                .filter(|w| {
                    // `PIN (1) HSOIC`: the note's number is no part of the name.
                    !matches!(w.to_uppercase().as_str(), "PIN" | "PINS" | "NO." | "NO") && !w.starts_with('(')
                })
                .collect::<Vec<_>>()
                .join(" ");
            !is_name_label(&l)
                && !is_desc_label(&l)
                && !is_type_label(&l)
                && (is_package_label(&l) || !l.is_empty() && is_designator_label(&l))
                && given(i).iter().filter(|n| !n.is_empty()).count() >= 2
        })
        .collect();
    // A column that numbers more leads than the part has is another package's.
    let top = |c: usize| {
        given(c)
            .iter()
            .flatten()
            .filter_map(|x| x.parse::<u32>().ok())
            .max()
    };
    let beyond = |c: usize| hint.pin_count.zip(top(c)).is_some_and(|(n, top)| top > n + 1);
    let exact = |c: usize| {
        hint.pin_count
            .zip(top(c))
            .is_some_and(|(n, top)| top == n || top == n + 1)
    };
    let only = {
        let mut fit = rivals.iter().copied().filter(|&i| exact(i));
        fit.next().filter(|_| fit.next().is_none())
    };
    let settled = matches_want
        || designator_fit(&labels[num], &hint.mpn) > 0
        || package
            .as_ref()
            .is_some_and(|p| hint.pin_count == Some(p.leads()))
            && pkg_cols
                .iter()
                .filter(|(i, k)| hint.pin_count == Some(k.leads()) && *i != num)
                .count()
                == 0;
    let (num, package, matches_want) = if let Some(one) = only
        && rivals.len() >= 2
        && rivals.contains(&num)
        && beyond(num)
    {
        let k = package_keys(&labels[one]).into_iter().next().map(|k| k.2);
        (one, k, true)
    } else if !settled && rivals.len() >= 2 {
        let scored: Vec<(u32, usize)> = rivals
            .iter()
            .map(|&i| (evidence(&labels[i], said, hint), i))
            .collect();
        let top = scored.iter().map(|s| s.0).max().unwrap_or(0);
        let mut best = scored.iter().filter(|s| s.0 == top).map(|s| s.1);
        let one = best.next()?;
        if top == 0 {
            (num, package, matches_want)
        } else if best.any(|o| given(o) != given(one)) {
            return None;
        } else {
            let k = package_keys(&labels[one]).into_iter().next().map(|k| k.2);
            (one, k, true)
        }
    } else {
        (num, package, matches_want)
    };
    // A package column that holds a drawing rather than numbers (`SOT-89` over `1 2 3`): the plain
    // `Pin` column numbers the rows.
    let (num, package, matches_want) = if package.is_some() {
        let count = |c: usize| {
            t.body
                .iter()
                .filter(|r| !pin_numbers(&t.text(r, c), &hint.mpn).is_empty())
                .count()
        };
        let plain = find(&|l: &str| is_number_label(l) && !is_package_label(l), &[]);
        match plain {
            Some(p) if count(num) < 2 && count(p) >= 2 => (p, None, false),
            _ => (num, package, matches_want),
        }
    } else {
        (num, package, matches_want)
    };
    // `PINS` heading `NAME` and `NO`: the column that holds the numbers.
    let numbered = |c: usize| {
        t.body
            .iter()
            .filter(|r| !pin_numbers(&t.text(r, c), &hint.mpn).is_empty())
            .count()
    };
    let num = if numbered(num) == 0 {
        (0..labels.len())
            .filter(|&i| is_number_label(&labels[i]))
            .max_by_key(|&i| (numbered(i), std::cmp::Reverse(i)))
            .filter(|&i| numbered(i) > 0)
            .unwrap_or(num)
    } else {
        num
    };
    let not_pkg: Vec<Option<usize>> = pkg_cols
        .iter()
        .map(|(i, _)| Some(*i))
        .chain([Some(num)])
        .collect();
    let name = find(&|l: &str| has(l, &["name", "names"]), &not_pkg[..])
        .or_else(|| find(&is_name_label, &not_pkg[..]))
        .or_else(|| {
            // `No. | Pin | Description`: beside a column of numbers, `Pin` heads the names.
            let i = find(
                &|l: &str| matches!(words(l).as_slice(), [w] if w == "pin" || w == "pins"),
                &not_pkg[..],
            )?;
            let named = t.body.iter().filter(|r| pin_name_ok(&t.text(r, i))).count();
            (named >= 2 && named > numbered(i)).then_some(i)
        });
    let mut skip = not_pkg.clone();
    skip.push(name);
    let desc = find(&is_desc_label, &skip[..]);
    skip.push(desc);
    let kind = find(&is_type_label, &skip[..]);
    let (mut name, split_name) = match (name, desc) {
        (Some(n), _) => (n, false),
        (None, Some(d)) => (d, true),
        (None, None) => return None,
    };
    // `Pin | Symbol | Description` with `I/O`, `O`, `I` under Symbol: the names are in Description.
    // (`IN`, `OUT` and `GND` are names as well as codes.)
    if !split_name
        && !has(&labels[name], &["name"])
        && let Some(d) = desc
    {
        let cells: Vec<String> = t
            .body
            .iter()
            .map(|r| t.text(r, name))
            .filter(|s| !s.trim().is_empty())
            .collect();
        let names = ["IN", "OUT", "GND", "NC"];
        let codes = cells
            .iter()
            .filter(|s| type_code(s).is_some() && !names.contains(&s.trim()))
            .count();
        if !cells.is_empty() && 5 * codes >= 3 * cells.len() {
            name = d;
        }
    }
    // Package names over the number columns, more of them than columns: one slot per package.
    // Unknown names (`ESSOP10`) keep their place.
    // Names joined by a comma (`SO20, TSSOP20`) share one.
    let pkg_words: Vec<Vec<Option<PackageName>>> = labels
        .iter()
        .flat_map(|l| {
            let mut slots: Vec<Vec<&str>> = Vec::new();
            let mut joined = false;
            for w in l.split_whitespace() {
                if is_package_label(w) {
                    match slots.last_mut() {
                        Some(s) if joined => s.push(w),
                        _ => slots.push(vec![w]),
                    }
                }
                joined = w.ends_with([',', '/']);
            }
            slots
        })
        .map(|s| {
            s.iter()
                .map(|w| crate::package::key_of(w.trim_end_matches([',', '/'])))
                .collect()
        })
        .collect();
    let slot_of =
        |ok: &dyn Fn(&PackageName) -> bool| pkg_words.iter().position(|s| s.iter().flatten().any(ok));
    let num_cols: Vec<usize> = (0..labels.len())
        .filter(|&i| {
            i != name
                && Some(i) != desc
                && Some(i) != kind
                && (is_number_label(&labels[i]) || labels[i].split_whitespace().any(is_package_label))
        })
        .collect();
    let slots = (pkg_words.len() >= 3 && num_cols.len() < pkg_words.len()).then(|| {
        let at = want
            .and_then(|w| slot_of(&|k| k.name() == w.name()).or_else(|| slot_of(&|k| k.agrees(w))))
            .or_else(|| hint.pin_count.and_then(|n| slot_of(&|k| k.leads() == n)))
            .unwrap_or(0);
        (num_cols, at)
    });
    let package = match &slots {
        Some((_, at)) => pkg_words
            .get(*at)
            .and_then(|s| s.iter().flatten().next().cloned()),
        None => package,
    };
    let slots = slots.or_else(|| shared_column(t, &labels[num], num, hint, want));
    Some(Layout {
        num,
        name,
        split_name,
        desc,
        kind,
        package,
        matches_want,
        slots,
    })
}

/// One column for two or more packages, whose numbers stand side by side in its cells (`2 C1 3 4`, `1 A1`):
/// the place of the wanted package among the header's names or codes; failing that the numbers whose kind
/// fits, since a grid array has balls (`A1`) where a leaded package has pins.
fn shared_column(
    t: &Table,
    label: &str,
    num: usize,
    hint: &Hint,
    want: Option<&PackageName>,
) -> Option<(Vec<usize>, usize)> {
    let cells: Vec<Vec<String>> = t
        .body
        .iter()
        .map(|r| {
            t.text(r, num)
                .split_whitespace()
                // `43 [3]`: a note, not a second package.
                .filter(|w| !w.starts_with('['))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|c: &Vec<String>| !c.is_empty())
        .collect();
    if cells.iter().any(|c| {
        c.iter()
            .any(|w| w.len() > 3 && w.ends_with([',', '-', '–']) || w.ends_with([',', ';']))
    }) {
        return None;
    }
    let ball = |w: &str| {
        w.starts_with(|c: char| c.is_ascii_uppercase()) && w.ends_with(|c: char| c.is_ascii_digit())
    };
    let k = (2..=6).find(|k| {
        let full = cells.iter().filter(|c| c.len() == *k).count();
        full >= 3 && 4 * full >= 3 * cells.len()
    })?;
    let full: Vec<&Vec<String>> = cells.iter().filter(|c| c.len() == k).collect();
    // Codes in the header, or in the body's first rows where the header was cut short.
    let packages: Vec<PackageName> = package_keys(label).into_iter().map(|(_, _, p)| p).collect();
    let codes: Vec<&str> = label
        .split_whitespace()
        .filter(|w| {
            !matches!(
                w.to_uppercase().as_str(),
                "PIN" | "PINS" | "NO." | "NO" | "NUMBER"
            )
        })
        .collect();
    let by_package = (packages.len() == k)
        .then(|| {
            want.and_then(|w| packages.iter().position(|p| p.agrees(w)))
                .or_else(|| {
                    let n = hint.pin_count?;
                    let mut fit = (0..k).filter(|&i| packages[i].leads() == n);
                    fit.next().filter(|_| fit.next().is_none())
                })
        })
        .flatten();
    let by_code = (codes.len() == k && !label.contains([',', '/']))
        .then(|| {
            (0..k)
                .filter(|&i| designator_fit(codes[i], &hint.mpn) > 0)
                .max_by_key(|&i| designator_fit(codes[i], &hint.mpn))
        })
        .flatten();
    let by_count = || {
        let n = hint.pin_count?;
        (0..k).find(|&i| {
            let balls = full.iter().filter(|c| ball(&c[i])).count();
            let top = full.iter().filter_map(|c| c[i].parse::<u32>().ok()).max();
            balls == 0 && top.is_some_and(|t| t == n || t == n + 1)
        })
    };
    // Balls are left when no column of pins has the count.
    let by_kind = || (0..k).find(|&i| 2 * full.iter().filter(|c| ball(&c[i])).count() > full.len());
    let at = by_package.or(by_code).or_else(by_count).or_else(by_kind)?;
    Some((vec![num], at))
}

/// `IN 1 to IN 8`, `D0-D7`: the names of a numbered group, when it has `n` of them.
pub(crate) fn group_names(name: &str, n: usize) -> Option<Vec<String>> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^([A-Za-z_/#~.]*)\s?\[?(\d{1,2})\]?\s*(?:to|through|thru|[-–−~∼]|\.{2,3}|…)\s*([A-Za-z_/#~.]*)\s?\[?(\d{1,2})\]?$")
            .expect("valid regex")
    });
    let c = re.captures(name.trim())?;
    let (a, b): (usize, usize) = (c[2].parse().ok()?, c[4].parse().ok()?);
    let prefix = &c[1];
    if prefix.is_empty() || !(c[3].is_empty() || c[3] == *prefix) || a.abs_diff(b) + 1 != n {
        return None;
    }
    let one = |i: usize| format!("{prefix}{i}");
    Some(if a <= b {
        (a..=b).map(one).collect()
    } else {
        (b..=a).rev().map(one).collect()
    })
}

fn name_of(t: &Table, l: &Layout, row: &Row) -> (String, String) {
    let text = t.text(row, l.name);
    if l.split_name {
        // `V CC` is one name, its index set lower.
        static INDEXED: OnceLock<Regex> = OnceLock::new();
        let indexed = INDEXED
            .get_or_init(|| Regex::new(r"^([+\-−–]?[VIR]) ([A-Z][A-Z0-9]{1,4})\b").expect("valid regex"));
        let text = indexed.replace(&text, "$1$2").into_owned();
        let mut it = text.splitn(2, char::is_whitespace);
        let name = it.next().unwrap_or("").to_owned();
        (name, it.next().unwrap_or("").trim().to_owned())
    } else {
        (text, String::new())
    }
}

/// The capitals a text starts with when words of a description follow.
fn first_token(name: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^([A-Z][A-Z0-9_/+\-#]*)\s+.*\b[A-Za-z]?[a-z]{3,}").expect("valid regex")
    });
    match re.captures(name.trim()) {
        Some(c) => c[1].to_owned(),
        None => name.to_owned(),
    }
}

fn read(t: &Table, l: &Layout, hint: &Hint) -> Vec<PinRow> {
    // `[1] Pin state at reset for …`: the notes under the table, set as close as its rows.
    let end = (1..t.body.len())
        .find(|&i| {
            let ws = &t.body[i].words;
            ws.len() > 3
                && ws[0]
                    .text
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .is_some_and(|s| s.parse::<u32>().is_ok())
        })
        .unwrap_or(t.body.len());
    let named: Vec<usize> = (0..end)
        .filter(|&i| pin_name_ok(&name_of(t, l, &t.body[i]).0))
        .collect();
    let num_text = |i: usize| match &l.slots {
        Some((cols, at)) => cols
            .iter()
            .flat_map(|&c| {
                t.text(&t.body[i], c)
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .nth(*at)
            .unwrap_or_default(),
        None => t.text(&t.body[i], l.num),
    };
    let dash = |s: &str| {
        let s = s.trim();
        !s.is_empty()
            && (s.chars().all(|c| matches!(c, '-' | '—' | '–' | '−')) || s.eq_ignore_ascii_case("none"))
    };
    let numbered: Vec<usize> = (0..end)
        .filter(|&i| !pin_numbers(&num_text(i), &hint.mpn).is_empty())
        .collect();
    // A name over several lines (`/HOLD or /RESET` `(IO3)`) belongs to the line with the number; a row
    // whose number is a dash is a pin this package lacks.
    let by_number = numbered.len() >= 2 && 2 * numbered.len() >= named.len();
    let anchors: Vec<usize> = if by_number {
        (0..end)
            .filter(|&i| {
                numbered.contains(&i)
                    || (dash(&num_text(i))
                        && (!name_of(t, l, &t.body[i]).0.trim().is_empty()
                            // `None` on the line above the name (`ACT#`) of a cell set higher.
                            || [i.wrapping_sub(1), i + 1].iter().any(|&j| {
                                t.body.get(j).is_some_and(|r| {
                                    (r.center() - t.body[i].center()).abs() < 10.0
                                        && num_text(j).trim().is_empty()
                                        && pin_name_ok(&name_of(t, l, r).0)
                                })
                            })))
            })
            .collect()
    } else {
        named
    };
    if anchors.is_empty() {
        return Vec::new();
    }
    let mux = t.columns.iter().filter(|c| layout::is_mux(&c.label)).count() >= 2;
    let mut groups: Vec<Vec<usize>> = anchors.iter().map(|&a| vec![a]).collect();
    for i in 0..end {
        if anchors.contains(&i) {
            continue;
        }
        // The rows of a multiplexing table are aligned at the top: a name goes on below its number.
        if mux {
            if let Some(k) = (0..anchors.len()).rev().find(|&k| anchors[k] < i) {
                // Not the text below the table.
                let above = *groups[k].last().unwrap_or(&anchors[k]);
                if t.body[i].center() - t.body[above].center() < 14.0 {
                    groups[k].push(i);
                }
            }
            continue;
        }
        let y = t.body[i].center();
        let mut best = 0;
        for k in 1..anchors.len() {
            if (t.body[anchors[k]].center() - y).abs() < (t.body[anchors[best]].center() - y).abs() {
                best = k;
            }
        }
        // Lines past the first or last pin belong to it only when close (not the next section).
        let first = t.body[anchors[0]].center();
        let last = t.body[anchors[anchors.len() - 1]].center();
        if (y > last + 14.0 || y < first - 14.0) && by_number {
            continue;
        }
        groups[best].push(i);
    }
    let described = |i: &usize| {
        let n = t.text(&t.body[*i], l.name);
        first_token(&n) != n
    };
    let wide = 2 * anchors.iter().filter(|i| described(i)).count() > anchors.len();
    let mut out = Vec::new();
    for (k, g) in groups.iter_mut().enumerate() {
        g.sort_unstable();
        let anchor = &t.body[anchors[k]];
        let (mut name, first_desc) = name_of(t, l, anchor);
        if by_number && !l.split_name {
            name = g
                .iter()
                .map(|&i| t.text(&t.body[i], l.name))
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        // `GND1` centred between the lines of its numbers (`2`, `8`): the name of both.
        if by_number && !l.split_name && name.trim().is_empty() {
            let bare = |j: usize| t.text(&t.body[j], l.name).trim().is_empty();
            let between = |a: usize, b: usize| {
                let mut named = (a + 1..b).filter(|&j| !bare(j));
                let one = named.next()?;
                (named.next().is_none()
                    && bare(a)
                    && bare(b)
                    && t.body[b].center() - t.body[a].center() < 26.0)
                    .then(|| t.text(&t.body[one], l.name))
            };
            let here = anchors[k];
            let up = k.checked_sub(1).and_then(|p| between(anchors[p], here));
            let down = anchors.get(k + 1).and_then(|&n| between(here, n));
            if let (Some(n), None) | (None, Some(n)) = (up, down) {
                name = n;
            }
        }
        // Text from below or beside the table on the name's next line (`PTA6` / `with up to`).
        {
            let own = t.text(anchor, l.name);
            let prose = |w: &str| {
                w.chars().all(|c| c.is_lowercase()) && w.chars().count() >= 2 && w != "or" && w != "and"
            };
            // A group's title on the line above (`Power` over `VDD`, `Control signal` over `SEL`).
            let title = |w: &str| {
                let mut cs = w.chars();
                cs.next().is_some_and(char::is_uppercase)
                    && w.chars().count() >= 4
                    && cs.all(char::is_lowercase)
            };
            let titled = |i: usize| {
                let line = t.text(&t.body[i], l.name);
                line.split_whitespace().next().is_some_and(title)
            };
            // Halfway to the next name the line heads what follows.
            let y = |i: usize| t.body[i].center();
            let below = anchors.get(k + 1).is_some_and(|&next| {
                g.last().is_some_and(|&i| {
                    i != anchors[k] && titled(i) && y(next) - y(i) <= 1.2 * (y(i) - y(anchors[k]))
                })
            });
            if pin_name_ok(&own)
                && !own.split_whitespace().any(title)
                && (g[0] != anchors[k] && titled(g[0]) || below)
            {
                name = own.clone();
            }
            let caption = name.contains("Table ") || name.contains("Figure ");
            if g.len() > 1 && pin_name_ok(&own) && (caption || name.split_whitespace().any(prose)) {
                name = own;
            }
        }
        // One row for several variants (`CH340T/R/G: … XI`, `CH340C: … NC`, `CH340B: … RST#`): the name
        // of the variant the MPN is.
        if by_number
            && !l.split_name
            && let Some(d) = l.desc.filter(|&d| d != l.name)
            && let Some(v) = variant_name(t, g, l.name, d, &hint.mpn)
        {
            name = v;
        }
        // `SCK I Serial clock`: a name whose column runs on into the next ones.
        if !l.split_name && wide {
            name = first_token(&name);
        }
        let raw = name.clone();
        let name = clean_name(&name);
        if name.is_empty() || name.len() > 40 {
            continue;
        }
        let joined = |col: usize| {
            g.iter()
                .map(|&i| t.text(&t.body[i], col))
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut description = first_desc;
        if let Some(d) = l.desc.filter(|&d| d != l.name) {
            let more = joined(d);
            if !more.is_empty() {
                description = if description.is_empty() {
                    more
                } else {
                    format!("{description} {more}")
                };
            }
        }
        let num_joined = if l.slots.is_some() {
            g.iter()
                .map(|&i| num_text(i))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            joined(l.num)
        };
        let mut numbers = pin_numbers(&num_joined, &hint.mpn);
        numbers.retain(|n| n != "0");
        // `Q0, Q1, … Q7` against `15, 1, … 7`: one name per number.
        let mut list: Vec<String> = name
            .split(',')
            .map(|s| s.trim().trim_start_matches("and ").trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        if list.len() > 1 {
            let num_words: Vec<String> = joined(l.num)
                .split([',', ' '])
                .filter(|w| !w.is_empty() && w.chars().any(|c| c.is_ascii_alphabetic()))
                .map(str::to_owned)
                .collect();
            list.extend(num_words);
            numbers.retain(|n| n.bytes().all(|b| b.is_ascii_digit()));
        }
        if let Some(group) = group_names(&raw, numbers.len()).filter(|g| g.len() > 1) {
            list = group;
        }
        if list.len() > 1 && list.len() == numbers.len() {
            for (number, one) in numbers.into_iter().zip(list) {
                out.push(PinRow {
                    number,
                    pin_type: pin_type(&one, &description),
                    name: one,
                    description: description.clone(),
                    page: anchor.page,
                    bbox: union(g.iter().flat_map(|&i| t.body[i].words.iter())),
                });
            }
            continue;
        }
        let pin_type = l
            .kind
            .and_then(|c| type_code(&t.text(anchor, c)))
            .or_else(|| pin_type(&name, &description));
        let bbox = union(g.iter().flat_map(|&i| t.body[i].words.iter()));
        if numbers.is_empty() {
            // Kept without a number: an `NC` row the package lists as `—` may still get the free numbers.
            out.push(PinRow {
                number: String::new(),
                name,
                pin_type,
                description,
                page: anchor.page,
                bbox,
            });
            continue;
        }
        for number in numbers {
            out.push(PinRow {
                number,
                name: name.clone(),
                pin_type,
                description: description.clone(),
                page: anchor.page,
                bbox,
            });
        }
    }
    out
}

/// The name line of a row group that belongs to the MPN's variant, where the descriptions start with
/// variant prefixes (`CH340T/R/G:`, `CH340C:`): each name line takes the last prefix at or above it.
fn variant_name(t: &Table, g: &[usize], name_col: usize, desc_col: usize, mpn: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^([A-Z0-9][A-Z0-9/\-]{2,})\s*[:：]").expect("valid regex"));
    let mpn = mpn.to_uppercase();
    let expand = |prefix: &str| -> Vec<String> {
        let mut parts = prefix.split('/');
        let first = parts.next().unwrap_or_default().to_owned();
        let mut out = vec![first.clone()];
        for p in parts {
            if p.len() < first.len() {
                out.push(format!("{}{p}", &first[..first.len() - p.len()]));
            } else {
                out.push(p.to_owned());
            }
        }
        out
    };
    let mut current: Option<Vec<String>> = None;
    let mut names: Vec<(String, Option<Vec<String>>)> = Vec::new();
    for &i in g {
        let d = t.text(&t.body[i], desc_col);
        if let Some(c) = re.captures(d.trim()) {
            current = Some(expand(&c[1]));
        }
        let n = t.text(&t.body[i], name_col);
        if !n.trim().is_empty() {
            // A prefix tags the first name at or below it; later lines are no variant's.
            names.push((n.trim().to_owned(), current.take()));
        }
    }
    if names.len() < 2 {
        return None;
    }
    let ours = names.iter().find(|(_, v)| {
        v.as_ref()
            .is_some_and(|v| v.iter().any(|x| mpn.starts_with(x.as_str())))
    });
    if let Some((n, _)) = ours {
        return Some(n.clone());
    }
    // Only other variants named: the untagged line is the common name.
    let untagged: Vec<&(String, Option<Vec<String>>)> = names.iter().filter(|(_, v)| v.is_none()).collect();
    match untagged.as_slice() {
        [(n, _)] if names.len() > 1 => Some(n.clone()),
        _ => None,
    }
}

fn table_score(t: &Table, l: &Layout, want: Option<&PackageName>, pin_count: Option<u32>) -> u32 {
    let mut s = 0;
    if l.matches_want {
        s += 4;
    }
    if let Some(w) = want
        && package_keys(&t.section).iter().any(|(_, _, k)| k.agrees(w))
    {
        s += 2;
    }
    // No package wanted: the table of a package with the part's pin count.
    if want.is_none()
        && let (Some(k), Some(n)) = (&l.package, pin_count)
        && k.leads() == n
    {
        s += 3;
    }
    // Timer inputs and boot tables have numbers and names too.
    let section = t.section.to_lowercase();
    if ["pin", "terminal", "引脚", "管脚"]
        .iter()
        .any(|w| section.contains(w))
    {
        s += 1;
    }
    if !l.split_name {
        s += 1;
    }
    s
}

/// Whether the rows number exactly the pins 1..=n (or 1..=n-1 when the last is the pad).
fn numbers_all(rows: &[PinRow], n: u32) -> bool {
    // A row without a number (a page footer's dash) is none of the package's pins.
    let (pad, rows): (Vec<&PinRow>, Vec<&PinRow>) = rows
        .iter()
        .filter(|r| !r.number.is_empty())
        .partition(|r| matches!(r.number.as_str(), "EP" | "EPAD" | "PAD" | "TAB"));
    let mut nums: Vec<u32> = rows.iter().filter_map(|r| r.number.parse().ok()).collect();
    nums.sort_unstable();
    nums.dedup();
    let k = nums.len() as u32;
    nums.len() == rows.len()
        && (k == n || k == n + 1 || k + 1 == n && (n > 4 || !pad.is_empty()))
        && nums.iter().copied().eq(1..=k)
}

/// The pad without a number of its own (`Cooling Tab | VS`) is the terminal the count leaves over, numbered
/// after the last lead as in the footprint.
fn pad_numbered(mut rows: Vec<PinRow>, n: Option<u32>) -> Vec<PinRow> {
    let pad = |r: &PinRow| matches!(r.number.as_str(), "EP" | "EPAD" | "PAD" | "TAB");
    let leads: std::collections::BTreeSet<u32> = rows.iter().filter_map(|r| r.number.parse().ok()).collect();
    if let Some(n) = n
        && leads.iter().copied().eq(1..n)
        && rows.iter().filter(|r| pad(r)).count() == 1
        && let Some(r) = rows.iter_mut().find(|r| pad(r))
    {
        r.number = n.to_string();
    }
    rows
}

/// Symbols of a rating table that look like supply pins.
const RATINGS: &[&str] = &[
    "VGS", "VDS", "ID", "IS", "PD", "TC", "TJ", "TA", "VCE", "VBE", "VCB", "IC", "IB", "SYMBOL", "UNIT",
    "VF", "IF", "VR", "IR", "TYP", "MAX", "MIN",
];

pub(crate) fn pins(doc: &PageText, hint: &Hint) -> Vec<PinRow> {
    let want = hint_key(doc, hint);
    let said = mentions(doc, &hint.mpn);
    let table = table_pins(doc, hint, want.as_ref(), &said);
    let shown = || {
        crate::package::package_values(doc, hint)
            .first()
            .and_then(|e| e.value.as_text().and_then(crate::package::key_of))
            .map(|k| k.leads())
    };
    let Some(n) = hint
        .pin_count
        .or_else(|| want.as_ref().map(|k| k.leads()))
        .or_else(shown)
    else {
        return if names_ok(&table) { table } else { Vec::new() };
    };
    let table_ok = names_ok(&table);
    if numbers_all(&table, n) && table_ok {
        return table;
    }
    if let Some(w) = &want
        && let Some(list) = crate::pinlist::captioned(doc, n, w)
    {
        return list;
    }
    if let Some(list) = crate::pinlist::stated(doc, &hint.mpn, n).filter(|l| names_ok(l)) {
        return list;
    }
    let beside = crate::terminals::module_box(doc, n)
        .or_else(|| {
            (2 * table.len() < n as usize)
                .then(|| crate::terminals::ball_map(doc, n))
                .flatten()
        })
        .or_else(|| {
            (n <= 9)
                .then(|| {
                    crate::terminals::perspective(doc, n)
                        .or_else(|| crate::terminals::flanking(doc))
                        .or_else(|| (n == 3).then(|| crate::terminals::lettered(doc)).flatten())
                })
                .flatten()
        });
    if let Some(rows) = beside {
        return rows;
    }
    // A table whose package columns hold drawings (`A 0 1 8 V CC` under `8-lead TSSOP`) reads as
    // garbage: the drawings then decide, and the table only as the last resort.
    let base = zs_identity::base_mpn(&hint.mpn).to_uppercase();
    // The part number in the middle of a drawing is no pin, and three labels around a picture are pins only
    // if they are called like pins.
    let fits = |rows: &Vec<PinRow>| {
        let part = |r: &PinRow| base.len() >= 5 && r.name.to_uppercase().starts_with(&base[..5]);
        let known = |r: &PinRow| {
            let name = r.name.trim_matches(|c: char| !c.is_alphanumeric());
            name.chars().count() >= 2 && crate::pinlist::pin_like(name) && !RATINGS.contains(&name)
                || ["G", "D", "S", "B", "C", "E", "A", "K", "g", "d", "s"].contains(&name)
        };
        !rows.iter().any(part) && (n > 3 || rows.iter().all(known)) && names_ok(rows) && counts_ok(rows, n)
    };
    let drawn = crate::terminals::dual(doc, &hint.mpn, n, want.as_ref(), &said.own)
        .filter(fits)
        .or_else(|| {
            crate::drawing::pins(doc, n, want.as_ref())
                .map(found_rows)
                .filter(fits)
        })
        .or_else(|| {
            (table.is_empty() || !table_ok)
                .then(|| crate::drawing::unnumbered(doc, n, want.as_ref()))
                .flatten()
                .map(found_rows)
                .filter(fits)
        });
    if table_ok
        && let Some(d) = &drawn
        && let Some(rows) = reconciled(&table, d, n)
    {
        return rows;
    }
    let list = drawn.is_none().then(|| crate::pinlist::listed(doc, n)).flatten();
    let found = [drawn.or(list).unwrap_or_default(), table]
        .into_iter()
        .find(|out| !out.is_empty() && names_ok(out) && counts_ok(out, n));
    // A power transistor has more leads than terminals (`S S S G D D D D`), and a library counts the
    // terminals.
    found
        .or_else(|| {
            (n < 8)
                .then(|| {
                    crate::drawing::pins(doc, 8, None)
                        .map(found_rows)
                        .or_else(|| crate::pinlist::leads(doc, n))
                })
                .flatten()
                .filter(|rows| transistor(rows))
        })
        .unwrap_or_default()
}

/// The words of a table's header, whichever columns they fell into.
fn header_words(t: &Table) -> Vec<String> {
    let mut ws: Vec<String> = t
        .labels()
        .iter()
        .flat_map(|l| l.split_whitespace())
        .map(str::to_owned)
        .collect();
    ws.sort();
    ws
}

/// Whether every pin is a transistor's gate, drain or source, or a bipolar's terminal.
fn transistor(rows: &[PinRow]) -> bool {
    rows.iter().all(|r| {
        let n = r.name.to_lowercase();
        let n = n.trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace());
        matches!(
            n,
            "g" | "d"
                | "s"
                | "gate"
                | "drain"
                | "source"
                | "kelvin source"
                | "source sense"
                | "driver source"
        )
    })
}

fn found_rows(f: crate::drawing::Found) -> Vec<PinRow> {
    let inferred = f.inferred.clone();
    f.pins
        .into_iter()
        .map(|(number, name)| PinRow {
            pin_type: pin_type(&name, ""),
            description: if inferred.contains(&number) {
                "number inferred from its position in the package outline".into()
            } else {
                String::new()
            },
            number: number.to_string(),
            name,
            page: f.page,
            bbox: Some(f.bbox),
        })
        .collect()
}

/// Pins from the drawings of the OCR pages; the pin count from the hint or the text's package.
pub(crate) fn drawn_pins(doc: &PageText, hint: &Hint) -> Vec<PinRow> {
    let want = hint_key(doc, hint);
    let shown = || {
        crate::package::package_values(doc, hint)
            .first()
            .and_then(|e| e.value.as_text().and_then(crate::package::key_of))
            .map(|k| k.leads())
    };
    let Some(n) = hint
        .pin_count
        .or_else(|| want.as_ref().map(|k| k.leads()))
        .or_else(shown)
    else {
        return Vec::new();
    };
    for ocr in crate::ocr::passes(doc) {
        let fit =
            |f: crate::drawing::Found| Some(found_rows(f)).filter(|out| names_ok(out) && counts_ok(out, n));
        let out = crate::drawing::pins(&ocr, n, want.as_ref())
            .and_then(fit)
            .or_else(|| crate::drawing::unnumbered(&ocr, n, want.as_ref()).and_then(fit))
            .or_else(|| crate::drawing::schematic(&ocr, n).and_then(fit))
            .or_else(|| crate::drawing::dual_row(&ocr, n, want.as_ref()).and_then(fit));
        if let Some(out) = out {
            return out;
        }
    }
    Vec::new()
}

/// Whether the names are pin names: not type codes or logic families (`I`, `I/O`, `PWR`, `CMOS` read
/// from a type column or a feature line), not section titles, not prose (`This drawing`, `or
/// disclosed`: a drawing's title block), not ranges standing for several pins (`Q0----Q7`, `A0 - A2`).
fn names_ok(rows: &[PinRow]) -> bool {
    const NOT_NAMES: &[&str] = &[
        "I",
        "O",
        "I/O",
        "IO",
        "P",
        "S",
        "—",
        "-",
        "PWR",
        "POWER",
        "SUPPLY",
        "CMOS",
        "TTL",
        "LVTTL",
        "DESCRIPTION",
        "APPLICATIONS",
        "FEATURES",
        "PINNING INFORMATION",
        "CONTENTS",
        "ORDERING INFORMATION",
        "TYPICAL",
        "RESISTANCE",
        "SPECIFICATIONS",
    ];
    static VALUE: OnceLock<Regex> = OnceLock::new();
    let value = VALUE.get_or_init(|| {
        Regex::new(r"^\d+(?:\.\d+)?\s?(?:[kMG]?Hz|[mµk]?[VA]|[munp]s|[kM]?[ΩB]|%)$").expect("valid regex")
    });
    const PROSE: &[&str] = &[
        "this", "that", "the", "and", "of", "with", "for", "is", "are", "be", "by",
    ];
    // `S` is a type code in a table and the source beside a drain.
    let switch = rows.iter().any(|r| r.name.trim() == "D");
    let odd = rows
        .iter()
        .filter(|r| {
            let n = r.name.trim().to_uppercase();
            NOT_NAMES.contains(&n.as_str()) && !(switch && n == "S")
        })
        .count();
    let bad = |r: &PinRow| {
        let n = &r.name;
        // `Timer0_A,`: a line of a description that goes on.
        if n.len() > 1 && n.ends_with(',') && !n.contains(' ') {
            return true;
        }
        // `SOIC`, `TO-220`: the columns of a package table.
        if [
            "SOIC", "TSSOP", "SSOP", "MSOP", "PDIP", "SOP", "QFN", "VQFN", "WSON",
        ]
        .contains(&n.as_str())
            || !package_keys(n).is_empty()
        {
            return true;
        }
        n.contains("--")
            || n.contains(" - ")
            || n.split_whitespace().count() >= 2
                && n.split(|c: char| !c.is_alphanumeric())
                    .any(|w| PROSE.contains(&w.to_lowercase().as_str()))
            // `1. DIMENSIONING AND TOLERANCING PER …`: the notes of an outline drawing.
            || ["DIMENSION", "TOLERANC", "CONTROLLING", "CONFORMS", "COMFORMS"]
                .iter()
                .any(|w| n.to_uppercase().contains(w))
            || n.split_whitespace().any(|w| {
                ["CMOS", "TTL", "LVTTL", "SPECIFICATIONS"].contains(&w.to_uppercase().as_str())
            })
    };
    // The first words of descriptions (`oscillator`, `connects`), and values with their unit.
    let prose = rows
        .iter()
        .filter(|r| {
            let n = r.name.trim();
            n.chars().filter(|c| c.is_lowercase()).count() >= 4
                && !n.contains(|c: char| c.is_uppercase() || c.is_ascii_digit())
                && !crate::pinlist::pin_like(n)
                || value.is_match(n)
        })
        .count();
    // No part has an anode or a cathode beside an emitter or a drain under one letter each: such letters are
    // the dimensions of an outline drawing.
    let letter = |set: &[&str]| rows.iter().any(|r| set.contains(&r.name.trim()));
    if rows.len() == 3 && letter(&["A", "K"]) && letter(&["B", "E", "D", "S"]) {
        return false;
    }
    4 * prose <= rows.len()
        && 2 * odd < rows.len().max(1)
        && 10 * rows.iter().filter(|r| bad(r)).count() <= rows.len()
}

/// Whether numbered rows can be the pins of an `n`-terminal package: none beyond `n` (+1 for a pad),
/// with at most a quarter missing from eight pins on, one from four, none below (ball and letter
/// numbers are not counted). A section list (`1 Description`, `2 Applications`) or half a table is no
/// pin table.
fn counts_ok(rows: &[PinRow], n: u32) -> bool {
    let mut nums: Vec<u32> = rows.iter().filter_map(|r| r.number.parse().ok()).collect();
    if 2 * nums.len() < rows.len() {
        return true;
    }
    nums.sort_unstable();
    nums.dedup();
    let k = nums.len() as u32;
    let missing = match n {
        // A discrete's unused middle pin may go unnamed (`C 1`, `A 3`), as in the drawings.
        3 => 1,
        0..=2 => 0,
        4..=7 => 1,
        _ => n / 4,
    };
    if n == 3 && k == 2 && nums != [1, 3] {
        return false;
    }
    nums.last().is_some_and(|&m| m <= n + 1) && k + missing >= n
}

/// The document with each index joined to its letter (`V` `CC`), row by row: set lower, an index can fall
/// into the next row and leave a pin called `V`.
fn indexed(doc: &PageText) -> PageText {
    PageText {
        pages: doc
            .pages
            .iter()
            .map(|p| crate::Page {
                lines: crate::drawing::subscripts_joined(&layout::rows(p))
                    .into_iter()
                    .filter_map(|r| {
                        Some(crate::Line {
                            text: r.text(),
                            bbox: r.bbox()?,
                            words: r.words,
                        })
                    })
                    .collect(),
                ..p.clone()
            })
            .collect(),
        ..doc.clone()
    }
}

/// The parts of a table that repeats its header on each page, in the columns of the part that separates
/// them best: a part without a row in some column runs it into its neighbour. Left and right pages are
/// offset.
fn aligned(tables: Vec<Table>) -> Vec<Table> {
    let headers: Vec<Vec<String>> = tables.iter().map(header_words).collect();
    (0..tables.len())
        .map(|i| {
            let mut t = tables[i].clone();
            let best = (0..tables.len())
                // Two halves of one page have columns of their own.
                .filter(|&j| headers[j] == headers[i] && (j == i || tables[j].page != tables[i].page))
                .max_by_key(|&j| (tables[j].columns.len(), std::cmp::Reverse(j)));
            if let Some(b) = best.map(|j| &tables[j])
                && b.columns.len() >= t.columns.len()
                && let (Some(x), Some(y)) = (t.columns.first(), b.columns.first())
            {
                let dx = x.x0 - y.x0;
                t.columns = b
                    .columns
                    .iter()
                    .map(|c| layout::Column {
                        x0: c.x0 + dx,
                        x1: c.x1 + dx,
                        label: c.label.clone(),
                    })
                    .collect();
            }
            t
        })
        .collect()
}

/// A table that lacks some pins and a drawing that names the others alike: the table with the drawing's
/// rows for what it lacks.
fn reconciled(table: &[PinRow], drawn: &[PinRow], n: u32) -> Option<Vec<PinRow>> {
    let letters = |s: &str| -> String {
        pin_role(s)
            .chars()
            .filter(|c| c.is_alphanumeric() || "+-".contains(*c))
            .collect()
    };
    let numbered: Vec<&PinRow> = table.iter().filter(|r| !r.number.is_empty()).collect();
    let mut both = 0;
    let mut alike = 0;
    for r in &numbered {
        if let Some(d) = drawn.iter().find(|d| d.number == r.number) {
            both += 1;
            let (a, b) = (letters(&r.name), letters(&d.name));
            alike += usize::from(!b.is_empty() && (a.contains(&b) || b.contains(&a)));
        }
    }
    if 4 * numbered.len() < 3 * n as usize || both < 3 || 5 * alike < 4 * both {
        return None;
    }
    let mut out: Vec<PinRow> = numbered.iter().map(|r| (*r).clone()).collect();
    out.extend(
        drawn
            .iter()
            .filter(|d| numbered.iter().all(|r| r.number != d.number))
            .cloned(),
    );
    out.sort_by_key(|r| r.number.parse::<u32>().unwrap_or(u32::MAX));
    Some(out)
}

/// A way the document's tables can be read, for [`facts`].
struct Reading {
    rows: Vec<PinRow>,
    /// The number column is tied to the part's package or name.
    named: bool,
    /// Number columns in the table.
    columns: usize,
}

fn readings(doc: &PageText, hint: &Hint, want: Option<&PackageName>, said: &Mentions) -> Vec<Reading> {
    let doc = &indexed(doc);
    let tables = aligned(layout::unfolded(layout::tables(doc, &kw, &header)));
    let laid: Vec<(&Table, Layout)> = tables
        .iter()
        .filter_map(|t| layout_of(t, want, hint, said).map(|l| (t, l)))
        .collect();
    let mut order: Vec<usize> = (0..laid.len()).collect();
    order.sort_by_key(|&i| {
        let score = table_score(laid[i].0, &laid[i].1, want, hint.pin_count);
        (std::cmp::Reverse(score), i)
    });
    order
        .into_iter()
        .take(12)
        .map(|i| {
            let (t, l) = &laid[i];
            let numbered = |c: usize| {
                let n = |r: &&Row| !pin_numbers(&t.text(r, c), &hint.mpn).is_empty();
                t.body.iter().filter(n).count()
            };
            let own = numbered(l.num);
            let columns = (0..t.columns.len())
                .filter(|&c| c != l.name && Some(c) != l.desc && Some(c) != l.kind)
                .filter(|&c| own > 0 && 2 * numbered(c) >= own)
                .count();
            Reading {
                rows: assembled(doc, &laid, i, hint, want),
                named: l.matches_want || designator_fit(&t.labels()[l.num], &hint.mpn) > 0,
                columns,
            }
        })
        .collect()
}

/// How much of two readings names the same pins alike, over the longer of them.
fn alike(a: &[PinRow], b: &[PinRow]) -> f32 {
    let letters = |s: &str| -> String {
        pin_role(s)
            .chars()
            .filter(|c| c.is_alphanumeric() || "+-".contains(*c))
            .collect()
    };
    let same = a
        .iter()
        .filter(|r| !r.number.is_empty())
        .filter(|r| {
            b.iter().any(|o| {
                let (x, y) = (letters(&r.name), letters(&o.name));
                o.number == r.number && !x.is_empty() && !y.is_empty() && (x.contains(&y) || y.contains(&x))
            })
        })
        .count();
    let most = a.len().max(b.len());
    if most == 0 { 0.0 } else { same as f32 / most as f32 }
}

/// What can be checked about a pin table: its own numbering and names, and whether the document's other
/// tables and drawings say the same ([`crate::confidence`]).
pub(crate) fn facts(doc: &PageText, hint: &Hint, rows: &[PinRow], ocr: bool) -> crate::confidence::Facts {
    let want = hint_key(doc, hint);
    let said = mentions(doc, &hint.mpn);
    let packages = crate::package::counted_packages(doc);
    let read = || {
        crate::package::package_values(doc, hint)
            .first()
            .and_then(|e| e.value.as_text().and_then(crate::package::key_of))
            .map(|k| k.leads())
    };
    let counted = hint.pin_count.or_else(|| want.as_ref().map(|k| k.leads()));
    let n = counted.or_else(read).unwrap_or(rows.len() as u32);
    let share = |ok: &dyn Fn(&PinRow) -> bool| {
        rows.iter().filter(|r| ok(r)).count() as f32 / rows.len().max(1) as f32
    };

    let tables = readings(doc, hint, want.as_ref(), &said);
    let own = tables.iter().find(|t| alike(&t.rows, rows) >= 0.9);
    // Without a count the package read from the sheet cut the table: a table that goes on past it is another
    // package's, or the package is wrong.
    let free = Hint {
        pin_count: None,
        package: None,
        ..hint.clone()
    };
    let cut = counted.is_none()
        && readings(doc, &free, None, &said)
            .iter()
            .filter(|t| names_ok(&t.rows))
            .any(|t| {
                let top = t.rows.iter().filter_map(|r| r.number.parse::<u32>().ok()).max();
                top.is_some_and(|top| top > n + 1 && top <= 200)
                    && alike(&t.rows, rows) * t.rows.len() as f32 >= 0.6 * rows.len() as f32
            });
    let drawings: Vec<Vec<PinRow>> = [
        crate::terminals::dual(doc, &hint.mpn, n, want.as_ref(), &said.own),
        crate::drawing::pins(doc, n, want.as_ref()).map(found_rows),
        crate::drawing::unnumbered(doc, n, want.as_ref()).map(found_rows),
        crate::terminals::perspective(doc, n),
        crate::pinlist::listed(doc, n),
        crate::pinlist::stated(doc, &hint.mpn, n),
    ]
    .into_iter()
    .flatten()
    .filter(|d| names_ok(d))
    .collect();
    let drawn = drawings.iter().any(|d| alike(d, rows) >= 0.8);
    // Another complete reading for this count that names the pins differently.
    let rival = tables
        .iter()
        .map(|t| &t.rows)
        .chain(&drawings)
        .any(|o| numbers_all(o, n) && names_ok(o) && alike(o, rows) < 0.8);

    let supply = |r: &PinRow| {
        matches!(
            r.pin_type,
            Some(PinType::PowerIn | PinType::PowerOut | PinType::NoConnect)
        )
    };
    let terminal = |r: &PinRow| {
        let t = r.name.trim().trim_end_matches(|c: char| c.is_ascii_digit());
        [
            "G",
            "D",
            "S",
            "B",
            "C",
            "E",
            "A",
            "K",
            "GATE",
            "DRAIN",
            "SOURCE",
            "BASE",
            "COLLECTOR",
            "EMITTER",
            "ANODE",
            "CATHODE",
        ]
        .contains(&t.to_uppercase().as_str())
    };

    let is = |b: bool| f32::from(u8::from(b));
    [
        ("complete", is(numbers_all(rows, n))),
        ("counted", is(counted.is_some())),
        (
            "siblings",
            is(packages.iter().filter(|k| k.leads() == n).count() > 1),
        ),
        ("drawing", is(drawn)),
        ("both", is(own.is_some() && drawn)),
        ("rival", is(rival)),
        ("cut", is(cut)),
        ("columns", is(own.is_some_and(|t| t.columns > 1 && !t.named))),
        ("names", share(&|r| crate::pinlist::pin_like(&r.name))),
        ("wordy", share(&|r| r.name.split_whitespace().count() > 1)),
        ("terminals", is(rows.iter().all(terminal))),
        ("supply", is(rows.iter().any(supply) || rows.iter().all(terminal))),
        ("ocr", is(ocr)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn table_pins(doc: &PageText, hint: &Hint, want: Option<&PackageName>, said: &Mentions) -> Vec<PinRow> {
    let doc = &indexed(doc);
    let tables = aligned(layout::unfolded(layout::tables(doc, &kw, &header)));
    let want = want.cloned();
    let laid: Vec<(&Table, Layout)> = tables
        .iter()
        .filter_map(|t| layout_of(t, want.as_ref(), hint, said).map(|l| (t, l)))
        .collect();
    let score = |i: usize| table_score(laid[i].0, &laid[i].1, want.as_ref(), hint.pin_count);
    let mut order: Vec<usize> = (0..laid.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(score(i)), i));
    let Some(&best) = order.first() else {
        return Vec::new();
    };
    // A family's datasheet has a table for each member, all alike but for their pins: the one that
    // numbers the part's package.
    if let Some(n) = hint.pin_count {
        for &i in order.iter().take(12) {
            let rows = assembled(doc, &laid, i, hint, want.as_ref());
            if numbers_all(&rows, n) && names_ok(&rows) {
                return rows;
            }
        }
    }
    assembled(doc, &laid, best, hint, want.as_ref())
}

/// The pins of the table `best` with what belongs to it on the following pages.
fn assembled(
    doc: &PageText,
    laid: &[(&Table, Layout)],
    best: usize,
    hint: &Hint,
    want: Option<&PackageName>,
) -> Vec<PinRow> {
    let mut rows = read(laid[best].0, &laid[best].1, hint);
    // A long table continues on the next page under the same header.
    let mut last_page = laid[best].0.page;
    for (t, l) in &laid[best + 1..] {
        let same_header = header_words(t) == header_words(laid[best].0);
        // Pins split over tables by function (GPIO, QSPI, supply): the same number and name columns.
        let key = |t: &Table, l: &Layout| {
            let w = |i: usize| {
                t.labels().get(i).map(|s| {
                    let mut ws: Vec<String> = words(s)
                        .into_iter()
                        .filter(|w| w.len() > 1 && w != "pin" && w != "pins")
                        .collect();
                    ws.sort();
                    ws
                })
            };
            (w(l.num), w(l.name))
        };
        let same_section = l.package.is_none() && laid[best].1.package.is_none() && {
            // A group's title over the header (`GPIO pins` above `Name`) falls into its cell.
            let (a, b) = (key(t, l), key(laid[best].0, &laid[best].1));
            let same = |a: &Option<Vec<String>>, b: &Option<Vec<String>>| match (a, b) {
                (Some(a), Some(b)) => {
                    // `Number(s)` is `Number`.
                    let stem = |w: &String| w.chars().take(4).collect::<String>();
                    a == b || a.iter().any(|x| b.iter().any(|y| stem(x) == stem(y)))
                }
                _ => a == b,
            };
            // The balls of another package are another table.
            let ball = |x: &Option<Vec<String>>| x.iter().flatten().any(|w| w.starts_with("ball"));
            ball(&a.0) == ball(&b.0) && same(&a.0, &b.0) && same(&a.1, &b.1)
        };
        if (t.page == last_page || t.page == last_page + 1) && (same_header || same_section) {
            let more = read(t, l, hint);
            // The numbers start again: the table of the next member of the family.
            let known = |r: &&PinRow| {
                !r.number.is_empty() && rows.iter().any(|o| o.number == r.number && o.name != r.name)
            };
            if more.len() >= 3 && 2 * more.iter().filter(known).count() > more.len() {
                break;
            }
            rows.extend(more);
            last_page = t.page;
        }
    }
    // Cut by the page break without its header repeated: the top rows of the next page, read in the
    // same columns.
    if last_page == laid[best].0.page
        && let Some(cont) = continuation(doc, laid[best].0)
    {
        rows.extend(read(&cont, &laid[best].1, hint));
    }

    let mut out: Vec<PinRow> = Vec::new();
    let mut unnumbered: Vec<PinRow> = Vec::new();
    for r in rows {
        if r.number.is_empty() {
            unnumbered.push(r);
        } else if !out.iter().any(|o| o.number == r.number) {
            out.push(r);
        }
    }
    // Beside plain numbers `R1` and `R2` are the parts of a circuit below the table, not balls: a grid
    // that has a row R has a row A.
    let plain = |r: &PinRow| r.number.parse::<u32>().is_ok();
    let count = out.iter().filter(|r| plain(r)).count();
    let part = |r: &PinRow| {
        r.number
            .strip_prefix(['R', 'C'])
            .is_some_and(|k| k.parse::<u32>().is_ok())
    };
    let circuit = out
        .iter()
        .all(|r| plain(r) || part(r) || matches!(r.number.as_str(), "EP" | "EPAD" | "PAD" | "TAB"));
    if count >= 3 && 2 * count > out.len() && circuit {
        out.retain(|r| plain(r) || matches!(r.number.as_str(), "EP" | "EPAD" | "PAD" | "TAB"));
    }
    let expected = hint
        .pin_count
        .or_else(|| laid[best].1.package.as_ref().map(|k| k.leads()))
        .or_else(|| want.map(|k| k.leads()));
    if let Some(n) = expected {
        out.retain(|r| r.number.parse::<u32>().map_or(true, |x| x <= n + 1));
    }
    let nc: Vec<&PinRow> = unnumbered
        .iter()
        .filter(|r| r.pin_type == Some(PinType::NoConnect))
        .collect();
    if let (Some(n), [row]) = (expected, nc.as_slice()) {
        let used: Vec<u32> = out.iter().filter_map(|r| r.number.parse().ok()).collect();
        // One row for the free numbers of a table that has the others, not for a page of a longer one.
        if used.len() == out.len() && 2 * used.len() > n as usize && used.iter().all(|u| (1..=n).contains(u))
        {
            for missing in (1..=n).filter(|m| !used.contains(m)) {
                out.push(PinRow {
                    number: missing.to_string(),
                    ..(*row).clone()
                });
            }
        }
    }
    if out.iter().all(|r| r.number.parse::<u32>().is_ok()) {
        out.sort_by_key(|r| r.number.parse::<u32>().unwrap_or(u32::MAX));
    }
    out
}

/// The rows a table runs on with at the top of the next page, when it ends near the bottom of its own:
/// below the running header, up to a note, a section title or a wide gap.
fn continuation(doc: &PageText, t: &Table) -> Option<Table> {
    let here = doc.pages.iter().find(|p| p.number == t.page)?;
    let last = t.body.last()?.center();
    if last < 0.8 * here.height {
        return None;
    }
    let next = doc.pages.iter().find(|p| p.number == t.page + 1)?;
    let (x0, x1) = (t.columns.first()?.x0 - 20.0, t.columns.last()?.x1 + 20.0);
    let mut body: Vec<Row> = Vec::new();
    for r in layout::rows(next) {
        if r.center() < 0.08 * next.height {
            continue;
        }
        let text = r.text();
        let gap = body.last().map_or(0.0, |b| r.center() - b.center());
        let inside = r.words.iter().all(|w| w.bbox[0] >= x0 && w.bbox[2] <= x1);
        if gap > 40.0
            || !inside
            || text.trim_start().to_lowercase().starts_with("note")
            || layout::section_title(&r).is_some()
        {
            break;
        }
        body.push(r);
    }
    (!body.is_empty()).then(|| Table {
        page: next.number,
        section: t.section.clone(),
        columns: t.columns.clone(),
        body,
    })
}
