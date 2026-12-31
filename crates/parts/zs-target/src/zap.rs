//! Zap source: a part as a `component` with its limits, each with the page it comes from, and with the generator of `std`
//! in place of copper where that draws the outline (`docs/parts/22-designer.typ`, "What crosses the border").
//!
//! The symbol and the land pattern go through our KiCad writer and the importer of `zap-io`, so that a part from here and one
//! from KiCad's libraries become the same kind of module.

use crate::kicad::{symbol_item, symbol_library, write_footprint};
use crate::library::{Library, NamedPart, digest};
use crate::{
    Capabilities, Evidence, Fidelity, File, Loss, Method, PartBundle, Profile, Target, common_losses, fit,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use zap_base::world::Date;
use zap_io::kicad::library::{self as modules, Known, Land, Origin, PartPort};
use zap_io::kicad::names::string;
use zap_syntax::format::{FormatOptions, format_with};
use zs_ir::{Facts, Footprint, Package, PinType, Rated, natural};

mod number;
#[cfg(test)]
mod tests;

use number::{dimension, quantity};

/// The source as `provenance` names it.
pub const SOURCE: &str = "zapsourcing";
/// How much of a line of a datasheet a reason quotes.
const WORDS: usize = 80;

pub struct ZapTarget;

impl Target for ZapTarget {
    fn id(&self) -> &'static str {
        "zap"
    }
    fn label(&self) -> &'static str {
        "ZapDesigner"
    }
    fn format(&self) -> &'static str {
        "Zap 0.4"
    }
    fn evidence(&self) -> Vec<Evidence> {
        vec![
            Evidence::new(Method::Tool, "zap-syntax parses and formats every module"),
            Evidence::new(Method::Golden, "the reference parts"),
        ]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            custom_pads: true,
            alternate_pins: false,
            parametric: true,
            models: vec!["step".into()],
        }
    }
    fn plan(&self, part: &PartBundle, profile: &Profile) -> Fidelity {
        let mut f = common_losses(part, "Zap");
        if generator(part).is_some() {
            f.losses.retain(|l| l.code != "parametric");
        }
        if part.symbol.is_some() {
            f.losses
                .extend(emitted(&Library::single(part, profile), profile).losses);
        }
        f
    }
    fn write_library(&self, library: &Library, profile: &Profile) -> Vec<File> {
        emitted(library, profile).files
    }
}

#[derive(Default)]
struct Emitted {
    files: Vec<File>,
    losses: Vec<Loss>,
}

impl Emitted {
    fn lose(&mut self, code: &str, element: &str, reason: String) {
        self.losses.push(Loss {
            code: code.into(),
            element: element.into(),
            reason,
        });
    }

    fn module(&mut self, module: modules::Module) {
        for loss in &module.losses {
            self.lose(loss.kind, &module.name, loss.message.clone());
        }
        for mismatch in &module.mismatches {
            self.lose("mismatch", &module.name, mismatch.clone());
        }
        // The formatter reads the text first: what it does not take is no Zap source and is not handed out.
        match format_with(&module.text, &FormatOptions::default()) {
            Some(text) => self.files.push(File {
                path: format!("src/{}.zap", modules::file_name(&module.name)),
                media_type: "text/x-zap".into(),
                bytes: text.into_bytes(),
            }),
            None => self.lose(
                "zap_source",
                &module.name,
                "the text made of it is no Zap source".into(),
            ),
        }
    }
}

/// A name nobody of `taken` has, in any case of letters.
fn fresh(name: String, taken: &mut BTreeSet<String>) -> String {
    let mut candidate = name.clone();
    let mut n = 2;
    while !taken.insert(candidate.to_lowercase()) {
        candidate = format!("{name}_{n}");
        n += 1;
    }
    candidate
}

fn component_name(part: &NamedPart) -> String {
    let record = &part.part.record;
    let has_maker = part.name != record.mpn && part.name.starts_with(&record.mpn);
    if part.part.facts.shared_number && !has_maker && !record.manufacturer.is_empty() {
        modules::type_name(&format!("{}_{}", part.name, record.manufacturer))
    } else {
        modules::type_name(&part.name)
    }
}

fn origin(part: &PartBundle, id: &str, text: &str) -> Option<Origin> {
    Some(Origin {
        source: SOURCE.into(),
        id: id.into(),
        url: part.record.datasheet.clone().unwrap_or_default(),
        licence: match part.record.licence.as_str() {
            "" => "unknown".into(),
            licence => licence.into(),
        },
        fetched: Date::parse(&part.facts.day)
            .or_else(|_| Date::new(1970, 1, 1))
            .ok()?,
        hash: format!("sha256:{}", digest(text.as_bytes())),
    })
}

fn emitted(library: &Library, profile: &Profile) -> Emitted {
    let mut out = Emitted::default();
    let mut taken = BTreeSet::new();
    let mut lands: BTreeMap<usize, String> = BTreeMap::new();
    let mut index = Vec::new();
    for named in &library.parts {
        let name = fresh(component_name(named), &mut taken);
        let part = on_pads(&named.part);
        let own_package = generator(&part);
        let footprint = named
            .footprint
            .and_then(|i| Some((i, library.footprints.get(i)?)));
        let land = footprint.map(|(i, fp)| {
            let mut fp = fp.clone();
            let models = named.models.iter().filter_map(|m| library.models.get(*m));
            fp.models = models.map(|(name, _)| name.clone()).collect();
            (i, write_footprint(&fp, None))
        });
        let read = land
            .as_ref()
            .and_then(|(i, text)| match modules::footprint(text) {
                Ok((footprint, _)) => Some((*i, text, footprint)),
                Err(e) => {
                    out.lose("footprint", &name, e.to_string());
                    None
                }
            });
        let mut land_name = String::new();
        if let (Some((i, text, _)), None) = (&read, &own_package) {
            land_name = match lands.get(i) {
                Some(name) => name.clone(),
                None => {
                    let of = &library.footprints[*i].name;
                    let new = fresh(format!("{}_Package", modules::type_name(of)), &mut taken);
                    let model = named.models.first().and_then(|m| library.models.get(*m));
                    let model = model.filter(|(name, _)| is_step(name));
                    let path = model.map(|(name, _)| format!("/models/{name}"));
                    let module = origin(&part, of, text)
                        .map(|origin| modules::package(&new, text, &origin, path.as_deref(), true));
                    match module {
                        Some(Ok(module)) => {
                            if let Some((name, bytes)) = model.filter(|_| module.text.contains("body(step("))
                            {
                                out.files.push(File {
                                    path: format!("models/{name}"),
                                    media_type: "model/step".into(),
                                    bytes: bytes.clone(),
                                });
                            }
                            out.module(module);
                        }
                        Some(Err(e)) => out.lose("footprint", &new, e.to_string()),
                        None => {}
                    }
                    lands.insert(*i, new.clone());
                    new
                }
            };
        }
        let Some(symbol) = &part.symbol else { continue };
        let item = symbol_item(&name, symbol, &part.record, None, profile);
        let text = symbol_library(vec![item]);
        let Some(origin) = origin(&part, &part.facts.id, &facts_text(&part, &text)) else {
            continue;
        };
        let land = read.as_ref().map(|(_, _, footprint)| Land {
            name: &land_name,
            footprint,
        });
        let knowing = |ports: &[PartPort]| {
            let model = model(&part.facts, ports);
            Known {
                package: own_package.clone(),
                symbol: standard_symbol(&part.facts.category, ports).map(str::to_owned),
                models: model.iter().map(|(name, _)| *name).collect(),
                statements: statements(&part.facts, ports, model.as_ref().map(|(_, text)| text.as_str())),
            }
        };
        match modules::known_part(&name, &[(&name, &text)], &origin, land, &knowing) {
            Ok(module) => {
                let before = out.files.len();
                out.module(module);
                if let Some(file) = out.files.get(before) {
                    index.push(listed(&part, &file.path));
                }
            }
            Err(e) => out.lose("symbol", &name, e.to_string()),
        }
    }
    if !index.is_empty() {
        let index = serde_json::json!({ "format": 1, "parts": index });
        out.files.push(File {
            path: "index.json".into(),
            media_type: "application/json".into(),
            bytes: format!("{index:#}\n").into_bytes(),
        });
    }
    // Two land patterns may show one model.
    out.files.sort_by(|a, b| a.path.cmp(&b.path));
    out.files.dedup_by(|a, b| a.path == b.path);
    out
}

/// A line of the index that a search reads (`zap_build::library::zapsourcing`).
fn listed(part: &PartBundle, file: &str) -> serde_json::Value {
    let record = &part.record;
    let codes = record.orderables.iter().map(|(_, code)| code.as_str());
    let words: Vec<&str> = codes
        .chain([part.facts.id.as_str(), record.value.as_str()])
        .collect();
    let pads: BTreeSet<String> = part
        .symbol
        .iter()
        .flat_map(|s| s.pins())
        .flat_map(|p| part.pads_of(p))
        .collect();
    serde_json::json!({
        "id": part.facts.id,
        "file": file,
        "mpn": record.mpn,
        "manufacturer": record.manufacturer,
        "description": record.description,
        "keywords": words.join(" "),
        "package": record.package.clone().unwrap_or_default(),
        "pads": pads.len(),
    })
}
fn is_step(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(".step") || name.ends_with(".stp")
}

/// What the hash of a part is of: everything that goes into its module but the day.
fn facts_text(part: &PartBundle, symbol: &str) -> String {
    let facts = Facts {
        day: String::new(),
        ..part.facts.clone()
    };
    format!("{symbol}{facts:?}")
}

/// The part with the pads of its pin map in place of the pin numbers, as KiCad writes several: `[1,3]`.
fn on_pads(part: &PartBundle) -> PartBundle {
    let mut out = fit::fitted(part);
    let mut pads: Vec<Vec<String>> = out
        .symbol
        .iter()
        .flat_map(|s| s.pins())
        .map(|p| out.pads_of(p))
        .collect();
    // The middle lead of a SOT-223 and its tab are one piece of metal, also where the pin table names only the lead.
    let is_tab = |p: &Package| p.family == "sot-tab" && p.terminals == 4 && p.outline.ends_with("_tab4");
    if out.facts.package.as_ref().is_some_and(is_tab) && !pads.iter().flatten().any(|n| n == "4") {
        for of in pads.iter_mut().filter(|of| **of == ["2"]) {
            of.push("4".into());
        }
    }
    let is_diode = is_diode(&out.facts.category) && out.symbol.iter().flat_map(|s| s.pins()).count() == 2;
    let mut pads = pads.into_iter();
    for pin in out
        .symbol
        .iter_mut()
        .flat_map(|s| &mut s.units)
        .flat_map(|u| &mut u.pins)
    {
        if let Some(name) = diode_pin(&pin.name).filter(|_| is_diode) {
            // A table of a diode has no directions: what it seems to say is a guess.
            pin.name = name.into();
            pin.pin_type = PinType::Passive;
        }
        let Some(pads) = pads.next() else { break };
        pin.number = match &pads[..] {
            [] => continue,
            [one] => one.clone(),
            all => format!("[{}]", all.join(",")),
        };
    }
    out
}

/// Whether a category is that of diodes with an anode and a cathode.
fn is_diode(category: &str) -> bool {
    let category = category.to_lowercase();
    let words = ["diode", "rectifier", "light emitting", "tvs"];
    words.iter().any(|w| category.contains(w))
}

/// The name that `std` gives the pin of a diode.
fn diode_pin(name: &str) -> Option<&'static str> {
    match name.to_lowercase().as_str() {
        "a" | "anode" => Some("anode"),
        "k" | "c" | "cathode" => Some("cathode"),
        _ => None,
    }
}

/// The symbol of `std` for a part of this kind with these pins.
fn standard_symbol(category: &str, ports: &[PartPort]) -> Option<&'static str> {
    let category = category.to_lowercase();
    let is = |word: &str| category.contains(word);
    let has = |names: &[&str]| {
        ports.len() == names.len() && names.iter().all(|n| ports.iter().any(|p| p.name == *n))
    };
    let is_two = ports.len() == 2;
    Some(if has(&["anode", "cathode"]) {
        match () {
            () if is("light emitting") => "Led",
            () if is("schottky") => "Schottky",
            () if is("zener") => "Zener",
            () if is("tvs") => "Tvs",
            () if is("diode") || is("rectifier") => "Diode",
            () => return None,
        }
    } else if is("crystal") && has(&["a", "b"]) {
        "Crystal"
    } else if is("crystal") && has(&["a", "b", "gnd"]) {
        "CrystalCase"
    } else if is("array") || is("network") || !is_two {
        return None;
    } else if is("resistor") {
        "Resistor"
    } else if is("ferrite") {
        "Ferrite"
    } else if is("inductor") {
        "Inductor"
    } else if is("capacitor")
        && ["tantalum", "electrolytic", "polymer", "polari"]
            .iter()
            .all(|w| !is(w))
    {
        "Capacitor"
    } else {
        return None;
    })
}

/// The generator of `std` that draws the outline of a part, as an expression of the type `Package`; `None` where none does, or
/// where its pads are not those of the pins.
fn generator(part: &PartBundle) -> Option<String> {
    let package = part.facts.package.as_ref()?;
    let (call, count) = drawn_by(package, &part.record.reference)?;
    let is_pad = |n: &String| n.parse::<u32>().is_ok_and(|n| (1..=count).contains(&n));
    let fits = |fp: &Footprint| fp.terminals().iter().all(is_pad);
    let symbol = part.symbol.as_ref()?;
    let pins_fit = symbol.pins().all(|p| part.pads_of(p).iter().all(is_pad));
    (pins_fit && part.footprint.as_ref().is_none_or(fits)).then_some(call)
}

/// The package of `std` that draws a package, as a call, and how many pads it has. `reference` is the letter of the part:
/// resistors and beads have thinner bodies than capacitors.
pub fn drawn_by(p: &Package, reference: &str) -> Option<(String, u32)> {
    let call = p.std.clone()?;
    let call = match call.strip_prefix("ChipCap(") {
        Some(size) if matches!(reference, "R" | "FB") => format!("Chip({size}"),
        _ => call,
    };
    Some((call, p.terminals))
}

fn squeezed(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(WORDS) {
        Some((at, _)) => format!("{}..", text[..at].trim_end()),
        None => text,
    }
}

/// What a value rests on, for `because`.
fn because(r: &Rated) -> String {
    let text = match r.page {
        Some(page) => format!("ds page {page}: {}", squeezed(&r.words)),
        None => r.sources.join(", "),
    };
    let text = text.trim_end_matches([':', ' ']);
    if r.conditions.is_empty() {
        return text.to_owned();
    }
    let conditions = r.conditions.iter();
    let all: Vec<String> = conditions
        .map(|(n, v)| format!("{} {v}", n.replace('_', " ")))
        .collect();
    // In front, for what follows the page has to be words that stand on it (`zap datasheet check`).
    format!("at {}, {text}", all.join(", "))
}

/// A value as a set. A typical or nominal value without its tolerance is no limit, and says so.
fn set(r: &Rated) -> Option<String> {
    let q = |v: f64| quantity(v, &r.unit);
    Some(match (r.value, r.min, r.max) {
        (Some(v), _, _) => format!("Range {{ nominal: {} }}", q(v)?),
        (None, Some(a), Some(b)) if a == b => q(a)?,
        (None, Some(a), Some(b)) => format!("{} .. {}", q(a)?, q(b)?),
        (None, Some(a), None) => format!(">= {}", q(a)?),
        (None, None, Some(b)) => format!("<= {}", q(b)?),
        (None, None, None) => return None,
    })
}

/// The upper end of a value.
fn top(r: &Rated) -> Option<String> {
    quantity(r.max?, &r.unit)
}

fn commented(lines: impl Iterator<Item = String>, out: &mut String) {
    for line in lines {
        let _ = writeln!(
            out,
            "  // {}",
            line.split_whitespace().collect::<Vec<_>>().join(" ")
        );
    }
}

/// The current that a value was measured at, as a literal: `1 A` is `1A`.
fn measured_at(r: &Rated) -> Option<String> {
    let (_, text) = r.conditions.iter().find(|(name, _)| name == "forward_current")?;
    let text: String = text.split_whitespace().collect();
    let digits = text.trim_end_matches(|c: char| !c.is_ascii_digit());
    let is_number = digits.parse::<f64>().is_ok_and(|v| v > 0.0);
    let unit = &text[digits.len()..];
    (is_number && matches!(unit, "A" | "mA" | "µA")).then_some(text)
}

/// What the part does, as the fact of `std::model` that the rules, the operating point and the simulation judge a part of
/// `std` by: its name and the call. Only for a part whose pins and values leave no doubt.
fn model(facts: &Facts, ports: &[PartPort]) -> Option<(&'static str, String)> {
    let named = |property: &str| facts.values.iter().find(|r| r.property == property);
    let one = |meaning: &str| {
        let mut all = ports.iter().filter(|p| p.meaning == Some(meaning));
        all.next()
            .filter(|_| all.next().is_none())
            .map(|p| p.name.as_str())
    };
    let category = facts.category.to_lowercase();
    if category.contains("linear") && category.contains("ldo") {
        let (input, output, ground) = (one("SupplyIn")?, one("Supply")?, one("Return")?);
        let voltage = set(named("output_voltage.nominal")?)?;
        let limit = set(named("output_current.recommended")?)?;
        // Nothing is said of what is not known, and a proof that needs it stays open.
        let or =
            |property: &str, open: &str| named(property).and_then(set).unwrap_or_else(|| open.to_owned());
        let dropout = or("dropout_voltage.typical", ">= 0V");
        let quiescent = or("supply_current.guaranteed", ">= 0A");
        let call = format!(
            "regulates({input}, {output}, {ground}, voltage: {voltage}, quiescent: {quiescent}, dropout: {dropout}, limit: {limit})"
        );
        return Some(("regulates", call));
    }
    let has = |name: &str| ports.iter().any(|p| p.name == name);
    if ports.len() == 2 && has("anode") && has("cathode") && is_diode(&category) && !category.contains("tvs")
    {
        if let Some(zener) = named("zener_voltage.guaranteed").or_else(|| named("zener_voltage.nominal")) {
            return Some((
                "rectifies",
                format!("rectifies(anode, cathode, breakdown: {})", set(zener)?),
            ));
        }
        // Without its forward voltage it would be judged as a small silicon junction, which it need not be.
        let forward = named("forward_voltage.guaranteed").or_else(|| named("forward_voltage.typical"))?;
        let (at, forward) = (measured_at(forward)?, set(forward)?);
        let reverse = named("reverse_voltage.abs_max").and_then(|r| quantity(r.max?, &r.unit));
        let breakdown = reverse.map_or(String::new(), |volts| format!(", breakdown: >= {volts}"));
        return Some((
            "rectifies",
            format!("rectifies(anode, cathode, forward: {forward}, at: {at}{breakdown})"),
        ));
    }
    None
}
/// The ports that the words of a datasheet name: `V DD` and `AVDD, DVDD`, but `VDD` not in `Vdd_IO`.
fn named_in<'p>(words: &str, ports: &[&'p PartPort]) -> Vec<&'p PartPort> {
    let plain = |t: &str| t.replace('_', "").to_lowercase();
    let tokens: Vec<String> = words
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|t| !t.is_empty())
        .map(plain)
        .collect();
    let mut found: Vec<&PartPort> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        // An index stands apart from its letter, so a name may be up to three words; the longest one counts.
        let longest = (1..=3.min(tokens.len() - at)).rev().find_map(|n| {
            let word = tokens[at..at + n].concat();
            let port = ports
                .iter()
                .find(|p| plain(&p.name) == word && word.contains('v') && word.len() > 2)?;
            Some((n, *port))
        });
        match longest {
            Some((n, port)) => {
                at += n;
                if !found.iter().any(|f| f.name == port.name) {
                    found.push(port);
                }
            }
            None => at += 1,
        }
    }
    found
}

/// The rails of a part with a positive and a negative supply (`V+`, `V-`), whose sheet rates the voltage between them.
fn rails<'p>(inputs: &[&'p PartPort]) -> Option<(&'p PartPort, &'p PartPort)> {
    let named = |name: &str| inputs.iter().copied().find(|p| p.name == name);
    (inputs.len() == 2).then(|| Some((named("v_p")?, named("v_n")?)))?
}

/// The limits and values of a part on its ports.
fn statements(facts: &Facts, ports: &[PartPort], model: Option<&str>) -> String {
    let named = |property: &str| facts.values.iter().find(|r| r.property == property);
    let all_of =
        |meaning: &str| -> Vec<&PartPort> { ports.iter().filter(|p| p.meaning == Some(meaning)).collect() };
    let (inputs, outputs) = (all_of("SupplyIn"), all_of("Supply"));
    let mut out = String::new();
    let mut left_out = facts.left_out.clone();
    let mut placed: BTreeSet<&str> = BTreeSet::new();
    let mut supply: Vec<&Rated> = Vec::new();

    for (property, level) in [
        ("supply_voltage.abs_max", ", level: abs_max"),
        ("supply_voltage.recommended", ""),
    ] {
        let Some(rated) = named(property) else { continue };
        let Some(set) = set(rated) else { continue };
        placed.insert(property);
        match &inputs[..] {
            [vin] => {
                supply.push(rated);
                let _ = writeln!(
                    out,
                    "  require({}, voltage: {set}{level}, because: {})",
                    vin.name,
                    string(&because(rated))
                );
            }
            all if !named_in(&rated.words, all).is_empty() => {
                supply.push(rated);
                for port in named_in(&rated.words, all) {
                    let _ = writeln!(
                        out,
                        "  require({}, voltage: {set}{level}, because: {})",
                        port.name,
                        string(&because(rated))
                    );
                }
            }
            // With one rail at ground or beyond it, neither can be further from it than both are apart. The least
            // voltage between them says nothing about one.
            all if let (Some((plus, minus)), Some(top)) = (rails(all), top(rated)) => {
                supply.push(rated);
                for (port, set) in [(plus, format!("<= {top}")), (minus, format!(">= -{top}"))] {
                    let _ = writeln!(
                        out,
                        "  require({}, voltage: {set}{level}, because: {})",
                        port.name,
                        string(&because(rated))
                    );
                }
            }
            all => left_out.push(format!(
                "{property} {set}: {}",
                match all {
                    [] => "no pin is known to be the supply".to_owned(),
                    all => {
                        let names: Vec<&str> = all.iter().map(|p| p.name.as_str()).collect();
                        format!("which of {} it is of is not known", names.join(", "))
                    }
                }
            )),
        }
    }
    if let ([vout], Some(voltage)) = (&outputs[..], named("output_voltage.nominal"))
        && let Some(volts) = set(voltage)
    {
        placed.insert("output_voltage.nominal");
        let current = named("output_current.recommended").and_then(|c| Some((c, set(c)?)));
        let mut why = because(voltage);
        let mut bounds = format!("voltage: {volts}");
        if let Some((rated, amperes)) = current {
            placed.insert("output_current.recommended");
            let _ = write!(bounds, ", current: {amperes}");
            let more = because(rated);
            if more != why {
                let _ = write!(why, "; {more}");
            }
        }
        let _ = writeln!(
            out,
            "  provide({}, {bounds}, because: {})",
            vout.name,
            string(&why)
        );
    }

    if let Some(model) = model {
        let _ = writeln!(out, "  {model}");
    }

    let mut values = String::new();
    let mut plain = Vec::new();
    let ports: BTreeSet<&str> = ports.iter().map(|p| p.name.as_str()).collect();
    // The land pattern has the lengths; nobody checks a design against them.
    let others = facts.values.iter().filter(|r| r.unit != "m");
    for rated in others.filter(|r| !placed.contains(r.property.as_str())) {
        let name = rated.property.replace('.', "_");
        match (dimension(&rated.unit), set(rated)) {
            (Some(dimension), Some(set)) if !ports.contains(name.as_str()) => {
                let _ = writeln!(
                    values,
                    "  out {name}: {dimension} = {set} because {}",
                    string(&because(rated))
                );
            }
            _ => plain.push(format!(
                "{}: {} ({})",
                rated.property,
                stated(rated),
                because(rated)
            )),
        }
    }
    if !values.is_empty() {
        let _ = write!(out, "\n{values}");
    }
    if !plain.is_empty() {
        out.push_str("\n  // Also known, in units or of a kind that no statement here takes:\n");
        commented(plain.into_iter(), &mut out);
    }
    if !left_out.is_empty() {
        left_out.sort_by(|a, b| natural(a, b));
        out.push_str("\n  // Left out, look it up before you rely on it:\n");
        commented(left_out.into_iter(), &mut out);
    }
    let _ = writeln!(out, "\n  limits({})", knowledge(facts, &supply, inputs.len()));
    out
}

/// Where the limits come from. Only the maker's document makes them `datasheet`, and only where the supply pin has some.
fn knowledge(facts: &Facts, supply: &[&Rated], inputs: usize) -> String {
    let relevant: Vec<&Rated> = match inputs {
        0 => facts
            .values
            .iter()
            .filter(|r| r.page.is_some() && is_limit(r))
            .collect(),
        _ => supply.to_vec(),
    };
    let pages: BTreeSet<u32> = relevant.iter().filter_map(|r| r.page).collect();
    if !pages.is_empty() {
        let list: Vec<String> = pages.iter().map(u32::to_string).collect();
        let word = if pages.len() == 1 { "page" } else { "pages" };
        return format!("datasheet({})", string(&format!("ds {word} {}", list.join(", "))));
    }
    match relevant.first() {
        Some(rated) => format!("catalogue({})", string(&rated.sources.join(", "))),
        None => "unknown".into(),
    }
}

/// Whether a value bounds what a pin bears: a voltage, a current or a power, and no typical one.
fn is_limit(r: &Rated) -> bool {
    matches!(r.unit.as_str(), "V" | "A" | "W") && (r.min.is_some() || r.max.is_some())
}
/// A value for people, where the language has no unit for it.
fn stated(r: &Rated) -> String {
    let unit = &r.unit;
    match (r.value, r.min, r.max) {
        (Some(v), _, _) => format!("{v} {unit}"),
        (None, Some(a), Some(b)) => format!("{a} to {b} {unit}"),
        (None, Some(a), None) => format!("from {a} {unit}"),
        (None, None, Some(b)) => format!("up to {b} {unit}"),
        (None, None, None) => "no value".into(),
    }
}
