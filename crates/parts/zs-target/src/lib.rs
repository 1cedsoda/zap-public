//! Targets (`docs/parts/16-targets.typ`): one adapter per consumer and format version over the neutral artifacts
//! of `zs-ir`. Each reports what it could not carry ([`Fidelity`]); a profile may forbid a loss, and then
//! the emission is refused instead of silently degraded. The format codecs live here too, because KiCad
//! is both a source and a target and its round trip proves the IR.

pub mod eagle;
pub mod easyeda;
mod fit;
pub mod kicad;
pub mod library;
pub mod librepcb;
pub mod svg;
pub mod web;
pub mod zap;

use library::Library;
use serde::{Deserialize, Serialize};
use zs_ir::{Body, BodyShape, Facts, Footprint, PartRecord, Pin, PinMap, Symbol, natural};

/// Everything a target may need about one part.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PartBundle {
    pub record: PartRecord,
    pub footprint: Option<Footprint>,
    pub symbol: Option<Symbol>,
    pub body: Option<Body>,
    pub pin_map: Option<PinMap>,
    #[serde(default)]
    pub facts: Facts,
    /// 3D model bytes by file name, when the body is a model and the target embeds or ships files.
    #[serde(skip)]
    pub model_files: Vec<(String, Vec<u8>)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    /// `ipc` (IPC-7351 style names) or `mpn` (the part number as the name).
    pub naming: String,
    /// Field name for the LCSC code, as JLCPCB's tools read it.
    pub lcsc_field: String,
    /// Losses (by `Loss::code`) that refuse the emission.
    pub forbid: Vec<String>,
    pub library: String,
}

impl Default for Profile {
    fn default() -> Profile {
        Profile {
            naming: "mpn".into(),
            lcsc_field: "LCSC".into(),
            forbid: vec![],
            library: "ZapSourcing".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Loss {
    pub code: String,
    pub element: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fidelity {
    pub losses: Vec<Loss>,
}

impl Fidelity {
    pub fn lose(&mut self, code: &str, element: &str, reason: &str) {
        self.losses.push(Loss {
            code: code.into(),
            element: element.into(),
            reason: reason.into(),
        });
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub media_type: String,
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Emission {
    pub target: String,
    pub format: String,
    pub files: Vec<File>,
    pub fidelity: Fidelity,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refusal {
    pub reason: String,
    pub losses: Vec<Loss>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Capabilities {
    pub custom_pads: bool,
    pub alternate_pins: bool,
    pub parametric: bool,
    pub models: Vec<String>,
}

/// What a format was checked with. Only a tool that opened a file, or a schema its vendor published, makes
/// it more than experimental: our own reader shares our misunderstandings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// The format's own tool opened the files.
    Tool,
    /// The files are valid against the vendor's schema.
    Schema,
    /// Another vendor's importer read the files.
    Importer,
    RoundTrip,
    Golden,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub method: Method,
    pub with: String,
}

impl Evidence {
    pub fn new(method: Method, with: &str) -> Evidence {
        Evidence {
            method,
            with: with.into(),
        }
    }
}

/// What a download menu needs to know about a target.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Descriptor {
    pub id: String,
    pub label: String,
    pub format: String,
    pub experimental: bool,
    pub evidence: Vec<Evidence>,
    pub capabilities: Capabilities,
}

pub trait Target {
    fn id(&self) -> &'static str;
    /// The tool's name as users know it.
    fn label(&self) -> &'static str;
    fn format(&self) -> &'static str;
    fn evidence(&self) -> Vec<Evidence>;
    fn capabilities(&self) -> Capabilities;
    fn plan(&self, part: &PartBundle, profile: &Profile) -> Fidelity;
    fn write_library(&self, library: &Library, profile: &Profile) -> Vec<File>;

    fn write(&self, part: &PartBundle, profile: &Profile) -> Vec<File> {
        self.write_library(&Library::single(part, profile), profile)
    }

    fn descriptor(&self) -> Descriptor {
        let evidence = self.evidence();
        Descriptor {
            id: self.id().into(),
            label: self.label().into(),
            format: self.format().into(),
            experimental: !evidence
                .iter()
                .any(|e| matches!(e.method, Method::Tool | Method::Schema)),
            evidence,
            capabilities: self.capabilities(),
        }
    }

    /// The losses, or a refusal when the profile forbids one of them.
    fn check(&self, part: &PartBundle, profile: &Profile) -> Result<Fidelity, Refusal> {
        let fidelity = self.plan(part, profile);
        let forbidden: Vec<Loss> = fidelity
            .losses
            .iter()
            .filter(|l| profile.forbid.contains(&l.code))
            .cloned()
            .collect();
        if forbidden.is_empty() {
            Ok(fidelity)
        } else {
            Err(Refusal {
                reason: "the profile forbids these losses".into(),
                losses: forbidden,
            })
        }
    }

    fn emit(&self, part: &PartBundle, profile: &Profile) -> Result<Emission, Refusal> {
        let fidelity = self.check(part, profile)?;
        Ok(Emission {
            target: self.id().into(),
            format: self.format().into(),
            files: self.write(part, profile),
            fidelity,
        })
    }
}

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![
        Box::new(web::Web),
        Box::new(zap::ZapTarget),
        Box::new(kicad::KicadTarget),
        Box::new(eagle::EagleTarget),
        Box::new(librepcb::LibrePcbTarget),
        Box::new(easyeda::EasyEdaTarget),
    ]
}

impl PartBundle {
    /// The pads a symbol pin connects to: the pin map's, else the pads with the pin's number.
    pub fn pads_of(&self, pin: &Pin) -> Vec<String> {
        let has = |n: &String| {
            self.footprint
                .as_ref()
                .is_none_or(|f| f.copper_pads().any(|p| p.number == *n))
        };
        let mapped = self
            .pin_map
            .as_ref()
            .and_then(|m| m.entries.iter().find(|e| e.pin == pin.number))
            .map(|e| e.pads.clone())
            .unwrap_or_else(|| vec![pin.number.clone()]);
        let mut pads: Vec<String> = mapped.into_iter().filter(has).collect();
        pads.sort_by(|a, b| natural(a, b));
        pads.dedup();
        pads
    }

    /// The reference prefix without KiCad's `#` for virtual parts.
    pub(crate) fn prefix(&self) -> String {
        let own = self.symbol.as_ref().map_or("", |s| s.reference.as_str());
        let p = if own.is_empty() {
            &self.record.reference
        } else {
            own
        };
        let p: String = p.chars().filter(char::is_ascii_alphabetic).collect();
        if p.is_empty() { "U".into() } else { p }
    }

    /// Name and value of the record's fields, in the order targets write them.
    pub(crate) fn fields(&self, profile: &Profile) -> Vec<(String, String)> {
        let r = &self.record;
        let mut v = vec![
            ("MPN".to_owned(), r.mpn.clone()),
            ("Manufacturer".to_owned(), r.manufacturer.clone()),
            ("Datasheet".to_owned(), r.datasheet.clone().unwrap_or_default()),
        ];
        for (dist, code) in &r.orderables {
            let name = if dist == "lcsc" || dist == "jlcpcb" {
                profile.lcsc_field.clone()
            } else {
                dist.clone()
            };
            v.push((name, code.clone()));
        }
        v.push(("Licence".to_owned(), r.licence.clone()));
        v.retain(|(n, x)| !n.is_empty() && !x.is_empty());
        let mut seen = std::collections::BTreeSet::new();
        v.retain(|(n, _)| seen.insert(n.to_uppercase()));
        v
    }
}

/// Losses every file format shares: what is missing from the part, and what only a generator knows.
pub(crate) fn common_losses(part: &PartBundle, tool: &str) -> Fidelity {
    let mut f = Fidelity::default();
    let mpn = &part.record.mpn;
    match &part.footprint {
        None => f.lose("no_footprint", mpn, "no footprint available"),
        Some(fp) if fp.generator.is_some() => f.lose(
            "parametric",
            &fp.name,
            &format!("{tool} footprints are fixed geometry; the generator parameters are not kept"),
        ),
        _ => {}
    }
    if part.symbol.is_none() {
        f.lose("no_symbol", mpn, "no symbol available");
    }
    if let Some(b) = &part.body {
        if b.degraded {
            f.lose(
                "degraded_body",
                mpn,
                &format!("the body is a primitive; {tool} gets no 3D model file"),
            );
        }
        let moved = b.offset != [0.0; 3] || b.rotation != [0.0; 3] || b.scale != [1.0; 3];
        if moved && matches!(b.shape, BodyShape::Model { .. }) {
            f.lose(
                "model_transform",
                mpn,
                "the 3D model is linked without its offset, rotation and scale",
            );
        }
    }
    f
}

pub(crate) fn stacked_loss(part: &PartBundle, tool: &str, f: &mut Fidelity) {
    if fit::has_stacked_pins(part) {
        f.lose(
            "stacked_pins",
            part.symbol.as_ref().map_or("", |s| s.name.as_str()),
            &format!("pins drawn at one point become one {tool} pin with several pads"),
        );
    }
}
/// Losses of tools whose pins have one function and whose symbols have one body.
pub(crate) fn plain_pin_losses(part: &PartBundle, tool: &str, f: &mut Fidelity) {
    let Some(s) = &part.symbol else { return };
    if s.pins().any(|p| !p.alternates.is_empty()) {
        f.lose(
            "alternate_pins",
            &s.name,
            &format!("{tool} pins have one function; the alternates are dropped"),
        );
    }
    if s.units.iter().any(|u| u.alternate_body.is_some()) {
        f.lose(
            "de_morgan",
            &s.name,
            &format!("the De Morgan body is not written for {tool}"),
        );
    }
    if s.pins().any(|p| p.hidden) {
        f.lose(
            "hidden_pins",
            &s.name,
            &format!("{tool} has no hidden pins; they are drawn"),
        );
    }
    if s.units.iter().flat_map(|u| &u.body).any(zs_ir::Graphic::filled) {
        f.lose(
            "symbol_fill",
            &s.name,
            "filled shapes are drawn as outlines, since a solid fill would cover the pin names",
        );
    }
}

/// Element names of each pad that carries copper, unique within the footprint: the second pad `SH` becomes
/// `SH@2`, an unnumbered one `P@1`. Tools that need unique names strip or show the suffix.
pub(crate) fn unique_names<'a>(numbers: impl Iterator<Item = &'a str>, sep: &str) -> Vec<String> {
    let numbers: Vec<&str> = numbers.collect();
    let mut seen: std::collections::BTreeMap<&str, usize> = Default::default();
    numbers
        .iter()
        .map(|n| {
            let k = seen.entry(n).or_default();
            *k += 1;
            let many = numbers.iter().filter(|m| *m == n).count() > 1;
            match (n.is_empty(), many) {
                (true, _) => format!("P{sep}{k}"),
                (false, true) => format!("{n}{sep}{k}"),
                (false, false) => (*n).to_owned(),
            }
        })
        .collect()
}

pub fn target(id: &str) -> Option<Box<dyn Target>> {
    targets().into_iter().find(|t| t.id() == id)
}

/// A file-system-safe name.
pub fn safe_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.+".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}
