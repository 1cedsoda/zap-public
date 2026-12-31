//! Package names from any source: what word, how many terminals, and which dimensions the spelling states.
//! A name is not an identity; [`PackageName::resolve`] says which outlines it can mean. The grammars are
//! JLCPCB's and EasyEDA's, KiCad's, LibrePCB's and IPC-7351's; what the words mean is data
//! (`data/packages/outlines.toml`).

use crate::outline::{BODY_TOL, Family, Known, Numbering, Resolved, Table, table, trim};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Dimensions somebody stated about a package, in millimetres.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stated {
    /// Two body sizes in the order written. KiCad writes across × along, others also the reverse.
    pub body: Option<(f64, f64)>,
    /// Body across the lead rows, and along them, where the source says which is which.
    pub across: Option<f64>,
    pub along: Option<f64>,
    pub pitch: Option<f64>,
    pub lead_span: Option<f64>,
    pub exposed_pad: Option<bool>,
    pub pad_size: Option<(f64, f64)>,
    pub numbering: Option<Numbering>,
}

/// 0.635 and 0.65 mm are one pitch to a name: sources round the first to the second.
const PITCH_TOL: f64 = 0.03;
/// Mil widths are nominal (`208mil` for a 5.3 mm body).
const ACROSS_TOL: f64 = 0.2;
const SPAN_TOL: f64 = 0.2;

impl Stated {
    pub fn pitch(pitch: Option<f64>) -> Stated {
        Stated {
            pitch,
            ..Stated::default()
        }
    }

    /// How far the body of a known outline is from the stated one; `None` when a dimension contradicts.
    fn distance(&self, k: &Known) -> Option<f64> {
        let o = &k.outline;
        let near = |want: Option<f64>, have: f64, tol: f64| want.is_none_or(|w| (w - have).abs() <= tol);
        let pitch = match (self.pitch, o.pitch) {
            (Some(w), Some(h)) => (w - h).abs() <= PITCH_TOL * w.max(h),
            _ => true,
        };
        if !(pitch
            && near(self.across, o.body.0, ACROSS_TOL)
            && near(self.along, o.body.1, BODY_TOL)
            && near(self.lead_span, o.lead_span, SPAN_TOL)
            && self.exposed_pad.is_none_or(|e| e == o.exposed_pad.is_some())
            && self.numbering.is_none_or(|n| n == o.numbering))
        {
            return None;
        }
        let Some((a, b)) = self.body else {
            return Some(0.0);
        };
        let off = |x: f64, y: f64| (x - o.body.0).abs().max((y - o.body.1).abs());
        // As written first; the reverse only where nothing fits as written.
        [(off(a, b), 0.0), (off(b, a), 1.0)]
            .into_iter()
            .filter(|(d, _)| *d <= BODY_TOL)
            .map(|(d, reversed)| d + reversed)
            .min_by(f64::total_cmp)
    }

    /// The known outlines these dimensions fit, those of the nearest body only.
    pub(crate) fn nearest<'a>(&self, among: &[&'a Known]) -> Vec<&'a Known> {
        let fit: Vec<(f64, &Known)> = among
            .iter()
            .filter_map(|k| Some((self.distance(k)?, *k)))
            .collect();
        let best = fit.iter().map(|(d, _)| *d).fold(f64::MAX, f64::min);
        fit.into_iter()
            .filter(|(d, _)| *d <= best + 0.005)
            .map(|(_, k)| k)
            .collect()
    }
}

/// A parsed package name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackageName {
    /// The word of the alias table: `SOIC` for `SO-8` and `SOP-8`, `SOT-23` for `SOT-25`; `chip` for sizes.
    pub family: String,
    /// The number names carry: leads, without an exposed pad (and without a separately counted tab).
    pub terminals: u32,
    /// Whether the name carried it, or it is what the word usually means.
    pub counted: bool,
    /// The imperial size of a chip (`0402`).
    pub size: Option<String>,
    pub stated: Stated,
}

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).expect("valid regex"))
}

macro_rules! rx {
    ($pat:expr) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        re(&RE, $pat)
    }};
}

const SIZES: &str = "01005|0201|0402|0603|0805|1206|1210|1812|2010|2512";

impl PackageName {
    /// Parse a package name from any source. `None` for text no grammar knows: a review item, not a guess.
    pub fn parse(raw: &str) -> Option<PackageName> {
        PackageName::parse_with(table(), raw)
    }

    pub(crate) fn parse_with(t: &Table, raw: &str) -> Option<PackageName> {
        let up = raw
            .trim()
            .to_uppercase()
            .replace(['_', '−', '–'], "-")
            .replace('×', "X");
        if let Some(n) = read(t, &up) {
            return Some(n);
        }
        // EasyEDA puts the part or vendor in front (`TPS5632-SOT-23-6_L2.9-W1.6-P0.95-LS2.8-BL`), KiCad the
        // reference letter (`D_SOD-123`). Only SOT and SOD names are tried behind a prefix; other families
        // are too generic a match there.
        up.match_indices('-')
            .map(|(i, _)| &up[i + 1..])
            .find(|rest| rest.starts_with("SOT") || rest.starts_with("SOD"))
            .and_then(|rest| read(t, rest))
    }

    fn new(family: &str, terminals: u32) -> PackageName {
        PackageName {
            family: family.to_owned(),
            terminals,
            counted: true,
            size: None,
            stated: Stated::default(),
        }
    }

    fn chip(size: &str) -> PackageName {
        PackageName {
            size: Some(size.to_owned()),
            ..PackageName::new("chip", 2)
        }
    }

    /// The outlines this name can mean, `extra` narrowing what the name leaves open.
    pub fn resolve(&self, extra: &Stated) -> Resolved {
        table().resolve(self, extra)
    }

    /// Distinct lead numbers, without an exposed pad. Mostly the number in the name; `TO-252-2` leaves out the
    /// tab, which is a pin of its own.
    pub fn leads(&self) -> u32 {
        let resolved = self.resolve(&Stated::default());
        resolved
            .candidates()
            .next()
            .map_or(self.terminals, |o| o.pins() - u32::from(o.exposed_pad.is_some()))
    }

    pub fn exposed_pad(&self) -> bool {
        self.stated.exposed_pad == Some(true)
    }

    /// The name in one spelling, with the stated dimensions it takes to mean the same. `SO-8` and
    /// `SOIC-8_3.9x4.9mm` are `SOIC-8`; `TSSOP-20` stays open, `TSSOP-20 P0.65mm` stays decided.
    pub fn name(&self) -> String {
        let whole = self.resolve(&Stated::default());
        let body_always = matches!(
            whole.chosen().map(|o| o.family),
            Some(Family::Son | Family::Qfn | Family::Qfp | Family::Crystal)
        );
        let full = self.spelled(true, true);
        if whole == Resolved::Unknown {
            return full;
        }
        [(false, false), (true, false)]
            .into_iter()
            .filter(|(body, _)| *body || !body_always || self.body_text().is_none())
            .map(|(b, r)| self.spelled(b, r))
            .find(|s| {
                PackageName::parse(s).is_some_and(|n| {
                    let r = n.resolve(&Stated::default());
                    match whole {
                        Resolved::Open { .. } => r == whole,
                        _ => r.chosen() == whole.chosen() && r.is_unique() == whole.is_unique(),
                    }
                })
            })
            .unwrap_or(full)
    }

    fn body_text(&self) -> Option<String> {
        let s = &self.stated;
        let (x, y) = s.body.or(s.across.zip(s.along))?;
        Some(format!("_{}x{}mm", trim(x), trim(y)))
    }

    fn spelled(&self, body: bool, rest: bool) -> String {
        if let Some(size) = &self.size {
            return size.clone();
        }
        let mut s = self.family.clone();
        if table().default_count(&self.family).is_some() || self.terminals != 2 {
            s.push_str(&format!("-{}", self.terminals));
        }
        if self.exposed_pad() {
            s.push_str("-1EP");
        }
        if body && let Some(b) = self.body_text() {
            s.push_str(&b);
        }
        if rest {
            if let Some(p) = self.stated.pitch {
                s.push_str(&format!("_P{}mm", trim(p)));
            }
            if let Some(e) = self.stated.lead_span {
                s.push_str(&format!("_span{}mm", trim(e)));
            }
            if let Some(Numbering::TabIs(n)) = self.stated.numbering {
                s.push_str(&format!("_TabPin{n}"));
            }
        }
        s
    }

    /// Whether two names are variants of one package: the same word, count and exposed pad, and no other
    /// body, but maybe another pitch or lead span.
    pub fn variant_of(&self, other: &PackageName) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 2.0 * BODY_TOL;
        let same_body = match (self.stated.body, other.stated.body) {
            (Some((a, b)), Some((c, d))) => near(a, c) && near(b, d) || near(a, d) && near(b, c),
            _ => true,
        };
        self.family == other.family
            && self.terminals == other.terminals
            && self.size == other.size
            && self.exposed_pad() == other.exposed_pad()
            && same_body
    }

    /// Whether two names can mean the same package: the same word and count, no contradicting dimension.
    pub fn agrees(&self, other: &PackageName) -> bool {
        let (a, b) = (
            self.resolve(&Stated::default()),
            other.resolve(&Stated::default()),
        );
        match (a, b) {
            (Resolved::Unknown, _) | (_, Resolved::Unknown) => self.name() == other.name(),
            (a, b) => a.compatible(&b),
        }
    }
}

fn num(s: &str) -> Option<f64> {
    s.parse().ok()
}

fn read(t: &Table, up: &str) -> Option<PackageName> {
    // KiCad's diodes: `D_SMA`, `D_SOD-123`.
    let up = up.strip_prefix("D-").filter(|r| r.starts_with('S')).unwrap_or(up);
    // JEDEC names of the SMx diode packages, and the maker's word for the thin SOT-23.
    let up = up
        .replace("DO-214AC", "SMA")
        .replace("DO-214AA", "SMB")
        .replace("DO-214AB", "SMC")
        .replace("DO-221AC", "SMAF")
        .replace("SOT-23-THIN", "TSOT-23")
        // onsemi's case 483: a 1.5 × 3 mm body, 0.95 mm pitch, 2.75 mm over the leads.
        .replace("TSOP-5", "SOT-23-5");
    ipc(&up)
        .or_else(|| chip(&up))
        .or_else(|| crystal(&up))
        .or_else(|| transistor(t, &up))
        .or_else(|| body_first(t, &up))
        .or_else(|| rows(t, &up))
        .or_else(|| bare(t, &up))
}

/// IPC-7351 names and LibrePCB's variants of them: numbers in hundredths of a millimetre.
fn ipc(up: &str) -> Option<PackageName> {
    let mm = |s: &str| num(s).map(|v| v / 100.0);
    let word = |s: &str| match s {
        "SOP" => "SOIC".to_owned(),
        "SON" => "DFN".to_owned(),
        "QFP" | "TQFP" => "LQFP".to_owned(),
        w => w.to_owned(),
    };
    // `RESC1005 (0402)`, `CAPC0402 (01005)`.
    if let Some(c) = rx!(&format!(
        r"^(?:RESC|CAPC|INDC|LEDC|DIOC)\d{{4}}[^(]*\(({SIZES})\)"
    ))
    .captures(up)
    {
        return Some(PackageName::chip(&c[1]));
    }
    // LibrePCB: `TSSOP20P65_650X640X120L100X24`: count, pitch, body length, lead span.
    if let Some(c) = rx!(r"^(TSSOP|SSOP)(\d+)P(\d+)-(\d+)X(\d+)X").captures(up) {
        let mut n = PackageName::new(&c[1], c[2].parse().ok()?);
        n.stated.pitch = mm(&c[3]);
        n.stated.along = mm(&c[4]);
        n.stated.lead_span = mm(&c[5]);
        n.stated.exposed_pad = Some(false);
        return Some(n);
    }
    // `SOIC127P600X175-8`, `TQFP50P900X900X100-48`, `DFN50P300X200X75-8T220X60`: pitch, then the lead span
    // of leaded packages or length × width of no-lead ones, height, count, thermal pad.
    if let Some(c) = rx!(
        r"^(SOIC|SOP|SSOP|TSSOP|MSOP|QFN|SON|DFN|QFP|LQFP|TQFP)(\d+)P(\d+)(?:X(\d+))?(?:X\d+)*-(\d+)(?:P\d+)?(T\d+)?"
    )
    .captures(up)
    {
        let mut n = PackageName::new(&word(&c[1]), c[5].parse().ok()?);
        n.stated.pitch = mm(&c[2]);
        let first = mm(&c[3]);
        if matches!(n.family.as_str(), "QFN" | "DFN") {
            n.stated.along = first;
            n.stated.across = c.get(4).and_then(|m| mm(m.as_str()));
            n.stated.exposed_pad = Some(c.get(6).is_some());
        } else {
            n.stated.lead_span = first;
            n.stated.exposed_pad = Some(false);
        }
        return Some(n);
    }
    None
}

/// `0402`, `R0402`, `C_0402_1005Metric`, `0603(1608 Metric)`.
fn chip(up: &str) -> Option<PackageName> {
    let c = rx!(&format!(r"^(?:(?:R|C|L|LED|D|FB)[- ]?)?({SIZES})(?:$|[- (])")).captures(up)?;
    Some(PackageName::chip(&c[1]))
}

/// SMD ceramic crystals by body size code, length and width in tenths of a millimetre: JLCPCB
/// `SMD3225-4P`, KiCad `Crystal_SMD_3225-4Pin_3.2x2.5mm`; and the canonical `XTAL-4_3.2x2.5mm`.
fn crystal(up: &str) -> Option<PackageName> {
    let (count, body) = if let Some(c) =
        rx!(r"^(?:SMD|CRYSTAL-SMD)[- ]?(2012|2016|2520|3215|3225|5032|7050)[- ]([24])P(?:IN)?(?:$|[- ])")
            .captures(up)
    {
        let tenth = |s: &str| num(s).map(|v| v / 10.0);
        (c[2].parse().ok()?, (tenth(&c[1][..2])?, tenth(&c[1][2..])?))
    } else {
        let c = rx!(r"^XTAL-([24])-(\d+(?:\.\d+)?)X(\d+(?:\.\d+)?)MM$").captures(up)?;
        (c[1].parse().ok()?, (num(&c[2])?, num(&c[3])?))
    };
    let mut n = PackageName::new("XTAL", count);
    n.stated.body = Some(body);
    Some(n)
}

/// SOT and friends: the number after the word is part of the name.
fn transistor(t: &Table, up: &str) -> Option<PackageName> {
    if let Some(c) = rx!(r"^(SMAF|SMBF|SMA|SMB|SMC)(?:$|[^A-Z0-9])").captures(up) {
        return Some(PackageName::new(&c[1], 2));
    }
    let c = rx!(r"^(TSOT|SOT|SC|SOD|TO)[- ]?(\d+)([A-Z]*)(?:[- ](\d+)L?(?:$|[^\dX.]))?").captures(up)?;
    let (word, number, letters) = (&c[1], &c[2], &c[3]);
    let count: Option<u32> = c.get(4).and_then(|m| m.as_str().parse().ok());
    if word == "SOD" {
        // `SOD-123FL` is the flat-lead SOD-123F.
        let name = match letters {
            "" => format!("SOD-{number}"),
            l if l.starts_with('F') => format!("SOD-{number}F"),
            _ => return None,
        };
        return t.knows(&name).then(|| PackageName::new(&name, 2));
    }
    // JEDEC variation letters (`TO-236AB`) name the same drawing; anywhere else a letter is another package.
    let name = match (word, letters) {
        ("TO", _) | (_, "" | "L") => format!("{word}-{number}"),
        _ => format!("{word}-{number}{letters}"),
    };
    let (family, fixed, span) = match t.synonym(&name) {
        Some(s) => (s.word.clone(), s.count, s.lead_span),
        None if t.knows(&name) => (name, None, None),
        None => return None,
    };
    let said = fixed.or(count);
    let mut n = PackageName::new(&family, said.or_else(|| t.default_count(&family))?);
    // A count the table entry itself fixes is as good as a written one.
    n.counted = said.is_some() || !matches!(family.as_str(), "SOT-223" | "TO-252" | "TO-263");
    n.stated.lead_span = span.or_else(|| {
        // The JEDEC drawing named beside a SOT-23 decides it.
        let c = rx!(r"\b(?:TO|MO)-?(236|178)").captures(up)?;
        (family == "SOT-23").then_some(if &c[1] == "236" { 2.37 } else { 2.8 })
    });
    dimensions(&mut n, up);
    // LibrePCB: `SOT23-5P95_280X145L60X40`, `SOT223-4P230_700X180`: pitch and lead span.
    if let Some(c) = rx!(r"-\dP(\d+)-(\d+)X\d+L").captures(up) {
        n.stated.pitch = num(&c[1]).map(|v| v / 100.0);
        n.stated.lead_span = num(&c[2]).map(|v| v / 100.0);
        n.stated.body = None;
    }
    if let Some(c) = rx!(r"TABPIN(\d+)").captures(up) {
        n.stated.numbering = c[1].parse().ok().map(Numbering::TabIs);
    }
    Some(n)
}

/// JLCPCB's small no-lead packages: `DFN1x1-4L`, `DFN2X2-6L`.
fn body_first(t: &Table, up: &str) -> Option<PackageName> {
    let c = rx!(r"^([A-Z]*(?:QFN|DFN|SON))[- ]?(\d+(?:\.\d+)?)X(\d+(?:\.\d+)?)-(\d+)L?(?:$|[^\d.X])")
        .captures(up)?;
    let word = t.synonym(&c[1]).map_or(&c[1], |s| s.word.as_str()).to_owned();
    if !t.knows(&word) {
        return None;
    }
    let mut n = PackageName::new(&word, c[4].parse().ok()?);
    n.stated.body = Some((num(&c[2])?, num(&c[3])?));
    Some(n)
}

/// Packages with a count behind the word: `SOIC-8`, `SO-8`, `TSSOP-20`, `QFN-32-1EP_5x5mm_P0.5mm`.
fn rows(t: &Table, up: &str) -> Option<PackageName> {
    let c = rx!(r"^([A-Z]+?)(W?)[- ]?(\d+)(W)?(?:-?1?EP)?(?:$|[^\d])").captures(up)?;
    let whole = format!("{}{}", &c[1], &c[2]);
    let plain = t.synonym(&whole).is_some() || t.knows(&whole);
    let word = if plain { whole } else { c[1].to_owned() };
    let (family, s) = match t.synonym(&word) {
        Some(s) => (s.word.clone(), Some(s)),
        None => (word, None),
    };
    // `SOIC-16W`, `TSSOPW-28`: wide. Only for SOIC does the letter name one drawing.
    let wide = (!plain && !c[2].is_empty()) || c.get(4).is_some();
    let family = if wide && family == "SOIC" {
        "SOICW".to_owned()
    } else if wide && !plain && !c[2].is_empty() {
        return None;
    } else {
        family
    };
    if !matches!(
        family.as_str(),
        "SOIC" | "SOICW" | "TSSOP" | "HTSSOP" | "MSOP" | "SSOP" | "QFN" | "DFN" | "LQFP" | "LGA"
    ) {
        return None;
    }
    let mut n = PackageName::new(&family, c[3].parse().ok()?);
    dimensions(&mut n, up);
    if let Some(s) = s {
        n.stated.across = n.stated.across.or(s.across.filter(|_| n.stated.body.is_none()));
        n.stated.exposed_pad = n.stated.exposed_pad.or(s.ep);
    }
    let said_pad = rx!(r"^[A-Z]+[- ]?\d+W?-?1?EP(?:$|[^A-Z])|-1?EP(?:$|[^A-Z])").is_match(up);
    let in_full = rx!(r"-\d+(?:\.\d+)?X\d+(?:\.\d+)?MM-P\d").is_match(up);
    if said_pad || family == "HTSSOP" {
        n.stated.exposed_pad = Some(true);
    } else if n.stated.exposed_pad.is_none() && (in_full || !matches!(family.as_str(), "QFN" | "DFN" | "LGA"))
    {
        // Leaded packages without `EP` have none; so has a KiCad name, which lists everything.
        n.stated.exposed_pad = Some(false);
    }
    Some(n)
}

/// Families no outline is known for: `DIP-8_W7.62mm`, `TO-220AB`, `PowerPAK SO-8`, `DirectFET_L8`.
fn bare(t: &Table, up: &str) -> Option<PackageName> {
    let up = up.replace(' ', "-");
    // JEDEC variation letters (`TO-220AB`, `TO-247AC`) name the same family.
    let plain = rx!(r"^(TO-\d+)A[A-D](?:$|[^A-Z0-9])")
        .captures(&up)
        .map(|c| format!("{}{}", &c[1], &up[c[1].len() + 2..]));
    let (word, rest) = t.bare(&up).or_else(|| t.bare(plain.as_deref()?))?;
    let said = rx!(r"^-?(\d{1,3})(?:$|[^\dA-Z.])").captures(rest);
    if said.is_none() && rest.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let count = said.and_then(|c| c[1].parse().ok());
    let mut n = PackageName::new(&word.family, count.or(word.count)?);
    n.counted = count.is_some();
    dimensions(&mut n, &up);
    Some(n)
}

/// The dimensions a name spells out behind the count.
fn dimensions(n: &mut PackageName, up: &str) {
    // `EP3.45x3.45mm`, `Mask1.88x1.98mm` are not the body.
    let pads = rx!(r"(EP|MASK)(\d+(?:\.\d+)?)X(\d+(?:\.\d+)?)");
    if let Some(c) = pads.captures_iter(up).find(|c| &c[1] == "EP") {
        n.stated.pad_size = num(&c[2]).zip(num(&c[3]));
    }
    let rest = pads.replace_all(up, "$1");
    n.stated.body = rx!(r"(\d+(?:\.\d+)?)\s*[X*]\s*(\d+(?:\.\d+)?)")
        .captures(&rest)
        .and_then(|c| num(&c[1]).zip(num(&c[2])))
        .filter(|(a, b)| (0.3..=50.0).contains(a) && (0.3..=50.0).contains(b));
    if let Some(c) = rx!(r"(\d{3})\s?MIL\b").captures(up) {
        n.stated.across = num(&c[1]).map(|v| v * 0.0254);
    }
    // EasyEDA: `_L2.9-W1.6-P0.95-LS2.8-BL`, body along the leads, across them, pitch, lead span.
    if let Some(c) = rx!(r"-L(\d+(?:\.\d+)?)-W(\d+(?:\.\d+)?)").captures(up) {
        n.stated.along = num(&c[1]);
        n.stated.across = num(&c[2]);
    }
    if let Some(c) = rx!(r"-LS(\d+(?:\.\d+)?)|SPAN(\d+(?:\.\d+)?)MM").captures(up) {
        n.stated.lead_span = c.get(1).or(c.get(2)).and_then(|m| num(m.as_str()));
    }
    if let Some(c) = rx!(r"P(\d+(?:\.\d+)?)MM|-P(\d+\.\d+)(?:-|$)").captures(up) {
        n.stated.pitch = c.get(1).or(c.get(2)).and_then(|m| num(m.as_str()));
    } else if let Some(c) = rx!(r"X(\d{2})P\b").captures(up) {
        // JLCPCB: `LQFP-48_7x7x05P`, tenths.
        n.stated.pitch = num(&c[1]).map(|v| v / 10.0);
    }
}
