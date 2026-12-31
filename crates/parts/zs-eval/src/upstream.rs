//! Silver labels from the CAD libraries: KiCad symbols with their footprints, and LibrePCB devices.

use crate::label::{Silver, class, family};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use zs_sexpr::{Sexpr, parse};

/// A library part that names a datasheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub url: String,
    pub silver: Silver,
}

/// Datasheet host to manufacturer slug (`data/eval/manufacturers.toml`).
pub struct Hosts(BTreeMap<String, String>);

impl Hosts {
    pub fn load(path: &Path) -> Result<Hosts, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        toml::from_str(&text)
            .map(Hosts)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn manufacturer(&self, url: &str) -> Option<&str> {
        let host = crate::net::host(url)?;
        self.0
            .iter()
            .filter(|(h, _)| host == **h || host.ends_with(&format!(".{h}")))
            .max_by_key(|(h, _)| h.len())
            .map(|(_, m)| m.as_str())
    }
}

/// Libraries whose symbols are generic: a datasheet there is an example, not the part's.
const GENERIC: &[&str] = &[
    "Device",
    "power",
    "Simulation_SPICE",
    "Graphic",
    "Mechanical",
    "Jumper",
    "Switch",
    "Auxiliary_Items",
];

fn read(path: &Path) -> Result<Sexpr, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    out.sort();
    out
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Every KiCad symbol with a known manufacturer's PDF as its datasheet, a footprint and named pins.
pub fn kicad(upstream: &Path, hosts: &Hosts) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut footprints: HashMap<String, Option<Footprint>> = HashMap::new();
    for dir in entries(&upstream.join("kicad-symbols")) {
        let lib = stem(&dir);
        if dir.extension().is_none_or(|e| e != "kicad_symdir")
            || GENERIC.contains(&lib.as_str())
            || lib.starts_with("Connector")
        {
            continue;
        }
        let symbols: BTreeMap<String, Sexpr> = entries(&dir)
            .iter()
            .filter_map(|p| read(p).ok())
            .flat_map(|f| f.all("symbol").cloned().collect::<Vec<_>>())
            .filter_map(|s| Some((s.arg(0)?.to_owned(), s)))
            .collect();
        for name in symbols.keys() {
            let prop = |p: &str| property(&symbols, name, p).unwrap_or_default();
            let url = prop("Datasheet");
            let (Some(manufacturer), footprint) = (hosts.manufacturer(&url), prop("Footprint")) else {
                continue;
            };
            let Some(fp) = footprints
                .entry(footprint.clone())
                .or_insert_with(|| kicad_footprint(upstream, &footprint))
            else {
                continue;
            };
            let pins = symbol_pins(&symbols, name);
            if let Some(mut silver) = silver(
                format!("kicad:{lib}/{name}"),
                manufacturer,
                &mpn_of_symbol(name),
                fp,
                pins,
            ) {
                // Diodes and bridges: the numbers are KiCad's convention, datasheets mark the cathode.
                if lib.starts_with("Diode") {
                    silver.pins.clear();
                }
                if silver.pins.is_empty() && silver.package.is_none() {
                    continue;
                }
                out.push(Candidate { url, silver });
            }
        }
    }
    out
}

/// `STM32F103C8Tx`, `MCP2515-xSO`: from the first lower-case x on, the symbol stands for several
/// orderable numbers.
fn mpn_of_symbol(name: &str) -> String {
    // `Inolux_IN-P55TATRGB`: some libraries put the maker in front.
    let name = match name.split_once('_') {
        Some((maker, rest))
            if maker.len() > 3 && maker[1..].chars().all(|c| c.is_ascii_lowercase()) && rest.len() > 3 =>
        {
            rest
        }
        _ => name,
    };
    let cut = name
        .char_indices()
        .skip(4)
        .find(|(_, c)| *c == 'x')
        .map_or(name.len(), |(i, _)| i);
    name[..cut].trim_end_matches(['-', '_']).to_owned()
}

/// A property of a symbol, its own or the one it `extends`.
fn property(symbols: &BTreeMap<String, Sexpr>, name: &str, prop: &str) -> Option<String> {
    let mut at = symbols.get(name)?;
    for _ in 0..8 {
        if let Some(v) = at
            .all("property")
            .find(|p| p.arg(0) == Some(prop))
            .and_then(|p| p.arg(1))
        {
            return Some(v.to_owned());
        }
        at = symbols.get(at.get("extends")?.arg(0)?)?;
    }
    None
}

/// `[number, name, alternates...]` of every pin, hidden ones too: they are terminals of the part.
fn symbol_pins(symbols: &BTreeMap<String, Sexpr>, name: &str) -> Vec<Vec<String>> {
    let mut at = symbols.get(name);
    for _ in 0..8 {
        match at.and_then(|s| s.get("extends")).and_then(|e| e.arg(0)) {
            Some(parent) => at = symbols.get(parent),
            None => break,
        }
    }
    let Some(root) = at else {
        return Vec::new();
    };
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for unit in root.all("symbol") {
        // `NAME_<unit>_<style>`: style 2 is the De Morgan drawing of the same pins.
        if unit
            .arg(0)
            .and_then(|n| n.rsplit('_').next())
            .is_some_and(|s| s == "2")
        {
            continue;
        }
        for pin in unit.all("pin") {
            let text = |h: &str| pin.get(h).and_then(|n| n.arg(0)).unwrap_or_default();
            let mut names = vec![text("name").to_owned()];
            names.extend(pin.all("alternate").filter_map(|a| a.arg(0).map(str::to_owned)));
            for n in stacked(text("number")) {
                let mut row = vec![n.clone()];
                row.extend(names.iter().cloned());
                out.entry(n).or_insert(row);
            }
        }
    }
    out.into_values().collect()
}

/// KiCad 9's stacked numbers `[1,3-5]` as single ones.
fn stacked(number: &str) -> Vec<String> {
    let Some(list) = number.strip_prefix('[').and_then(|n| n.strip_suffix(']')) else {
        return vec![number.to_owned()];
    };
    list.split(',')
        .flat_map(|part| match part.split_once('-') {
            Some((a, b)) => match (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                (Ok(a), Ok(b)) if a <= b => (a..=b).map(|n| n.to_string()).collect(),
                _ => vec![part.trim().to_owned()],
            },
            None => vec![part.trim().to_owned()],
        })
        .collect()
}

/// What a footprint says about the package.
#[derive(Clone, Debug, PartialEq)]
struct Footprint {
    name: String,
    /// Pad numbers without the exposed pad.
    pads: BTreeSet<String>,
    exposed: Option<String>,
    pitch: Option<f64>,
}

struct Pad {
    number: String,
    at: (f64, f64),
    area: f64,
}

fn kicad_footprint(upstream: &Path, reference: &str) -> Option<Footprint> {
    let (lib, name) = reference.split_once(':')?;
    let file = upstream
        .join("kicad-footprints")
        .join(format!("{lib}.pretty"))
        .join(format!("{name}.kicad_mod"));
    let fp = read(&file).ok()?;
    let pads = fp
        .all("pad")
        .filter(|p| p.arg(0).is_some_and(|n| !n.is_empty()))
        .filter_map(|p| {
            let (at, size) = (p.nums("at"), p.nums("size"));
            Some(Pad {
                number: p.arg(0)?.to_owned(),
                at: (*at.first()?, *at.get(1)?),
                area: size.first()? * size.get(1)?,
            })
        })
        .collect();
    footprint(name, pads)
}

fn footprint(name: &str, pads: Vec<Pad>) -> Option<Footprint> {
    let mut numbers: BTreeSet<String> = pads.iter().map(|p| p.number.clone()).collect();
    // The exposed pad takes the number after the last lead; vias and paste windows repeat it.
    let largest = pads.iter().max_by(|a, b| a.area.total_cmp(&b.area));
    let exposed = largest.filter(|_| name.contains("EP")).map(|p| p.number.clone());
    let exposed = exposed.or_else(|| {
        ["EP", "MP", "SH"]
            .iter()
            .find(|n| numbers.contains(**n))
            .map(|n| (*n).to_owned())
    });
    if let Some(e) = &exposed {
        numbers.remove(e);
    }
    if numbers.len() < 2 {
        return None;
    }
    let pitch =
        pitch(&pads, exposed.as_deref()).filter(|p| named_pitch(name).is_none_or(|n| (n - p).abs() < 0.011));
    Some(Footprint {
        name: name.to_owned(),
        pads: numbers,
        exposed,
        pitch,
    })
}

fn named_pitch(name: &str) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"_P(\d+(?:\.\d+)?)mm").expect("valid regex"))
        .captures(name)?[1]
        .parse()
        .ok()
}

/// The distance of neighbouring leads: the smallest step between consecutive numbers in a row. Three
/// leads on two sides (SOT-23) have no neighbours; their pitch is the step along the row.
fn pitch(pads: &[Pad], exposed: Option<&str>) -> Option<f64> {
    let mut at: BTreeMap<u32, (f64, f64)> = BTreeMap::new();
    for p in pads.iter().filter(|p| Some(p.number.as_str()) != exposed) {
        // A lead with several pads (a tab) keeps the first, the lead itself.
        at.entry(p.number.parse().ok()?).or_insert(p.at);
    }
    let round = |v: f64| (v * 1000.0).round() / 1000.0;
    if at.len() == 3 {
        let v: Vec<(f64, f64)> = at.values().copied().collect();
        for axis in [|p: &(f64, f64)| p.0, |p: &(f64, f64)| p.1] {
            let mut c: Vec<f64> = v.iter().map(axis).collect();
            c.sort_by(f64::total_cmp);
            let (a, b) = (c[1] - c[0], c[2] - c[1]);
            if a > 0.3 && (a - b).abs() < 0.02 {
                return Some(round(a));
            }
        }
        return None;
    }
    let steps = at.iter().filter_map(|(n, a)| {
        let b = at.get(&(n + 1))?;
        let (dx, dy) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        (dx.min(dy) < 0.01).then(|| dx.max(dy))
    });
    if at.len() < 4 {
        return None;
    }
    steps.filter(|d| *d > 0.2).min_by(f64::total_cmp).map(round)
}

/// The labels of a part, or none when symbol and footprint do not fit or the pins have no names.
fn silver(
    id: String,
    manufacturer: &str,
    mpn: &str,
    fp: &Footprint,
    pins: Vec<Vec<String>>,
) -> Option<Silver> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for mut row in pins {
        if Some(&row[0]) == fp.exposed.as_ref() {
            continue;
        }
        if !fp.pads.contains(&row[0]) {
            return None;
        }
        row = std::iter::once(row[0].clone())
            .chain(
                row[1..]
                    .iter()
                    .filter(|n| !n.is_empty() && *n != "~" && **n != row[0])
                    .cloned(),
            )
            .collect();
        if row.len() > 1 {
            rows.push(row);
        }
    }
    if rows.len() < 2 || rows.len() * 2 < fp.pads.len() {
        return None;
    }
    rows.sort_by_key(|r| (r[0].parse::<u32>().unwrap_or(u32::MAX), r[0].clone()));
    let terminals = fp.pads.len() as u32;
    // A name whose count is not the pads' (a package with leads left out) labels no package.
    let fits = class(&fp.name).is_none_or(|c| c.terminals == 0 || c.terminals == terminals);
    // `Converter_DCDC_TRACO_TMR`: a drawing of this one part, no package a datasheet would name, and
    // the distance of its pins is not a lead pitch.
    let package = (fits && family(Some(&fp.name)) != "other").then(|| fp.name.clone());
    Some(Silver {
        id,
        manufacturer: manufacturer.to_owned(),
        mpn: mpn.to_owned(),
        pitch: fp.pitch.filter(|_| package.is_some()),
        package,
        terminals,
        pins: rows,
    })
}

/// Every LibrePCB device with a datasheet resource of a known manufacturer.
pub fn librepcb(upstream: &Path, hosts: &Hosts) -> Vec<Candidate> {
    let root = upstream.join("LibrePCB_Base.lplib");
    let element = |kind: &str, id: &str, file: &str| read(&root.join(kind).join(id).join(file)).ok();
    entries(&root.join("dev"))
        .iter()
        .filter_map(|d| {
            let dev = read(&d.join("device.lp")).ok()?;
            let url = dev.get("resource")?.get("url")?.arg(0)?.to_owned();
            let manufacturer = hosts.manufacturer(&url)?;
            let package = element("pkg", dev.get("package")?.arg(0)?, "package.lp")?;
            let component = element("cmp", dev.get("component")?.arg(0)?, "component.lp")?;
            let named = |of: &Sexpr, kind: &str| -> HashMap<String, String> {
                of.all(kind)
                    .filter_map(|x| Some((x.arg(0)?.to_owned(), x.get("name")?.arg(0)?.to_owned())))
                    .collect()
            };
            let (pads, signals) = (named(&package, "pad"), named(&component, "signal"));
            let pins = dev
                .all("pad")
                .filter_map(|p| {
                    let number = pads.get(p.arg(0)?)?.clone();
                    let signal = signals.get(p.get("signal")?.arg(0)?)?;
                    Some(vec![number, signal.trim_start_matches('!').to_owned()])
                })
                .collect();
            let placed = package.get("footprint")?;
            let fp = footprint(
                package.get("name")?.arg(0)?,
                placed
                    .all("pad")
                    .filter_map(|p| {
                        let (at, size) = (p.nums("position"), p.nums("size"));
                        Some(Pad {
                            number: pads.get(p.get("package_pad")?.arg(0)?)?.clone(),
                            at: (*at.first()?, *at.get(1)?),
                            area: size.first()? * size.get(1)?,
                        })
                    })
                    .collect(),
            )?;
            let silver = silver(
                format!("librepcb:{}", dev.arg(0)?),
                manufacturer,
                dev.get("name")?.arg(0)?,
                &fp,
                pins,
            )?;
            Some(Candidate { url, silver })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pads(rows: &[(&str, f64, f64, f64)]) -> Vec<Pad> {
        rows.iter()
            .map(|(n, x, y, a)| Pad {
                number: (*n).to_owned(),
                at: (*x, *y),
                area: *a,
            })
            .collect()
    }

    #[test]
    fn pitch_and_exposed_pad_come_from_the_pads() {
        let fp = footprint(
            "SOIC-4-1EP_P1.27mm",
            pads(&[
                ("1", -2.0, 0.0, 1.0),
                ("2", -2.0, 1.27, 1.0),
                ("3", 2.0, 1.27, 1.0),
                ("4", 2.0, 0.0, 1.0),
                ("5", 0.0, 0.0, 9.0),
            ]),
        )
        .unwrap();
        assert_eq!((fp.pads.len(), fp.exposed.as_deref()), (4, Some("5")));
        assert_eq!(fp.pitch, Some(1.27));
        let sot = footprint(
            "SOT-23",
            pads(&[
                ("1", -1.0, -0.95, 1.0),
                ("2", -1.0, 0.95, 1.0),
                ("3", 1.0, 0.0, 1.0),
            ]),
        )
        .unwrap();
        assert_eq!(sot.pitch, Some(0.95));
    }

    #[test]
    fn a_pitch_that_contradicts_the_name_is_no_label() {
        let rows = [
            ("1", 0.0, 0.0, 1.0),
            ("2", 0.0, 0.5, 1.0),
            ("3", 3.0, 0.5, 1.0),
            ("4", 3.0, 0.0, 1.0),
        ];
        assert_eq!(footprint("X_P0.65mm", pads(&rows)).unwrap().pitch, None);
        assert_eq!(footprint("X_P0.5mm", pads(&rows)).unwrap().pitch, Some(0.5));
    }

    fn library(texts: &[&str]) -> BTreeMap<String, Sexpr> {
        texts
            .iter()
            .map(|t| {
                let s = parse(t).unwrap();
                (s.arg(0).unwrap().to_owned(), s)
            })
            .collect()
    }

    #[test]
    fn kicad_conventions() {
        let lib = library(&[
            r#"(symbol "BASE1" (property "Datasheet" "https://a") (property "Footprint" "P:F")
                (symbol "BASE1_1_1"
                  (pin input line (name "~{RESET}") (number "1") (alternate "PB5" bidirectional line))
                  (pin power_in line (hide yes) (name "GND") (number "[2,4-5]"))
                  (pin passive line (name "~") (number "3")))
                (symbol "BASE1_1_2" (pin input line (name "OTHER") (number "9"))))"#,
            r#"(symbol "CHILD" (extends "BASE1") (property "Datasheet" "https://b"))"#,
        ]);
        assert_eq!(property(&lib, "CHILD", "Datasheet").unwrap(), "https://b");
        assert_eq!(property(&lib, "CHILD", "Footprint").unwrap(), "P:F");
        let pins = symbol_pins(&lib, "CHILD");
        let row = |r: &[&str]| r.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            pins,
            vec![
                row(&["1", "~{RESET}", "PB5"]),
                row(&["2", "GND"]),
                row(&["3", "~"]),
                row(&["4", "GND"]),
                row(&["5", "GND"]),
            ]
        );
    }

    #[test]
    fn a_symbol_that_does_not_fit_its_footprint_has_no_labels() {
        let fp = Footprint {
            name: "SOIC-8_3.9x4.9mm_P1.27mm".into(),
            pads: ["1", "2", "3"].iter().map(|s| (*s).to_owned()).collect(),
            exposed: None,
            pitch: None,
        };
        let pin = |n: &str, name: &str| vec![n.to_owned(), name.to_owned()];
        let make = |pins| silver("x".into(), "m", "P1", &fp, pins);
        assert!(make(vec![pin("1", "A"), pin("7", "B")]).is_none());
        assert!(make(vec![pin("1", "~"), pin("2", "~"), pin("3", "C")]).is_none());
        let s = make(vec![pin("1", "A"), pin("2", "B"), pin("3", "~")]).unwrap();
        // Three pads under an eight-lead name: the name is not a label for this part.
        assert_eq!((s.package, s.terminals, s.pins.len()), (None, 3, 2));
    }

    #[test]
    fn symbol_names_lose_their_wildcards() {
        assert_eq!(mpn_of_symbol("STM32F103C8Tx"), "STM32F103C8T");
        assert_eq!(mpn_of_symbol("MCP2515-xSO"), "MCP2515");
        assert_eq!(mpn_of_symbol("NE555D"), "NE555D");
        assert_eq!(mpn_of_symbol("Inolux_IN-P55TATRGB"), "IN-P55TATRGB");
    }
}
