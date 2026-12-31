//! A package is an outline: the geometry a land pattern follows from, and how its lands are numbered. The
//! known ones and the names that mean them are data (`data/packages/outlines.toml`); [`crate::name`] reads
//! names, `zs_check::outline_of_footprint` reads pads, and both end here.

use crate::name::{PackageName, Stated};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;
use zs_model::Key;

/// Namespace of a package identity's key; the value is [`Outline::form`].
pub const OUTLINE: &str = "outline";
/// Namespace of the names that lead to a package identity ([`Outline::names`]).
pub const PACKAGE_NAME: &str = "package";

/// How the terminals are arranged. A family is a drawing, not a trade name: SOIC, SSOP, TSSOP and MSOP are
/// all [`Family::So`] and differ in body and pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Family {
    /// Two end caps.
    Chip,
    /// Electrodes under a ceramic body, two at the ends or four in the corners.
    Crystal,
    /// Two flat or gull-wing leads on the short sides (SOD).
    Sod,
    /// Two leads bent under a moulded body (DO-214).
    MoldedDiode,
    /// Gull-wing leads on three positions per side, some left out (SOT-23, SC-70).
    Sot,
    /// The same with flat leads (SOT-5x3, SOT-723).
    SotFlat,
    /// Leads on one side, one wide lead across (SOT-223).
    SotTab,
    /// The middle lead runs under the body into a tab (SOT-89).
    #[serde(rename = "sot-89")]
    Sot89,
    /// Leads on one side, the die pad as the tab across (DPAK, D2PAK).
    PowerTab,
    /// Two rows of gull-wing leads.
    So,
    /// Two rows of pads under the body.
    Son,
    /// Pads under the body on four sides.
    Qfn,
    /// Gull-wing leads on four sides.
    Qfp,
}

impl Family {
    pub const ALL: [Family; 13] = [
        Family::Chip,
        Family::Crystal,
        Family::Sod,
        Family::MoldedDiode,
        Family::Sot,
        Family::SotFlat,
        Family::SotTab,
        Family::Sot89,
        Family::PowerTab,
        Family::So,
        Family::Son,
        Family::Qfn,
        Family::Qfp,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Family::Chip => "chip",
            Family::Crystal => "crystal",
            Family::Sod => "sod",
            Family::MoldedDiode => "molded-diode",
            Family::Sot => "sot",
            Family::SotFlat => "sot-flat",
            Family::SotTab => "sot-tab",
            Family::Sot89 => "sot-89",
            Family::PowerTab => "power-tab",
            Family::So => "so",
            Family::Son => "son",
            Family::Qfn => "qfn",
            Family::Qfp => "qfp",
        }
    }

    /// Whether leads reach past the body, so that the lead span is a dimension of its own.
    pub fn leaded(self) -> bool {
        !matches!(self, Family::Chip | Family::Crystal | Family::Son | Family::Qfn)
    }

    /// Families sold in many bodies per terminal count; their names always carry the body.
    fn body_in_name(self) -> bool {
        matches!(self, Family::Crystal | Family::Son | Family::Qfn | Family::Qfp)
    }
}

/// Which land carries which terminal number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Numbering {
    /// From pin 1 counter-clockwise seen from the top; an exposed pad is last.
    CounterClockwise,
    /// Along one row; two terminals without polarity.
    Row,
    /// The leads in a row, the tab with this number (its own, or that of the lead it is tied to).
    TabIs(u32),
    /// Two terminals of which this one is the cathode.
    Polarized { cathode: u32 },
}

impl fmt::Display for Numbering {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Numbering::CounterClockwise => f.write_str("ccw"),
            Numbering::Row => f.write_str("row"),
            Numbering::TabIs(n) => write!(f, "tab{n}"),
            Numbering::Polarized { cathode } => write!(f, "cathode{cathode}"),
        }
    }
}

impl From<Numbering> for String {
    fn from(n: Numbering) -> String {
        n.to_string()
    }
}

impl TryFrom<String> for Numbering {
    type Error = String;
    fn try_from(s: String) -> Result<Numbering, String> {
        let number = |p: &str| s.strip_prefix(p).and_then(|n| n.parse().ok());
        match s.as_str() {
            "ccw" => Ok(Numbering::CounterClockwise),
            "row" => Ok(Numbering::Row),
            _ => number("tab")
                .map(Numbering::TabIs)
                .or_else(|| number("cathode").map(|cathode| Numbering::Polarized { cathode }))
                .ok_or_else(|| format!("unknown numbering {s}")),
        }
    }
}

/// A package outline. Two outlines are equal when their [`Outline::form`] is: dimensions count rounded, and
/// of the exposed pad only its presence, since makers put pads of different sizes under one outline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Outline {
    pub family: Family,
    /// Lands: leads plus a tab, without an exposed pad.
    pub terminals: u32,
    /// Millimetres across the lead rows (between two end terminals), then along them.
    pub body: (f64, f64),
    /// Millimetres between neighbouring leads; `None` for two terminals and corner electrodes.
    pub pitch: Option<f64>,
    /// Millimetres from lead tip to lead tip across the body; the body itself for no-lead packages.
    pub lead_span: f64,
    /// Nominal size in the axes of `body`.
    pub exposed_pad: Option<(f64, f64)>,
    pub numbering: Numbering,
}

type Rounded = (Family, u32, i64, i64, i64, i64, bool, Numbering);

/// Trailing zeros dropped: `0.5`, `3`, `0.635`.
pub(crate) fn trim(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Steps of 0.05 mm for bodies and spans, 0.005 mm for pitches.
fn steps(v: f64, step: f64) -> i64 {
    (v / step).round() as i64
}

const COARSE: f64 = 0.05;
const FINE: f64 = 0.005;

impl Outline {
    fn rounded(&self) -> Rounded {
        (
            self.family,
            self.terminals,
            steps(self.body.0, COARSE),
            steps(self.body.1, COARSE),
            steps(self.pitch.unwrap_or(0.0), FINE),
            steps(self.lead_span, COARSE),
            self.exposed_pad.is_some(),
            self.numbering,
        )
    }

    /// The canonical form, the value of the identity key: `so-8_3.9x4.9_p1.27_s6_ccw`.
    pub fn form(&self) -> String {
        let r = |v: f64, step: f64| trim(steps(v, step) as f64 * step);
        let mut s = format!("{}-{}", self.family.code(), self.terminals);
        if self.exposed_pad.is_some() {
            s.push_str("ep");
        }
        s.push_str(&format!("_{}x{}", r(self.body.0, COARSE), r(self.body.1, COARSE)));
        if let Some(p) = self.pitch {
            s.push_str(&format!("_p{}", r(p, FINE)));
        }
        s.push_str(&format!("_s{}_{}", r(self.lead_span, COARSE), self.numbering));
        s
    }

    /// The identity key, `outline:<form>`.
    pub fn key(&self) -> Key {
        Key::new(OUTLINE, self.form())
    }

    /// The outline key and the names that lead to this outline and to no other.
    pub fn keys(&self) -> Vec<Key> {
        std::iter::once(self.key())
            .chain(self.names().into_iter().map(|n| Key::new(PACKAGE_NAME, n)))
            .collect()
    }

    /// Read a [`Outline::form`], with or without the `outline:` in front. The exposed pad gets its known or
    /// a nominal size.
    pub fn from_form(s: &str) -> Option<Outline> {
        let s = s.strip_prefix("outline:").unwrap_or(s);
        let mut parts = s.split('_');
        let head = parts.next()?;
        let (code, count) = head.rsplit_once('-')?;
        let family = Family::ALL.into_iter().find(|f| f.code() == code)?;
        let (count, ep) = match count.strip_suffix("ep") {
            Some(c) => (c, true),
            None => (count, false),
        };
        let (x, y) = parts.next()?.split_once('x')?;
        let body = (x.parse().ok()?, y.parse().ok()?);
        let mut next = parts.next()?;
        let mut pitch = None;
        if let Some(p) = next.strip_prefix('p') {
            pitch = Some(p.parse().ok()?);
            next = parts.next()?;
        }
        let lead_span = next.strip_prefix('s')?.parse().ok()?;
        let numbering = Numbering::try_from(parts.next()?.to_owned()).ok()?;
        if parts.next().is_some() {
            return None;
        }
        let o = Outline {
            family,
            terminals: count.parse().ok()?,
            body,
            pitch,
            lead_span,
            exposed_pad: ep.then(|| nominal_pad(body)),
            numbering,
        };
        Some(o.known().map_or(o, |k| k.outline.clone()))
    }

    /// An outline from a body, with the lead span its family implies: the body for no-lead packages, the
    /// body plus 2 mm for quad flat ones, the span of the known outlines of the same body width for two rows.
    pub fn from_body(
        family: Family,
        terminals: u32,
        body: (f64, f64),
        pitch: Option<f64>,
        exposed_pad: Option<(f64, f64)>,
    ) -> Option<Outline> {
        body_outline(known(), family, terminals, body, pitch, exposed_pad)
    }

    fn known(&self) -> Option<&'static Known> {
        find(known(), self)
    }

    /// The standard that draws this outline, if it is a known one.
    pub fn standard(&self) -> Option<&'static str> {
        self.known()?.standard.as_deref()
    }

    /// The same drawing, whatever the numbering.
    pub fn same_geometry(&self, other: &Outline) -> bool {
        let mut o = other.clone();
        o.numbering = self.numbering;
        *self == o
    }

    /// Distinct terminal numbers, an exposed pad included: a tab tied to a lead shares its number.
    pub fn pins(&self) -> u32 {
        let tab_shared = match (self.family, self.numbering) {
            (Family::SotTab, Numbering::TabIs(n)) => n < self.terminals,
            // Without the middle lead the tab fills its number.
            (Family::PowerTab, Numbering::TabIs(n)) => self.terminals > 3 && n < self.terminals,
            _ => false,
        };
        self.terminals - u32::from(tab_shared) + u32::from(self.exposed_pad.is_some())
    }

    /// A readable name. That of a known outline resolves back to it.
    pub fn label(&self) -> String {
        if let Some(k) = self.known() {
            return k.label.clone();
        }
        match (self.family, self.numbering) {
            (Family::PowerTab | Family::SotTab, Numbering::TabIs(n)) => {
                format!("{}-{}_TabPin{n}", self.word(), self.terminals - 1)
            }
            _ => self.long_name(self.word(), self.terminals, true, true),
        }
    }

    /// The label and, where another name's default is this outline, that name too.
    pub fn names(&self) -> Vec<String> {
        let mut out = vec![self.label()];
        if let Some(k) = self.known() {
            for n in &k.names {
                if !out.contains(n) {
                    out.push(n.clone());
                }
            }
        }
        out
    }

    fn word(&self) -> &'static str {
        match self.family {
            Family::Chip => "chip",
            Family::Crystal => "XTAL",
            Family::Sod => "SOD",
            Family::MoldedDiode => "SM",
            Family::Sot | Family::SotFlat => "SOT",
            Family::SotTab => "SOT-223",
            Family::Sot89 => "SOT-89",
            Family::PowerTab if self.lead_span < 12.0 => "TO-252",
            Family::PowerTab => "TO-263",
            Family::Son => "DFN",
            Family::Qfn => "QFN",
            Family::Qfp => "LQFP",
            Family::So if self.pitch.is_some_and(|p| p >= 1.0) => "SOIC",
            Family::So if [4.4, 6.1, 8.0].iter().any(|w| (self.body.0 - w).abs() < 0.1) => "TSSOP",
            Family::So => "SSOP",
        }
    }

    fn long_name(&self, word: &str, count: u32, body: bool, pitch: bool) -> String {
        let mut s = format!("{word}-{count}");
        if self.exposed_pad.is_some() && !word.starts_with("HTSSOP") {
            s.push_str("-1EP");
        }
        if body {
            s.push_str(&format!("_{}x{}mm", trim(self.body.0), trim(self.body.1)));
        }
        if pitch && let Some(p) = self.pitch {
            s.push_str(&format!("_P{}mm", trim(p)));
        }
        s
    }
}

impl PartialEq for Outline {
    fn eq(&self, other: &Outline) -> bool {
        self.rounded() == other.rounded()
    }
}

impl Eq for Outline {}

impl Hash for Outline {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.rounded().hash(h);
    }
}

impl fmt::Display for Outline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// 60 % of the body, the usual share, for a pad whose size nothing states.
pub(crate) fn nominal_pad(body: (f64, f64)) -> (f64, f64) {
    let r = |v: f64| (v * 0.6 / COARSE).round() * COARSE;
    (r(body.0), r(body.1))
}

/// What a package name means.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    Unique(Outline),
    /// The name means several outlines and nothing stated decides: the usual one, and why.
    Default {
        chosen: Outline,
        others: Vec<Outline>,
        why: String,
    },
    /// The name means outlines with different bodies and nothing stated decides. No body is usual enough
    /// for a no-lead package to assume one.
    Open {
        candidates: Vec<Outline>,
        why: String,
    },
    Unknown,
}

impl Resolved {
    pub fn chosen(&self) -> Option<&Outline> {
        match self {
            Resolved::Unique(o) | Resolved::Default { chosen: o, .. } => Some(o),
            Resolved::Open { .. } | Resolved::Unknown => None,
        }
    }

    /// Every outline the name can mean, the usual one first.
    pub fn candidates(&self) -> impl Iterator<Item = &Outline> {
        let more: &[Outline] = match self {
            Resolved::Default { others, .. } => others,
            Resolved::Open { candidates, .. } => candidates,
            _ => &[],
        };
        self.chosen().into_iter().chain(more)
    }

    pub fn is_unique(&self) -> bool {
        matches!(self, Resolved::Unique(_))
    }

    /// Whether the name can mean this outline.
    pub fn admits(&self, o: &Outline) -> bool {
        self.candidates().any(|c| c == o)
    }

    /// Whether both names can mean one outline.
    pub fn compatible(&self, other: &Resolved) -> bool {
        self.candidates().any(|o| other.admits(o))
    }

    /// Why the outline is an assumption or left open, naming the alternatives; `None` when it is settled.
    pub fn assumed(&self) -> Option<String> {
        let (others, why) = match self {
            Resolved::Default { others, why, .. } => (others, why),
            Resolved::Open { candidates, why } => (candidates, why),
            _ => return None,
        };
        let mut s = why.clone();
        for (i, o) in others.iter().take(4).enumerate() {
            s.push_str(if i == 0 { "; could be " } else { ", " });
            s.push_str(&o.label());
        }
        if others.len() > 4 {
            s.push_str(&format!(" and {} more", others.len() - 4));
        }
        Some(s)
    }
}

// --- The data ----------------------------------------------------------------------------------------

pub(crate) struct Known {
    pub outline: Outline,
    pub label: String,
    /// Plain names whose default is this outline.
    names: Vec<String>,
    standard: Option<String>,
    group: String,
    word: Option<String>,
    /// The number names carry after the word.
    pub count: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    outline: Vec<Group>,
    alias: Vec<Alias>,
    synonym: Vec<Synonym>,
    #[serde(default)]
    word: Vec<Word>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: String,
    family: Family,
    word: Option<String>,
    standard: Option<String>,
    numbering: Option<Numbering>,
    pitch: Option<f64>,
    lead_span: Option<f64>,
    /// Documentation, and checked by a test: every stated number says where it is from.
    #[cfg_attr(not(test), allow(dead_code))]
    source: std::collections::BTreeMap<String, String>,
    members: Vec<Member>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    n: u32,
    count: Option<u32>,
    label: Option<String>,
    standard: Option<String>,
    body: (f64, f64),
    pitch: Option<f64>,
    lead_span: Option<f64>,
    ep: Option<(f64, f64)>,
    numbering: Option<Numbering>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Alias {
    word: String,
    /// The count a name without one means.
    count: Option<u32>,
    /// The entry holds from this count on.
    #[serde(default)]
    from: u32,
    outlines: Vec<String>,
    #[serde(default)]
    stated: Vec<String>,
    why: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Synonym {
    names: Vec<String>,
    pub word: String,
    pub count: Option<u32>,
    pub ep: Option<bool>,
    pub across: Option<f64>,
    pub lead_span: Option<f64>,
}

/// A family names use without an outline to resolve to.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Word {
    pub family: String,
    names: Vec<String>,
    pub count: Option<u32>,
}

pub(crate) struct Table {
    known: Vec<Known>,
    alias: Vec<Alias>,
    synonym: Vec<Synonym>,
    word: Vec<Word>,
}

const DATA: &str = include_str!("../../../../parts/data/packages/outlines.toml");

fn load(text: &str) -> Result<Table, String> {
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut known = Vec::new();
    for g in &file.outline {
        for m in &g.members {
            let at = || format!("{} n={}", g.id, m.n);
            let numbering = m
                .numbering
                .or(g.numbering)
                .ok_or_else(|| format!("{}: no numbering", at()))?;
            let lead_span = match (m.lead_span.or(g.lead_span), g.family) {
                (Some(s), _) => s,
                (None, Family::Qfp) => m.body.0 + 2.0,
                (None, f) if !f.leaded() => m.body.0,
                _ => return Err(format!("{}: no lead span", at())),
            };
            known.push(Known {
                outline: Outline {
                    family: g.family,
                    terminals: m.n,
                    body: m.body,
                    pitch: m.pitch.or(g.pitch),
                    lead_span,
                    exposed_pad: m.ep,
                    numbering,
                },
                label: m.label.clone().unwrap_or_default(),
                names: vec![],
                standard: m.standard.clone().or_else(|| g.standard.clone()),
                group: g.id.clone(),
                word: g.word.clone(),
                count: m.count.unwrap_or(m.n),
            });
        }
    }
    let mut t = Table {
        known,
        alias: file.alias,
        synonym: file.synonym,
        word: file.word,
    };
    for i in 0..t.known.len() {
        let k = &t.known[i];
        let Some(word) = &k.word else {
            if k.label.is_empty() {
                return Err(format!("{}: neither word nor label", k.group));
            }
            continue;
        };
        let o = &k.outline;
        let body = o.family.body_in_name();
        let forms =
            [(false, false), (true, false), (true, true)].map(|(b, p)| o.long_name(word, k.count, b, p));
        let hits: Vec<String> = forms
            .iter()
            .filter(|n| t.name(n).and_then(|r| r.chosen().cloned()).as_ref() == Some(o))
            .cloned()
            .collect();
        let label = if k.label.is_empty() {
            forms
                .iter()
                .skip(usize::from(body))
                .find(|n| hits.contains(n))
                .ok_or_else(|| format!("{}: no name leads to {}", k.group, o.form()))?
                .clone()
        } else {
            k.label.clone()
        };
        t.known[i].label = label;
        t.known[i].names = hits;
    }
    Ok(t)
}

pub(crate) fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| load(DATA).expect("data/packages/outlines.toml is valid"))
}

pub(crate) fn known() -> &'static [Known] {
    &table().known
}

/// The words names of this family are written with (`QFN`: also `VQFN`, `HVQFN`), the family itself first.
pub fn family_words(family: &str) -> Vec<&str> {
    let more = table()
        .synonym
        .iter()
        .filter(|s| s.word == family && s.count.is_none())
        .flat_map(|s| s.names.iter().map(String::as_str));
    std::iter::once(family).chain(more).collect()
}

/// The outlines of `data/packages/outlines.toml`.
pub fn known_outlines() -> impl Iterator<Item = &'static Outline> {
    known().iter().map(|k| &k.outline)
}

pub(crate) const BODY_TOL: f64 = 0.16;

fn find<'a>(known: &'a [Known], o: &Outline) -> Option<&'a Known> {
    let r = o.rounded();
    known.iter().find(|k| k.outline.rounded() == r)
}

/// [`Outline::from_body`] against a list of known outlines.
fn body_outline(
    known: &[Known],
    family: Family,
    terminals: u32,
    body: (f64, f64),
    pitch: Option<f64>,
    exposed_pad: Option<(f64, f64)>,
) -> Option<Outline> {
    let off = |o: &Outline| (o.body.0 - body.0).abs();
    let lead_span = match family {
        Family::Chip | Family::Crystal | Family::Son | Family::Qfn => body.0,
        Family::Qfp => body.0 + 2.0,
        Family::So => {
            known
                .iter()
                .map(|k| &k.outline)
                .filter(|o| o.family == Family::So && off(o) <= BODY_TOL)
                .min_by(|a, b| off(a).total_cmp(&off(b)))?
                .lead_span
        }
        _ => return None,
    };
    if pitch.is_none() && !matches!(family, Family::Chip | Family::Crystal) {
        return None;
    }
    let o = Outline {
        family,
        terminals,
        body,
        pitch,
        lead_span,
        exposed_pad,
        numbering: if terminals == 2 {
            Numbering::Row
        } else {
            Numbering::CounterClockwise
        },
    };
    Some(find(known, &o).map_or(o, |k| k.outline.clone()))
}

impl Table {
    /// The family without an outline a name begins with, by the longest of its words, and what follows it.
    pub fn bare<'a>(&self, name: &'a str) -> Option<(&Word, &'a str)> {
        self.word
            .iter()
            .flat_map(|w| w.names.iter().map(move |n| (w, n)))
            .filter_map(|(w, n)| Some((w, n.len(), name.strip_prefix(n.as_str())?)))
            .filter(|(_, _, rest)| !rest.starts_with(|c: char| c.is_ascii_alphabetic()))
            .max_by_key(|(_, len, _)| *len)
            .map(|(w, _, rest)| (w, rest))
    }
    pub fn synonym(&self, name: &str) -> Option<&Synonym> {
        self.synonym.iter().find(|s| s.names.iter().any(|n| n == name))
    }

    /// Whether names with this word can mean anything.
    pub fn knows(&self, word: &str) -> bool {
        self.alias.iter().any(|a| a.word == word) || self.labelled(word).is_some()
    }

    fn labelled(&self, name: &str) -> Option<&Known> {
        self.known.iter().find(|k| k.word.is_none() && k.label == name)
    }

    fn alias(&self, word: &str, count: Option<u32>) -> Option<&Alias> {
        self.alias
            .iter()
            .filter(|a| a.word == word && a.from <= count.unwrap_or(0))
            .max_by_key(|a| a.from)
    }

    /// The count a name without one means: the entry's, else that of its first outline.
    pub fn default_count(&self, word: &str) -> Option<u32> {
        let a = self.alias(word, None)?;
        a.count.or_else(|| {
            let first = a.outlines.first()?;
            Some(self.known.iter().find(|k| &k.group == first)?.count)
        })
    }

    fn name(&self, text: &str) -> Option<Resolved> {
        let n = PackageName::parse_with(self, text)?;
        Some(self.resolve(&n, &Stated::default()))
    }

    /// The outlines a name can mean, narrowed by what it states itself, then by `extra`. An `extra`
    /// dimension that none of them has is somebody else's: it narrows nothing.
    pub fn resolve(&self, n: &PackageName, extra: &Stated) -> Resolved {
        if let Some(k) = self.labelled(n.size.as_deref().unwrap_or(&n.family)) {
            return Resolved::Unique(k.outline.clone());
        }
        let Some(alias) = self.alias(&n.family, Some(n.terminals)) else {
            return Resolved::Unknown;
        };
        let members = |groups: &[String]| -> Vec<&Known> {
            groups
                .iter()
                .flat_map(|g| self.known.iter().filter(move |k| &k.group == g))
                .filter(|k| !n.counted || k.count == n.terminals)
                .collect()
        };
        let (plain, only_stated) = (members(&alias.outlines), members(&alias.stated));
        let mut fit = n.stated.nearest(&plain);
        if fit.is_empty() {
            fit = n.stated.nearest(&only_stated);
        }
        if fit.is_empty() {
            return match self.built(alias, n, extra) {
                Some(o) => Resolved::Unique(o),
                None => Resolved::Unknown,
            };
        }
        let narrowed = extra.nearest(&fit);
        if !narrowed.is_empty() {
            fit = narrowed;
        }
        let mut found: Vec<Outline> = Vec::new();
        for k in fit {
            if !found.contains(&k.outline) {
                found.push(k.outline.clone());
            }
        }
        let why = || {
            alias
                .why
                .clone()
                .unwrap_or_else(|| format!("{} names several outlines", n.family))
        };
        if matches!(found[0].family, Family::Son | Family::Qfn)
            && found.iter().any(|o| {
                let (a, b) = (o.rounded(), found[0].rounded());
                (a.2, a.3) != (b.2, b.3)
            })
        {
            return Resolved::Open {
                candidates: found,
                why: why(),
            };
        }
        let mut chosen = found.remove(0);
        if chosen.exposed_pad.is_some()
            && let Some(size) = n.stated.pad_size
        {
            chosen.exposed_pad = Some(size);
        }
        if found.is_empty() {
            Resolved::Unique(chosen)
        } else {
            Resolved::Default {
                chosen,
                others: found,
                why: why(),
            }
        }
    }

    /// An outline no table entry has, when the name states all of it.
    fn built(&self, alias: &Alias, n: &PackageName, extra: &Stated) -> Option<Outline> {
        let family = self
            .known
            .iter()
            .find(|k| Some(&k.group) == alias.outlines.first())?
            .outline
            .family;
        let s = &n.stated;
        let body = s.body.or(s.across.zip(s.along))?;
        let pad = (s.exposed_pad == Some(true)).then(|| s.pad_size.unwrap_or_else(|| nominal_pad(body)));
        // Not `Outline::from_body`: the table resolves names of its own while it loads.
        body_outline(
            &self.known,
            family,
            n.terminals,
            body,
            s.pitch.or(extra.pitch),
            pad,
        )
    }
}

/// What a package name from any source means, narrowed by dimensions stated elsewhere (a part's pitch). An
/// [`Outline::form`] resolves to itself.
pub fn resolve_name(text: &str, stated: &Stated) -> Resolved {
    if let Some(o) = Outline::from_form(text.trim()) {
        return Resolved::Unique(o);
    }
    match PackageName::parse(text) {
        Some(n) => n.resolve(stated),
        None => Resolved::Unknown,
    }
}

/// The outline an identity key of the first model (`SOT-23-3_span2.8mm`, `QFN-32-1EP_5x5mm`) stood for.
/// Those names were canonical: the plain one meant the default outline and every other one said how it
/// differs, so a default here is not an assumption. `None` for names whose geometry nobody stated
/// (`TSSOPW-28`, `DFN-2_2x2mm`) and for no-lead names without a body (`DFN-8`, `QFN-56`); their identities
/// need the outline of a footprint or a review.
pub fn migrate_package_key(old_name: &str) -> Option<Outline> {
    resolve_name(old_name, &Stated::default()).chosen().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_is_consistent() {
        let file: File = toml::from_str(DATA).unwrap();
        let ids: Vec<&String> = file.outline.iter().map(|g| &g.id).collect();
        for g in &file.outline {
            assert_eq!(ids.iter().filter(|i| **i == &g.id).count(), 1, "{}", g.id);
            for need in ["body", "lead_span"] {
                assert!(g.source.contains_key(need), "{}: source of {need}", g.id);
            }
            let has = |f: fn(&Member) -> bool| g.members.iter().any(f);
            if g.pitch.is_some() || has(|m| m.pitch.is_some()) {
                assert!(g.source.contains_key("pitch"), "{}: source of pitch", g.id);
            }
            if has(|m| m.ep.is_some()) {
                assert!(g.source.contains_key("ep"), "{}: source of ep", g.id);
            }
        }
        let t = load(DATA).unwrap();
        for a in &t.alias {
            for g in a.outlines.iter().chain(&a.stated) {
                assert!(ids.contains(&g), "alias {} names {g}", a.word);
            }
        }
        for s in &t.synonym {
            assert!(t.knows(&s.word), "synonym of unknown {}", s.word);
        }
        for (i, k) in t.known.iter().enumerate() {
            let o = &k.outline;
            assert!(o.lead_span >= o.body.0 - 1e-9, "{}", k.label);
            for other in &t.known[i + 1..] {
                assert_ne!(o, &other.outline, "{} listed twice", k.label);
                assert_ne!(k.label, other.label, "two outlines are called {}", k.label);
            }
        }
    }

    #[test]
    fn labels_names_and_forms_lead_back() {
        for k in known() {
            let o = &k.outline;
            assert_eq!(Outline::from_form(&o.form()).as_ref(), Some(o));
            assert_eq!(Outline::from_form(&o.key().to_string()).as_ref(), Some(o));
            for n in o.names() {
                let r = resolve_name(&n, &Stated::default());
                assert_eq!(r.chosen(), Some(o), "{n} of {}", o.form());
            }
        }
    }
}
