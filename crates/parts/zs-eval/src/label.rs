//! Silver labels and how an extracted value is compared with one. The labels come from CAD libraries,
//! which name things their own way, so names and packages are compared by what they mean; every
//! allowance made here is listed in `data/eval/README.md`.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use zs_identity::{PackageName, Resolved, Stated};

/// One library part and what its symbol and footprint say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Silver {
    /// `kicad:<library>/<symbol>` or `librepcb:<device uuid>`.
    pub id: String,
    pub manufacturer: String,
    pub mpn: String,
    /// The footprint's name; `None` when it is no package name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// Pads with a number of their own, without the exposed pad.
    pub terminals: u32,
    /// In millimetres, from the pads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    /// `[number, name, alternate names...]`.
    pub pins: Vec<Vec<String>>,
}

/// A package reduced to what library and datasheet agree on: the family and the terminal count.
/// 0 terminals: the family is counted with or without its tab, so the count says nothing.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Class {
    pub family: String,
    pub terminals: u32,
}

/// KiCad puts the vendor or the vendor's drawing in front (`Texas_RGE0024H_VQFN-24`,
/// `Infineon_SOIC-20W`): the name from its first package family on.
fn generic_part(name: &str) -> &str {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(concat!(
            r"^[A-Za-z][A-Za-z0-9-]*(?:_[A-Za-z0-9.-]+)*?_(?:PG-)?",
            r"((?:H?[TVSM]?SSOP|SOIC|SOP|SO|[HVWUX]*QFN|[VWTUX]?DFN|[VWX]?SON|[LTH]*QFP|SOT|TO|DIP|LGA|[A-Z]*BGA|SIP)-?\d)"
        ))
        .expect("valid regex")
    });
    re.captures(name)
        .and_then(|c| c.get(1))
        .map_or(name, |m| &name[m.start()..])
}

/// A library's or an extractor's package name, read by the identity crate.
pub fn parsed(name: &str) -> Option<PackageName> {
    PackageName::parse(generic_part(name.strip_prefix("D_").unwrap_or(name)))
}

/// Whether an extracted package name can mean the labelled outline. A label whose name leaves the
/// outline open, or names one the table does not hold, is compared by what it states: an assumed
/// default is this repository's guess and no label.
pub fn same_package(label: &PackageName, got: &PackageName) -> bool {
    let all = Stated::default();
    match (label.resolve(&all), got.resolve(&all)) {
        (_, Resolved::Unknown) => states_same(label, got),
        (Resolved::Unique(o), g) => g.admits(&o),
        _ => states_same(label, got),
    }
}

/// The same word and count, and no dimension both state differently.
fn states_same(a: &PackageName, b: &PackageName) -> bool {
    let near = |x: Option<f64>, y: Option<f64>, tol: f64| x.zip(y).is_none_or(|(x, y)| (x - y).abs() <= tol);
    let (s, t) = (&a.stated, &b.stated);
    a.variant_of(b)
        || a.family == b.family
            && a.terminals == b.terminals
            && a.size == b.size
            && s.exposed_pad.zip(t.exposed_pad).is_none_or(|(x, y)| x == y)
            && near(s.pitch, t.pitch, 0.03)
            && near(s.lead_span, t.lead_span, 0.2)
            && s.body.zip(t.body).is_none_or(|((a, b), (c, d))| {
                let fit = |x: f64, y: f64| (x - y).abs() <= 0.16;
                fit(a, c) && fit(b, d) || fit(a, d) && fit(b, c)
            })
}
/// The class of a package name the identity crate can read.
pub fn class(name: &str) -> Option<Class> {
    let k = parsed(name)?;
    let family = match k.family.as_str() {
        "HTSSOP" => "TSSOP",
        // The same outline is a DFN to one vendor and a QFN, SON or MLP to the next.
        "QFN" | "DFN" => "QFN/DFN",
        f => f.strip_suffix('W').unwrap_or(f),
    };
    let tabbed = matches!(family, "TO-252" | "TO-263" | "SOT-223" | "SOT-89");
    Some(Class {
        family: family.to_owned(),
        terminals: if tabbed { 0 } else { k.terminals },
    })
}

/// The package family for the report, also for names the identity crate cannot read (`USP`).
pub fn family(package: Option<&str>) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let Some(p) = package else {
        return "other".into();
    };
    let p = generic_part(p.strip_prefix("D_").unwrap_or(p));
    if let Some(c) = class(p) {
        return c.family;
    }
    let re = RE.get_or_init(|| {
        Regex::new(concat!(
            r"^(TO-\d+|DO-\d+|SOT-\d+|DIP|PLCC|SIP|SOJ|TSOP|CLCC|[A-Z]*BGA|WLCSP|[VWX]SON|TDFN|LGA",
            r"|T[DS]+SON|LFPAK\d*|PowerPAK|DirectFET|Vishay_PowerPAK|M(?:icro|ini)MELF|SMF)"
        ))
        .expect("valid regex")
    });
    re.find(p).map_or("other".into(), |m| {
        if m.as_str().ends_with("BGA") {
            "BGA".to_owned()
        } else {
            m.as_str().to_owned()
        }
    })
}

/// The kind of part, so that a few hundred balls do not outvote a hundred regulators. Discretes by the
/// library, since they share outlines with small ICs; the rest by the package.
pub fn kind(id: &str, package: Option<&str>) -> &'static str {
    let library = id
        .strip_prefix("kicad:")
        .and_then(|i| i.split('/').next())
        .unwrap_or_default();
    let discrete = ["Transistor", "Diode", "Triac", "Thyristor", "LED"]
        .iter()
        .any(|p| library.starts_with(p))
        || package.is_some_and(|p| p.starts_with("D_"));
    if discrete {
        return "discrete";
    }
    match family(package).as_str() {
        "other" => "module, connector, own outline",
        "BGA" | "WLCSP" => "BGA",
        "QFN/DFN" | "LGA" | "VSON" | "WSON" | "XSON" | "TDFN" | "TDSON" | "TSDSON" => "no-lead IC",
        "SOIC" | "TSSOP" | "MSOP" | "SSOP" | "LQFP" | "SOT-23" | "SC-70" | "TSOP" => "gull-wing IC",
        f if f.starts_with("SOT") => "gull-wing IC",
        _ => "other leaded IC",
    }
}
/// A pin name in one spelling: no overbar notation, case, spaces or separators; the sign of an
/// input or a supply stays.
fn canon(name: &str) -> String {
    static NC: OnceLock<Regex> = OnceLock::new();
    let nc = NC.get_or_init(|| {
        Regex::new(r"(?i)^(n\s*[./]?\s*c\s*\.?|dnc|do not connect|no\s*connect(ion)?|not connected)$")
            .expect("valid regex")
    });
    let t: String = name
        .replace("~{", "")
        .replace(['}', '\u{305}', '\u{304}', '"'], "")
        .replace(['−', '–'], "-");
    let t = t.trim();
    if nc.is_match(t) {
        return "NC".into();
    }
    let role = zs_extract::pin_role(t);
    if role.starts_with("IN+") || role.starts_with("IN-") {
        return role;
    }
    let t = t
        .trim_start_matches(['/', '\\', '!', '~'])
        .trim_end_matches(['#', '*', '\\']);
    // `nRESET`: a lower-case n before capitals is the overbar.
    let t = match t.strip_prefix('n') {
        Some(r) if r.chars().next().is_some_and(char::is_uppercase) => r,
        _ => t,
    };
    let last = t.chars().count().saturating_sub(1);
    t.chars()
        .enumerate()
        .filter(|(i, c)| c.is_alphanumeric() || *c == '+' || (*c == '-' && (*i == 0 || *i == last)))
        .map(|(_, c)| c)
        .collect::<String>()
        .to_uppercase()
}

/// Terminals a symbol abbreviates and a datasheet spells out: `Gate`, `SOURCE 1`, `GROUND`. A spelled
/// supply or `COMMON` says something else than any one abbreviation and is not in here.
fn abbreviated(canon: String) -> String {
    const WORDS: &[(&str, &str)] = &[
        ("GATE", "G"),
        ("DRAIN", "D"),
        ("SOURCE", "S"),
        ("BASE", "B"),
        ("COLLECTOR", "C"),
        ("EMITTER", "E"),
        ("ANODE", "A"),
        ("CATHODE", "K"),
        ("GROUND", "GND"),
        ("INPUT", "IN"),
        ("OUTPUT", "OUT"),
    ];
    for (word, short) in WORDS {
        if let Some(rest) = canon.strip_prefix(word)
            && (rest.is_empty() || rest.chars().all(|c| c.is_ascii_digit()))
        {
            return format!("{short}{rest}");
        }
    }
    canon
}
/// The whole name and, for a pin with several functions (`PB6/XTAL1`), each of them.
fn forms(name: &str) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = name
        .split(['/', ',', '|', '(', ')', ';', '['])
        .map(canon)
        .filter(|s| s.chars().count() >= 2)
        .map(abbreviated)
        .collect();
    let whole = canon(name);
    if !whole.is_empty() {
        out.insert(abbreviated(whole));
    }
    out
}

/// Whether a part's labels use `A`: next to an anode, `C` is the cathode.
pub fn has_anode(pins: &[Vec<String>]) -> bool {
    pins.iter()
        .any(|p| p[1..].iter().any(|n| matches!(canon(n).as_str(), "A" | "ANODE")))
}

/// Whether an extracted name means the labelled pin: one function in common. `anode`: [`has_anode`] of
/// the part.
pub fn same_pin(label: &[String], got: &str, anode: bool) -> bool {
    let mut have = forms(got);
    // A filter's `RF IN` is the symbol's `IN`. Only this way round: a label that says RF means it.
    for (rf, plain) in [
        ("RFIN", "IN"),
        ("RFOUT", "OUT"),
        ("RFINPUT", "IN"),
        ("RFOUTPUT", "OUT"),
    ] {
        if have.contains(rf) {
            have.insert(plain.to_owned());
        }
    }
    label.iter().any(|l| {
        // KiCad's op-amps name their inputs `+` and `-`, without the channel.
        if l == "+" || l == "-" {
            return have.iter().any(|h| h == l || h.starts_with(&format!("IN{l}")));
        }
        let mut want = forms(l);
        if l.contains("~{") {
            // `RESET_N`, `CSn`, `NRST`: only a label with an overbar may lose or gain that N.
            let bar: Vec<String> = want
                .iter()
                .flat_map(|f| [format!("{f}N"), format!("N{f}")])
                .collect();
            want.extend(bar);
        }
        if anode && want.contains("C") {
            want.insert("K".to_owned());
        }
        want.iter().any(|f| have.contains(f))
    })
}

/// The gold set's rule: the same name but for case, spaces and the spelling of op-amp inputs.
pub fn same_pin_strict(label: &str, got: &str) -> bool {
    let plain = label.replace("~{", "").replace('}', "");
    zs_extract::pin_role(&plain) == zs_extract::pin_role(got)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(label: &str, got: &str) -> bool {
        same_pin(&[label.to_owned()], got, false)
    }

    #[test]
    fn overbars_and_multi_function_pins() {
        for (l, g) in [
            ("~{RESET}", "RESET#"),
            ("~{RESET}", "nRESET"),
            ("~{OE}", "/OE"),
            ("~{CS}", "CSn"),
            ("~{SLP}", "SLP_N"),
            ("~{SHDN}/FB", "SHDN"),
            ("XTAL1/PB6", "PB6 (PCINT6/XTAL1)"),
            ("OUT_A", "OUT A"),
            ("N.C.", "NC"),
            ("+", "1IN+"),
            ("-", "IN-A"),
            ("IN+", "+IN"),
        ] {
            assert!(same(l, g), "{l} {g}");
        }
    }

    #[test]
    fn spelled_out_terminals() {
        for (l, g) in [
            ("G", "Gate"),
            ("S1", "SOURCE 1"),
            ("GND", "GROUND"),
            ("IN", "RF IN"),
            ("OUT", "Output"),
            ("K", "CATHODE"),
        ] {
            assert!(same(l, g), "{l} {g}");
        }
        for (l, g) in [
            ("C", "CATHODE"),
            ("RFIN", "IN"),
            ("COM", "COMMON"),
            ("VDD", "VCC"),
            ("S", "SENSE"),
            ("G", "GND"),
        ] {
            assert!(!same(l, g), "{l} {g}");
        }
        let c = ["C".to_owned()];
        assert!(same_pin(&c, "CATHODE", true) && same_pin(&c, "COLLECTOR", true));
        let pins = |names: &[&str]| -> Vec<Vec<String>> {
            names
                .iter()
                .map(|n| vec!["1".to_owned(), (*n).to_owned()])
                .collect()
        };
        assert!(has_anode(&pins(&["C", "A"])) && !has_anode(&pins(&["C", "B", "E"])));
    }

    #[test]
    fn different_pins_stay_different() {
        for (l, g) in [
            ("OUT A", "OUT B"),
            ("+", "IN-A"),
            ("IN+", "IN-"),
            ("V+", "V-"),
            ("VIN", "VOUT"),
            ("EN", "ENN"),
            ("I/O1", "I/O2"),
            ("A", "K"),
        ] {
            assert!(!same(l, g), "{l} {g}");
        }
    }

    #[test]
    fn packages_compare_by_outline() {
        let same = |l: &str, g: &str| same_package(&parsed(l).unwrap(), &parsed(g).unwrap());
        assert!(same("SOIC-8_3.9x4.9mm_P1.27mm", "SO-8"));
        assert!(!same("SOIC-8_3.9x4.9mm_P1.27mm", "SOIC-14"));
        // The plain name can mean both pitches; one that states the other cannot.
        assert!(same("TSSOP-20_4.4x6.5mm_P0.65mm", "TSSOP-20"));
        assert!(!same("TSSOP-20_4.4x6.5mm_P0.65mm", "TSSOP-20_P0.5mm"));
        // An open label is compared by what it states, not by the outline a default would pick.
        assert!(
            !parsed("SOT-23-3")
                .unwrap()
                .resolve(&Stated::default())
                .is_unique()
        );
        assert!(same("SOT-23-3", "SOT-23-3"));
        assert!(!same("SOT-23-3", "SOT-23-5"));
    }

    #[test]
    fn package_classes() {
        let c = |s: &str| class(s).map(|c| (c.family, c.terminals));
        assert_eq!(c("SOIC-8_3.9x4.9mm_P1.27mm"), c("SO8"));
        assert_eq!(c("SOIC-16W_7.5x10.3mm_P1.27mm"), Some(("SOIC".into(), 16)));
        assert_eq!(c("HTSSOP-16-1EP_4.4x5mm_P0.65mm"), Some(("TSSOP".into(), 16)));
        assert_eq!(c("HVQFN-24-1EP_4x4mm_P0.5mm"), c("DFN-24"));
        assert_eq!(c("SOT-223-3_TabPin2"), c("SOT-223-4"));
        assert_eq!(c("DIP-8_W7.62mm"), Some(("DIP".into(), 8)));
        assert_eq!(c("Texas_RGE0024H_VQFN-24-1EP_4x4mm_P0.5mm"), c("QFN-24"));
        assert_eq!(c("Infineon_PG-TO-252-3"), c("TO-252"));
        assert_eq!(family(Some("Converter_DCDC_TRACO_TMR-1_SIP")), "other");
        assert_eq!(family(Some("TDSON-8-1")), "TDSON");
        assert_eq!(family(Some("DIP-8_W7.62mm")), "DIP");
        assert_eq!(family(Some("TFBGA-100_9x9mm")), "BGA");
    }
}
