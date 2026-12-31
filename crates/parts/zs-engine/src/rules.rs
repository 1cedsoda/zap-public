//! The engine's rules (`docs/parts/06-derivation.typ`, "Rules"). Each states what it needs in `plan` and
//! produces one artifact in `run`; alternative routes to the same kind are ordered by priority, so the
//! planner picks the first that applies and `Engine::routes` can run each one for compare views.

use crate::mentions::{self, MENTION};
use crate::util::*;
use crate::{ExtractorFactory, FactsFn, PagesFn};
use std::collections::BTreeMap;
use zs_derive::{Cost, Failure, Goal, Output, Plan, Received, Request, Rule, View, Why};
use zs_extract::confidence::{Judged, PINS};
use zs_extract::facts::DocumentFacts;
use zs_extract::{Extraction, Hint, PageText};
use zs_identity::{Family, Numbering, Outline};
use zs_model::{Anchor, ArtifactKind as K, Claim, EntityKind, Hash, Id, Route, Scope, SourceRef, Value};
use zs_overlap::{Policy, Reliability};
use zs_store::{Reads, Seen};

pub(crate) fn all(extractors: &ExtractorFactory, pages: PagesFn, facts: FactsFn) -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(GenPackage),
        Box::new(GenFootprint),
        Box::new(KicadFootprint),
        Box::new(LibrepcbFootprint),
        Box::new(StandardSymbol),
        Box::new(KicadSymbol),
        Box::new(LibrepcbSymbol),
        Box::new(PinTableSymbol),
        Box::new(DerivePinMap),
        Box::new(FetchDocument),
        Box::new(ReadDocumentFacts { read: facts }),
        Box::new(ExtractPages { pages }),
        Box::new(ExtractDatasheet::new(extractors)),
        Box::new(ReviewedPins),
        Box::new(StandardPins),
        Box::new(FetchModel),
        Box::new(BodyModel),
        Box::new(BodyBox),
        Box::new(CheckPart),
    ]
}

/// Inputs of a rule that needs one goal.
fn from_goal(view: &View, subject: &Id, kind: K) -> Plan {
    match view.need(&Goal::new(subject.clone(), kind)) {
        Ok(h) => Plan::Inputs(vec![h]),
        Err(plan) => plan,
    }
}

fn decode<T: serde::de::DeserializeOwned>(view: &View, h: &Hash) -> Result<T, String> {
    serde_json::from_slice(&view.read(h)?).map_err(err)
}

fn json<T: serde::Serialize>(v: &T) -> Result<Output, Failure> {
    let bytes = serde_json::to_vec_pretty(v).map_err(err)?;
    Ok(Output::new(bytes, "application/json"))
}

/// `zs-ir::Package` from the outline of a package identity.
struct GenPackage;

impl Rule for GenPackage {
    fn id(&self) -> &str {
        "generate.package"
    }
    fn version(&self) -> u32 {
        zs_gen::GENERATOR_VERSION
    }
    fn output(&self) -> K {
        K::Package
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        let Some(outline) = outline_of(view, subject) else {
            return Plan::NotApplicable(Why::new("no_dimensions", "no outline known for this package"));
        };
        if zs_gen::package(&outline).is_none() {
            return Plan::NotApplicable(no_generator(&outline));
        }
        Plan::Inputs(vec![])
    }
    fn run(&self, view: &View, subject: &Id, _: &[Hash]) -> Result<Output, Failure> {
        let p = view;
        let outline = outline_of(p, subject).ok_or("no outline known for this package")?;
        let pkg = zs_gen::package(&outline)
            .ok_or_else(|| format!("no generator for outline {}", outline.form()))?;
        let mut out = json(&pkg)?;
        out.terms.push(current_ref(p, "zapsourcing"));
        out.labels.push(pkg.name);
        Ok(out)
    }
}

/// The outline a generated package describes. Those of older generators only carry its name.
fn outline_in(pkg: &zs_ir::Package) -> Result<Outline, String> {
    Outline::from_form(&pkg.outline)
        .or_else(|| {
            zs_identity::resolve_name(&pkg.name, &Default::default())
                .chosen()
                .cloned()
        })
        .ok_or_else(|| format!("package {} has no outline", pkg.name))
}

fn no_package() -> Why {
    Why::new("no_package", "no package known")
}

/// A package known by name that has no single outline.
fn no_outline(said: &PartPackage) -> Why {
    match said.resolved.assumed() {
        Some(open) => Why::new("package_open", format!("package {}: {open}", said.name)),
        None => Why::new(
            "no_dimensions",
            format!("no outline known for package {}", said.name),
        ),
    }
}

fn no_generator(outline: &Outline) -> Why {
    let detail = format!("no generator for outline {}", outline.form());
    Why::new("no_generator", detail)
}
/// The package input of a part whose outline a generator knows.
fn generated_package(view: &View, part: &Id) -> Plan {
    let Some((pkg, said)) = package_of(view, part) else {
        return Plan::NotApplicable(no_package());
    };
    let Some(outline) = said.outline() else {
        return Plan::NotApplicable(no_outline(&said));
    };
    if zs_gen::package(outline).is_none() {
        return Plan::NotApplicable(no_generator(outline));
    }
    from_goal(view, &pkg, K::Package)
}

/// A footprint generated from the outline of the package.
struct GenFootprint;

impl Rule for GenFootprint {
    fn id(&self) -> &str {
        "generate.footprint"
    }
    fn version(&self) -> u32 {
        zs_gen::GENERATOR_VERSION
    }
    fn output(&self) -> K {
        K::Footprint
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        generated_package(view, subject)
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let pkg: zs_ir::Package = decode(view, inputs.first().ok_or("no package input")?)?;
        let fp = zs_gen::footprint::generate(&outline_in(&pkg)?)?;
        let mut out = json(&fp)?;
        out.terms.push(current_ref(view, "zapsourcing"));
        out.labels.extend(["generated".to_owned(), pkg.name]);
        Ok(out)
    }
}

fn library_footprint(p: &dyn Reads, subject: &Id, conn: &str, media: &str) -> Option<Hash> {
    footprint_sources(p, subject)
        .into_iter()
        .filter(|(_, c)| c == conn)
        .find_map(|(id, _)| source_file(p, &id, media))
}

const KICAD_FP: &str = "application/x-kicad-footprint";
const KICAD_SYM: &str = "application/x-kicad-symbol";
const LIBREPCB_PKG: &str = "application/x-librepcb-package";

struct KicadFootprint;

impl Rule for KicadFootprint {
    fn id(&self) -> &str {
        "import.kicad.footprint"
    }
    /// 2: the footprint is chosen by its own pitch and lead span ([`crate::util::footprint_sources`]).
    /// 3: by its outline.
    fn version(&self) -> u32 {
        3
    }
    fn output(&self) -> K {
        K::Footprint
    }
    fn priority(&self) -> i32 {
        1
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        match library_footprint(view, subject, "kicad", KICAD_FP) {
            Some(h) => Plan::Inputs(vec![h]),
            None => Plan::NotApplicable(Why::new("no_library", "no KiCad footprint for this part")),
        }
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let h = inputs.first().ok_or("no input")?;
        let text = String::from_utf8_lossy(&view.read(h)?).into_owned();
        let fp = zs_target::kicad::read_footprint(&text)?;
        let mut out = json(&fp)?;
        out.labels.extend(["kicad".to_owned(), fp.name.clone()]);
        Ok(out)
    }
}

struct LibrepcbFootprint;

impl Rule for LibrepcbFootprint {
    fn id(&self) -> &str {
        "import.librepcb.footprint"
    }
    /// 2: custom pads are read with their polygon (SOT-89 pin 2 with its tab).
    /// 3: the package is chosen by its own pitch and lead span ([`crate::util::footprint_sources`]).
    /// 4: by its outline.
    fn version(&self) -> u32 {
        4
    }
    fn output(&self) -> K {
        K::Footprint
    }
    fn priority(&self) -> i32 {
        2
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        match library_footprint(view, subject, "librepcb", LIBREPCB_PKG) {
            Some(h) => Plan::Inputs(vec![h]),
            None => Plan::NotApplicable(Why::new("no_library", "no LibrePCB package for this part")),
        }
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let h = inputs.first().ok_or("no input")?;
        let text = String::from_utf8_lossy(&view.read(h)?).into_owned();
        let fp = zs_target::librepcb::read_package(&text)?;
        let mut out = json(&fp)?;
        out.labels.extend(["librepcb".to_owned(), fp.name.clone()]);
        Ok(out)
    }
}

/// Distinct terminal numbers of the part's package, if its outline is known.
fn terminals(p: &dyn Reads, part: &Id) -> Option<u32> {
    package_statement(p, part)?.outline().map(Outline::pins)
}

fn no_category() -> Why {
    Why::new("no_category", "no category")
}
/// Resistors, capacitors, diodes, LEDs and small BJTs: the symbol follows from the category.
struct StandardSymbol;

impl StandardSymbol {
    fn kind(p: &dyn Reads, part: &Id) -> Result<&'static str, Why> {
        let cat = text(p, part, "category").ok_or_else(no_category)?;
        let kind = zs_gen::symbol::standard_kind(&cat).ok_or_else(|| {
            let detail = format!("category {cat} has no standard symbol");
            Why::new("no_standard_symbol", detail)
        })?;
        let want = if matches!(kind, "npn" | "pnp") { 3 } else { 2 };
        match terminals(p, part) {
            Some(n) if n == want => Ok(kind),
            Some(n) => Err(Why::new(
                "pins_differ",
                format!("a standard {kind} symbol has {want} pins, the package {n}"),
            )),
            None => Err(package_statement(p, part).map_or_else(no_package, |s| no_outline(&s))),
        }
    }
}

impl Rule for StandardSymbol {
    fn id(&self) -> &str {
        "generate.symbol.standard"
    }
    fn version(&self) -> u32 {
        zs_gen::GENERATOR_VERSION
    }
    fn output(&self) -> K {
        K::Symbol
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        match StandardSymbol::kind(view, subject) {
            Ok(_) => Plan::Inputs(vec![]),
            Err(why) => Plan::NotApplicable(why),
        }
    }
    fn run(&self, view: &View, subject: &Id, _: &[Hash]) -> Result<Output, Failure> {
        let p = view;
        let kind = StandardSymbol::kind(p, subject)?;
        let sym = zs_gen::symbol::standard(kind, &mpn_of(p, subject)).ok_or("no standard symbol")?;
        let mut out = json(&sym)?;
        out.terms.push(current_ref(p, "zapsourcing"));
        out.labels.push(kind.to_owned());
        Ok(out)
    }
}

struct KicadSymbol;

impl Rule for KicadSymbol {
    fn id(&self) -> &str {
        "import.kicad.symbol"
    }
    fn version(&self) -> u32 {
        1
    }
    fn output(&self) -> K {
        K::Symbol
    }
    fn priority(&self) -> i32 {
        1
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        let p = view;
        match linked_symbols(p, subject)
            .iter()
            .find_map(|s| source_file(p, s, KICAD_SYM))
        {
            Some(h) => Plan::Inputs(vec![h]),
            None => Plan::NotApplicable(Why::new("no_library", "no linked KiCad symbol")),
        }
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let h = inputs.first().ok_or("no input")?;
        let text = String::from_utf8_lossy(&view.read(h)?).into_owned();
        let name = view.artifact(h).and_then(|a| {
            a.labels
                .iter()
                .find_map(|l| l.strip_suffix(".kicad_sym").map(str::to_owned))
        });
        let sym = match name.as_deref() {
            Some(n) => zs_target::kicad::read_symbol(&text, Some(n))
                .or_else(|_| zs_target::kicad::read_symbol(&text, None))?,
            None => zs_target::kicad::read_symbol(&text, None)?,
        };
        let mut out = json(&sym)?;
        out.labels.extend(["kicad".to_owned(), sym.name.clone()]);
        Ok(out)
    }
}

/// Device, component, package and symbol files of a LibrePCB device on the part, in that order.
fn librepcb_device_inputs(p: &dyn Reads, part: &Id) -> Result<Vec<Hash>, String> {
    let files = p.files_of(part, Some(K::SourceFile));
    let by = |media: &str| {
        files
            .iter()
            .rev()
            .find(|a| a.media_type == media)
            .map(|a| a.hash.clone())
    };
    let device = by("application/x-librepcb-device").ok_or("no LibrePCB device")?;
    let component = by("application/x-librepcb-component").ok_or("the device has no component file")?;
    let package =
        library_footprint(p, part, "librepcb", LIBREPCB_PKG).ok_or("the device's package is not synced")?;
    let mut v = vec![device, component, package];
    for a in files
        .iter()
        .filter(|a| a.media_type == "application/x-librepcb-symbol")
    {
        if !v.contains(&a.hash) {
            v.push(a.hash.clone());
        }
    }
    if v.len() < 4 {
        return Err("the device has no symbol file".into());
    }
    Ok(v)
}

fn read_device(view: &View, inputs: &[Hash]) -> Result<(zs_ir::Symbol, zs_ir::PinMap), String> {
    if inputs.len() < 4 {
        return Err("device, component, package and a symbol needed".into());
    }
    let texts: Vec<String> = inputs
        .iter()
        .map(|h| view.read(h).map(|b| String::from_utf8_lossy(&b).into_owned()))
        .collect::<Result<_, _>>()?;
    let symbols: Vec<&str> = texts[3..].iter().map(String::as_str).collect();
    zs_target::librepcb::read_device(&texts[0], &texts[1], &symbols, &texts[2])
}

struct LibrepcbSymbol;

impl Rule for LibrepcbSymbol {
    fn id(&self) -> &str {
        "import.librepcb.symbol"
    }
    fn version(&self) -> u32 {
        1
    }
    fn output(&self) -> K {
        K::Symbol
    }
    fn priority(&self) -> i32 {
        2
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        match librepcb_device_inputs(view, subject) {
            Ok(v) => Plan::Inputs(v),
            Err(why) => Plan::NotApplicable(Why::new("no_library", why)),
        }
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let (sym, _) = read_device(view, inputs)?;
        let mut out = json(&sym)?;
        out.labels.extend(["librepcb".to_owned(), sym.name.clone()]);
        Ok(out)
    }
}

/// Raised with every change of the symbols that are drawn without a pin table; the rest changes with the generator.
const CONVENTION_VERSION: u32 = 1;

/// An IC symbol from the extracted pin table.
struct PinTableSymbol;

impl Rule for PinTableSymbol {
    fn id(&self) -> &str {
        "generate.symbol"
    }
    fn version(&self) -> u32 {
        100 * zs_gen::GENERATOR_VERSION + CONVENTION_VERSION
    }
    fn output(&self) -> K {
        K::Symbol
    }
    fn priority(&self) -> i32 {
        3
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        let p = view;
        if by_convention(p, subject).is_some() {
            return Plan::Inputs(vec![]);
        }
        if locator(p, subject, "locator.document").is_none() {
            return Plan::NotApplicable(Why::new(
                "no_datasheet",
                "no datasheet to extract a pin table from",
            ));
        }
        let pins = match view.need(&Goal::new(subject.clone(), K::PinTable)) {
            Ok(h) => h,
            Err(plan) => return plan,
        };
        // Pins by convention name nothing a box could show.
        let read = [REVIEWED, "extract.datasheet"];
        if read
            .iter()
            .any(|r| view.route(r, subject).as_ref() == Some(&pins))
        {
            Plan::Inputs(vec![pins])
        } else {
            Plan::NotApplicable(Why::new("no_pin_table", "the datasheet extraction found no pins"))
        }
    }
    fn run(&self, view: &View, subject: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let Some(input) = inputs.first() else {
            let symbol = by_convention(view, subject).ok_or("no input")?;
            let mut out = json(&symbol)?;
            out.terms.push(current_ref(view, "zapsourcing"));
            out.labels.push("convention".into());
            return Ok(out);
        };
        let rows: Vec<zs_extract::PinRow> = decode(view, input)?;
        let rows: Vec<zs_gen::symbol::PinRow> = rows
            .into_iter()
            .map(|r| zs_gen::symbol::PinRow {
                number: r.number,
                name: r.name,
                pin_type: r.pin_type.unwrap_or(zs_ir::PinType::Unspecified),
            })
            .collect();
        let p = view;
        let sym = zs_gen::symbol::ic(&mpn_of(p, subject), &rows);
        let mut out = json(&sym)?;
        out.terms.push(current_ref(p, "zapsourcing"));
        Ok(out)
    }
}

/// The symbol of a part whose pins follow from its package and that no library draws: a crystal, with its lid on the pads
/// that are no ends of it.
fn by_convention(p: &dyn Reads, part: &Id) -> Option<zs_ir::Symbol> {
    if !text(p, part, "category")?.eq_ignore_ascii_case("crystals") {
        return None;
    }
    let pins = StandardPins::pins(p, part).ok()?;
    let (lid, ends): (Vec<_>, Vec<_>) = pins.into_iter().partition(|(_, name)| *name == "GND");
    let numbers = |of: Vec<(&'static str, &'static str)>| of.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    let ends = numbers(ends).try_into().ok()?;
    Some(zs_gen::symbol::crystal(&mpn_of(p, part), ends, &numbers(lid)))
}
/// Symbol pins to footprint pads of the preferred symbol and footprint.
struct DerivePinMap;

impl Rule for DerivePinMap {
    fn id(&self) -> &str {
        "derive.pinmap"
    }
    fn version(&self) -> u32 {
        1
    }
    fn output(&self) -> K {
        K::PinMap
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        let need = |kind| view.need(&Goal::new(subject.clone(), kind));
        match (need(K::Symbol), need(K::Footprint)) {
            (Ok(s), Ok(f)) => Plan::Inputs(vec![s, f]),
            (Err(plan), _) | (_, Err(plan)) => plan,
        }
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let sym: zs_ir::Symbol = decode(view, &inputs[0])?;
        let fp: zs_ir::Footprint = decode(view, &inputs[1])?;
        let pads = fp.terminals();
        let mut entries: Vec<zs_ir::PinMapEntry> = Vec::new();
        for pin in sym.pins() {
            if entries.iter().any(|e| e.pin == pin.number) {
                continue;
            }
            let matched: Vec<String> = pads.iter().filter(|p| **p == pin.number).cloned().collect();
            entries.push(zs_ir::PinMapEntry {
                pin: pin.number.clone(),
                pads: matched,
            });
        }
        let ground = sym
            .pins()
            .find(|p| {
                let n = p.name.to_uppercase();
                n.contains("GND") || n.contains("VSS") || n == "EP" || n == "PAD"
            })
            .map(|p| p.number.clone());
        let unmatched: Vec<String> = pads
            .iter()
            .filter(|pad| !entries.iter().any(|e| e.pads.contains(*pad)))
            .cloned()
            .collect();
        for pad in unmatched {
            if let Some(g) = &ground
                && let Some(e) = entries.iter_mut().find(|e| &e.pin == g)
            {
                e.pads.push(pad.clone());
            }
        }
        json(&zs_ir::PinMap {
            ir: zs_ir::IR_VERSION,
            entries,
        })
    }
}

/// The datasheet through the connection that listed it. Of several the newest one in English, but no more
/// are downloaded than it takes to have an English one.
struct FetchDocument;

impl Rule for FetchDocument {
    fn id(&self) -> &str {
        "fetch.document"
    }
    /// 2: of several datasheets the newest in English.
    fn version(&self) -> u32 {
        2
    }
    fn output(&self) -> K {
        K::Document
    }
    fn cost(&self) -> Cost {
        Cost::Job
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        let mut found: Vec<Request> = document_locators(view, subject)
            .into_iter()
            .map(|(connection, locator, upstream)| Request {
                connection,
                locator,
                terms: current_ref(view, "manufacturer"),
                upstream,
            })
            .collect();
        match found.len() {
            0 => Plan::NotApplicable(Why::new("no_datasheet", "no datasheet locator")),
            1 => Plan::Fetch(found.remove(0)),
            _ => Plan::Fetch(found.swap_remove(best_document(view, &found))),
        }
    }
    fn run(&self, _: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        Ok(Output::recorded(inputs.first().ok_or("no document")?.clone()))
    }
    fn receive(&self, locator: &str, bytes: &[u8]) -> Received {
        if bytes.starts_with(b"%PDF") {
            return Received::Keep {
                media_type: "application/pdf".into(),
            };
        }
        // LCSC's datasheet URLs answer with an HTML viewer that links the PDF.
        match pdf_link(&String::from_utf8_lossy(bytes)) {
            Some(locator) => Received::Follow { locator },
            None if bytes.is_empty() => Received::Reject {
                reason: format!("the document at {locator} is empty"),
            },
            None => Received::Reject {
                reason: format!("{locator} is neither a PDF nor a page linking one"),
            },
        }
    }
}

/// Which of several datasheets to use or to download next. A language nobody could read counts as English:
/// short transistor sheets have hardly a sentence.
fn best_document(view: &View, found: &[Request]) -> usize {
    let mut best: Option<((bool, Option<String>), usize)> = None;
    for (i, r) in found.iter().enumerate() {
        let seen = view.observation(&r.connection, &r.locator);
        let Some(o) = seen.filter(|o| o.is_settled()) else {
            if best.as_ref().is_none_or(|((english, _), _)| !english) {
                return i;
            }
            continue;
        };
        let Some(h) = o.hash() else { continue };
        let facts: DocumentFacts = view
            .need(&Goal::new(document_id(h), K::DocumentFacts))
            .ok()
            .and_then(|h| decode(view, &h).ok())
            .unwrap_or_default();
        let english = facts.language.is_none_or(|l| l.value == "en");
        let rank = (english, facts.date.map(|d| d.value));
        // At equal rank the locator stated last stays.
        if best.as_ref().is_none_or(|(b, _)| rank > *b) {
            best = Some((rank, i));
        }
    }
    best.map_or(0, |(_, i)| i)
}

/// A document as the subject of a rule: the file itself, whichever part it is about.
pub(crate) fn document_id(file: &Hash) -> Id {
    Id(format!("{}_{}", EntityKind::Document.prefix(), file.hex()))
}

/// Language, revision and date of a document. Read from the file and not recorded with the download: a
/// better reader gives a better answer for the same file.
struct ReadDocumentFacts {
    read: FactsFn,
}

impl Rule for ReadDocumentFacts {
    fn id(&self) -> &str {
        "read.document_facts"
    }
    fn version(&self) -> u32 {
        zs_extract::facts::FACTS_VERSION
    }
    fn output(&self) -> K {
        K::DocumentFacts
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        let hex = subject.as_str().split_once('_').map_or("", |(_, h)| h);
        let file = Hash(format!("sha256:{hex}"));
        match view.artifact(&file) {
            Some(a) if a.kind == K::Document => Plan::Inputs(vec![file]),
            _ => Plan::NotApplicable("not a document".into()),
        }
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        json(&(self.read)(&view.read(inputs.first().ok_or("no document")?)?)?)
    }
}

/// The PDF a datasheet viewer page links: LCSC's datasheet host first, else any `.pdf` URL.
fn pdf_link(html: &str) -> Option<String> {
    let urls = html
        .split(['"', '\'', ' ', '<', '>', '(', ')'])
        .map(|s| s.replace("\\/", "/"))
        .filter(|s| {
            let l = s.to_lowercase();
            l.starts_with("https://") && (l.ends_with(".pdf") || l.contains(".pdf?"))
        });
    let urls: Vec<String> = urls.collect();
    urls.iter()
        .find(|u| u.starts_with("https://datasheet.lcsc.com/"))
        .or_else(|| urls.first())
        .cloned()
}

struct ExtractPages {
    pages: PagesFn,
}

impl Rule for ExtractPages {
    fn id(&self) -> &str {
        "extract.pages"
    }
    fn version(&self) -> u32 {
        zs_extract::PAGES_VERSION
    }
    fn output(&self) -> K {
        K::PageText
    }
    fn cost(&self) -> Cost {
        Cost::Job
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        from_goal(view, subject, K::Document)
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let bytes = view.read(inputs.first().ok_or("no document")?)?;
        let pages = (self.pages)(&bytes)?;
        let mut out = json(&pages)?;
        out.labels.push(format!("pages:{}", pages.pages.len()));
        Ok(out)
    }
}

/// Runs the extractors over the page text: the pin table as the artifact, every value as an extracted
/// claim anchored in the document.
struct ExtractDatasheet {
    factory: ExtractorFactory,
    version: u32,
}

/// 2: no pins is a failure (negative cache) instead of an empty pin table.
/// 3: a pin table whose count does not fit the package is a failure too.
/// 4: the rows of the ordering table are mentions, each with its verdict. A change of
/// `zs_identity::sibling_rejections` needs a new version too.
/// 6: the type number of a table with gain or voltage groups (`BC807W` over `BC807-16W`) is a stem.
/// 7 (and 5): an uncertain pin table is a proposal for review, not an artifact.
const EXTRACT_VERSION: u32 = 7;
/// The property holding a pin table that waits for review.
pub(crate) const PROPOSAL: &str = "pin_table.proposal";
const REVIEWED: &str = "review.pin_table";

impl ExtractDatasheet {
    fn new(factory: &ExtractorFactory) -> ExtractDatasheet {
        let versions: u32 = factory().iter().map(|e| e.version()).sum();
        ExtractDatasheet {
            factory: factory.clone(),
            version: EXTRACT_VERSION * 1000 + versions,
        }
    }
}

impl Rule for ExtractDatasheet {
    fn id(&self) -> &str {
        "extract.datasheet"
    }
    /// A new extractor version is a new rule version, so exactly the extraction runs again.
    fn version(&self) -> u32 {
        self.version
    }
    fn output(&self) -> K {
        K::PinTable
    }
    fn cost(&self) -> Cost {
        Cost::Job
    }
    fn states_claims(&self) -> bool {
        true
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        // Not the locator: a new revision with the same text would run the extraction again.
        from_goal(view, subject, K::PageText)
    }
    fn run(&self, view: &View, subject: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let pages_hash = inputs.first().ok_or("no page text")?;
        let doc: PageText = decode(view, pages_hash)?;
        let p = view;
        // Anchors name the text that was read. A new revision with the same text is then no change here,
        // and readers still see the document the text comes from today.
        let document = pages_hash.clone();
        let package = package_statement(p, subject).map(|s| s.name);
        let hint = Hint {
            mpn: mpn_of(p, subject),
            package,
            pin_count: terminals(p, subject),
        };
        let maker = manufacturer_of(p, subject);
        let slug = zs_identity::manufacturer_slug(&maker);
        // The document's own terms: a new version of them is no reason to extract again.
        let terms = view
            .artifact(pages_hash)
            .and_then(|a| a.terms.first().cloned())
            .unwrap_or_else(|| current_ref(p, "manufacturer"));
        let mut merged = Extraction::default();
        let mut judged: Option<Judged> = None;
        let mut errors = Vec::new();
        let mut claims: Vec<Claim> = Vec::new();
        let extractors = (self.factory)();
        // What a paid extractor is asked for: a resistor has no output voltage to look for.
        let category = text(p, subject, "category").unwrap_or_default();
        let mut tiers = zs_extract::Tiers::new(zs_extract::Open::for_category(&category));
        for ex in &extractors {
            let Some(got) = tiers.extract(ex.as_ref(), &doc, &hint) else {
                continue;
            };
            match got {
                Ok(x) => {
                    let rule = format!("{}:{}@{}", self.name(), ex.name(), ex.version());
                    for v in &x.values {
                        claims.push(Claim {
                            id: 0,
                            subject: subject.clone(),
                            property: v.property.clone(),
                            value: v.value.clone(),
                            source: SourceRef {
                                connection: "zapsourcing".into(),
                                record: document.0.clone(),
                            },
                            upstream: Some(format!("manufacturer:{slug}")),
                            route: Route::Extract,
                            evidence: vec![Anchor {
                                document: document.clone(),
                                page: v.page,
                                bbox: v.bbox,
                                text: v.text.clone(),
                            }],
                            confidence: v.confidence,
                            conditions: v.conditions.clone(),
                            valid_from: None,
                            recorded: zs_model::now(),
                            change_set: 0,
                            terms: terms.clone(),
                            scope: Scope::Public,
                            rule: Some(rule.clone()),
                        });
                    }
                    if merged.pins.is_empty() && !x.pins.is_empty() {
                        judged = x.judged.get(PINS).cloned();
                        let first = &x.pins[0];
                        claims.push(Claim {
                            id: 0,
                            subject: subject.clone(),
                            property: "pin_count".into(),
                            value: Value::Int {
                                value: x.pins.len() as i64,
                            },
                            source: SourceRef {
                                connection: "zapsourcing".into(),
                                record: document.0.clone(),
                            },
                            upstream: Some(format!("manufacturer:{slug}")),
                            route: Route::Extract,
                            evidence: vec![Anchor {
                                document: document.clone(),
                                page: first.page,
                                bbox: first.bbox,
                                text: "pin table".into(),
                            }],
                            confidence: 0.9,
                            conditions: vec![],
                            valid_from: None,
                            recorded: zs_model::now(),
                            change_set: 0,
                            terms: terms.clone(),
                            scope: Scope::Public,
                            rule: Some(rule.clone()),
                        });
                        merged.pins = x.pins;
                    }
                    merged.values.extend(x.values);
                    merged.ordering.extend(x.ordering);
                }
                Err(e) => errors.push(format!("{}: {e}", ex.name())),
            }
        }
        let own = mpn_of(p, subject);
        for (about, value, anchor) in mentions::rows(&merged.ordering, &maker, &own, subject, &document) {
            claims.push(Claim {
                id: 0,
                subject: about,
                property: MENTION.into(),
                value,
                source: SourceRef {
                    connection: "zapsourcing".into(),
                    record: document.0.clone(),
                },
                upstream: Some(format!("manufacturer:{slug}")),
                route: Route::Extract,
                evidence: vec![anchor],
                confidence: 0.8,
                conditions: vec![],
                valid_from: None,
                recorded: zs_model::now(),
                change_set: 0,
                terms: terms.clone(),
                scope: Scope::Public,
                rule: Some(self.name()),
            });
        }
        // A pin table of another package (a dual op amp's 8 pins for a 5-pin part) is no answer.
        if let (Some(t), false) = (terminals(p, subject), merged.pins.is_empty()) {
            let mut nums: Vec<&str> = merged.pins.iter().map(|r| r.number.as_str()).collect();
            nums.sort_unstable();
            nums.dedup();
            let n = nums.len() as u32;
            if n != t && n + 1 != t && n != t + 1 {
                errors.push(format!("{n} pins, the package has {t} terminals"));
                merged.pins.clear();
                claims.retain(|c| c.property != "pin_count");
            }
        }
        let stands = judged.as_ref().is_some_and(|j| j.stands(PINS));
        if !merged.pins.is_empty() && !stands && !library_agrees(view, subject, &merged.pins) {
            let confidence = judged.as_ref().map_or(0.0, |j| j.confidence);
            let doubts = judged.map(|j| j.doubts(PINS)).unwrap_or_default();
            // The count of a table nobody has confirmed must not settle the part's.
            for c in claims.iter_mut().filter(|c| c.property == "pin_count") {
                c.property = PROPOSAL.into();
                c.value = Value::Json {
                    json: serde_json::json!({
                        "rows": merged.pins,
                        "confidence": confidence,
                        "doubts": doubts,
                    }),
                };
                c.confidence = confidence;
            }
            let mut reason = format!(
                "proposal, not verified: a pin table with {} pins was read, about {:.0} % of such readings \
                 are right; accept or correct it in the review",
                merged.pins.len(),
                100.0 * confidence
            );
            if !doubts.is_empty() {
                reason.push_str(&format!(" (doubts: {})", doubts.join("; ")));
            }
            return Err(Failure {
                why: Why::new("pin_table_proposed", reason),
                claims,
            });
        }
        if merged.pins.is_empty() {
            let mut reason = format!(
                "no pin table found in the datasheet ({} extractors)",
                extractors.len()
            );
            if !errors.is_empty() {
                reason.push_str(&format!(": {}", errors.join("; ")));
            }
            // The values and ordering rows stay useful without pins.
            return Err(Failure {
                why: Why::new("no_pin_table", reason),
                claims,
            });
        }
        let mut out = json(&merged.pins)?;
        out.labels.push(format!("pins:{}", merged.pins.len()));
        out.claims = claims;
        Ok(out)
    }
}

/// Whether a library symbol linked to the part names every pin as the datasheet reading does: two sources
/// that do not know each other, which is worth more than any doubt about the reading.
fn library_agrees(view: &View, subject: &Id, rows: &[zs_extract::PinRow]) -> bool {
    linked_symbols(view, subject).iter().any(|s| {
        source_file(view, s, KICAD_SYM)
            .and_then(|h| view.read(&h).ok())
            .and_then(|b| zs_target::kicad::read_symbol(&String::from_utf8_lossy(&b), None).ok())
            .is_some_and(|sym| {
                let pins: Vec<(&str, &str)> =
                    sym.pins().map(|p| (p.number.as_str(), p.name.as_str())).collect();
                named_alike(&pins, rows)
            })
    })
}

/// Every pin `(number, name)` of a symbol is read alike, and nothing is read beyond them but a pad.
fn named_alike(pins: &[(&str, &str)], rows: &[zs_extract::PinRow]) -> bool {
    let functions = |name: &str| -> Vec<String> {
        name.replace("~{", "")
            .replace('}', "")
            .split(['/', '('])
            .map(|f| {
                zs_extract::pin_role(f.trim_end_matches(')').trim_end_matches('#'))
                    .chars()
                    .filter(|c| c.is_alphanumeric() || "+-".contains(*c))
                    .collect::<String>()
            })
            .filter(|f| !f.is_empty())
            .collect()
    };
    let same = |a: &str, b: &str| {
        let (a, b) = (functions(a), functions(b));
        a.iter().any(|f| b.contains(f))
    };
    let known = rows
        .iter()
        .filter(|r| pins.iter().any(|p| p.0 == r.number))
        .count();
    pins.len() >= 3
        && known + 1 >= rows.len()
        && pins
            .iter()
            .all(|(n, name)| rows.iter().any(|r| r.number == *n && same(name, &r.name)))
}

/// The pin table a person accepted or corrected ([`PROPOSAL`]).
struct ReviewedPins;

/// The rows a [`PROPOSAL`] holds.
pub(crate) fn proposed_rows(value: &Value) -> Result<Vec<zs_extract::PinRow>, String> {
    let Value::Json { json } = value else {
        return Err("the reviewed pin table has no rows".into());
    };
    let rows = json.get("rows").cloned().unwrap_or_default();
    let rows: Vec<zs_extract::PinRow> = serde_json::from_value(rows).map_err(err)?;
    if rows.is_empty() {
        return Err("the reviewed pin table has no rows".into());
    }
    Ok(rows)
}

impl ReviewedPins {
    fn rows(p: &dyn Reads, part: &Id) -> Result<Vec<zs_extract::PinRow>, String> {
        let claims = p.claims_of(part, &[PROPOSAL]);
        let last = claims
            .iter()
            .filter(|c| c.route == Route::Review)
            .max_by_key(|c| c.id)
            .ok_or("no reviewed pin table")?;
        proposed_rows(&last.value)
    }
}

impl Rule for ReviewedPins {
    fn id(&self) -> &str {
        REVIEWED
    }
    fn version(&self) -> u32 {
        1
    }
    fn output(&self) -> K {
        K::PinTable
    }
    fn priority(&self) -> i32 {
        -1
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        match ReviewedPins::rows(view, subject) {
            Ok(_) => Plan::Inputs(vec![]),
            Err(why) => Plan::NotApplicable(why.into()),
        }
    }
    fn run(&self, view: &View, subject: &Id, _: &[Hash]) -> Result<Output, Failure> {
        let rows = ReviewedPins::rows(view, subject)?;
        let mut out = json(&rows)?;
        out.terms.push(current_ref(view, "review"));
        out.labels.push(format!("pins:{}", rows.len()));
        Ok(out)
    }
}
/// Pins by convention, for parts whose datasheet has no pin table to read: non-polar two-terminal
/// passives (1, 2), diodes in the SOD and DO-214 packages whose band marks pad 1 (1 = K, 2 = A, as the
/// standard diode symbol and the generated footprint number them) and crystals (2-pad: 1, 2; 4-pad:
/// 1 and 3 the crystal, 2 and 4 ground, the KiCad numbering of the generated footprint). Polarised
/// capacitors and LEDs are left out: their marking differs by maker. A job after the extraction, so a
/// datasheet's pin table wins wherever it exists.
struct StandardPins;

impl StandardPins {
    fn pins(p: &dyn Reads, part: &Id) -> Result<Vec<(&'static str, &'static str)>, Why> {
        let cat = text(p, part, "category").ok_or_else(no_category)?.to_lowercase();
        let said = package_statement(p, part).ok_or_else(no_package)?;
        let outline = said.outline().ok_or_else(|| no_outline(&said))?;
        let polarised = ["tantalum", "electrolytic", "polymer", "polarized", "polarised"];
        let nonpolar = (cat.contains("resistor")
            || cat.contains("capacitor") && !polarised.iter().any(|w| cat.contains(w))
            || cat.contains("ferrite")
            || cat.contains("inductor"))
            && !cat.contains("array")
            && !cat.contains("network");
        let diode = (cat.contains("diode") || cat.contains("rectifier"))
            && !cat.contains("light emitting")
            && !cat.contains("led")
            && !cat.contains("tvs")
            && !cat.contains("esd");
        match (outline.family, outline.terminals) {
            (Family::Chip, 2) if nonpolar => Ok(vec![("1", "1"), ("2", "2")]),
            (Family::Sod | Family::MoldedDiode, 2)
                if diode && outline.numbering == (Numbering::Polarized { cathode: 1 }) =>
            {
                Ok(vec![("1", "K"), ("2", "A")])
            }
            (Family::Crystal, 2) if cat == "crystals" => Ok(vec![("1", "1"), ("2", "2")]),
            (Family::Crystal, 4) if cat == "crystals" => {
                Ok(vec![("1", "XTAL"), ("2", "GND"), ("3", "XTAL"), ("4", "GND")])
            }
            _ => Err(Why::new(
                "no_convention",
                format!("no pin convention for a {cat} part in {}", outline.label()),
            )),
        }
    }
}

impl Rule for StandardPins {
    fn id(&self) -> &str {
        "standard.pin_table"
    }
    fn version(&self) -> u32 {
        1
    }
    fn output(&self) -> K {
        K::PinTable
    }
    fn cost(&self) -> Cost {
        Cost::Job
    }
    fn priority(&self) -> i32 {
        1
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        match StandardPins::pins(view, subject) {
            Ok(_) => Plan::Inputs(vec![]),
            Err(why) => Plan::NotApplicable(why),
        }
    }
    fn run(&self, view: &View, subject: &Id, _: &[Hash]) -> Result<Output, Failure> {
        let p = view;
        let rows: Vec<zs_extract::PinRow> = StandardPins::pins(p, subject)?
            .into_iter()
            .map(|(number, name)| zs_extract::PinRow {
                number: number.into(),
                name: name.into(),
                pin_type: Some(zs_ir::PinType::Passive),
                description: "by convention, not from the datasheet".into(),
                page: 0,
                bbox: None,
            })
            .collect();
        let mut out = json(&rows)?;
        out.terms.push(current_ref(p, "zapsourcing"));
        out.labels.push("convention".into());
        out.labels.push(format!("pins:{}", rows.len()));
        Ok(out)
    }
}

/// Models tried before giving up: a library can name a file its model repository lacks.
const MODEL_TRIES: usize = 4;

/// A 3D model file through the connection whose library names it.
struct FetchModel;

impl Rule for FetchModel {
    fn id(&self) -> &str {
        "fetch.model3d"
    }
    fn version(&self) -> u32 {
        1
    }
    fn output(&self) -> K {
        K::Model3d
    }
    fn cost(&self) -> Cost {
        Cost::Job
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        let models = model_locators(view, subject);
        let step = |l: &str| l.to_lowercase().ends_with(".step");
        // The fallback stays in the format of the first: a VRML shell is no substitute for a STEP body.
        let first_is_step = models.first().is_some_and(|(_, l)| step(l));
        let failed = |connection: &str, locator: &str| {
            view.observation(connection, locator)
                .is_some_and(|o| matches!(o.seen, Seen::Failed { .. }))
        };
        let next = models
            .iter()
            .filter(|(_, l)| step(l) == first_is_step)
            .take(MODEL_TRIES)
            .find(|(c, l)| !failed(c, l))
            .or(models.first());
        match next.cloned() {
            Some((connection, locator)) => Plan::Fetch(Request {
                terms: current_ref(view, &connection),
                connection,
                locator,
                upstream: None,
            }),
            None => Plan::NotApplicable(Why::new(
                "no_library",
                "no 3D model locator for this part's package",
            )),
        }
    }
    fn run(&self, _: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        Ok(Output::recorded(inputs.first().ok_or("no 3D model")?.clone()))
    }
    fn receive(&self, locator: &str, _: &[u8]) -> Received {
        let media_type = if locator.to_lowercase().ends_with(".wrl") {
            "model/vrml"
        } else {
            "model/step"
        };
        Received::Keep {
            media_type: media_type.into(),
        }
    }
}

struct BodyModel;

impl Rule for BodyModel {
    fn id(&self) -> &str {
        "body.model"
    }
    fn version(&self) -> u32 {
        1
    }
    fn output(&self) -> K {
        K::Body
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        if model_locators(view, subject).is_empty() {
            return Plan::NotApplicable(Why::new("no_library", "no 3D model"));
        }
        from_goal(view, subject, K::Model3d)
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let h = inputs.first().ok_or("no model")?;
        let format = match view.artifact(h).as_ref().map(|a| a.media_type.as_str()) {
            Some("model/vrml") => "wrl",
            Some("model/gltf-binary") => "glb",
            _ => "step",
        };
        json(&zs_gen::body::model(&h.0, format))
    }
}

/// A box from nominal package dimensions when no model exists.
struct BodyBox;

impl Rule for BodyBox {
    fn id(&self) -> &str {
        "body.box"
    }
    fn version(&self) -> u32 {
        zs_gen::GENERATOR_VERSION
    }
    fn output(&self) -> K {
        K::Body
    }
    fn degraded(&self) -> bool {
        true
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        generated_package(view, subject)
    }
    fn run(&self, view: &View, _: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let pkg: zs_ir::Package = decode(view, inputs.first().ok_or("no package")?)?;
        let body = zs_gen::body::from_outline(&outline_in(&pkg)?, None).ok_or("no dimensions")?;
        let mut out = json(&body)?;
        out.terms.push(current_ref(view, "zapsourcing"));
        out.losses
            .push("no 3D model: a box from nominal package dimensions".into());
        Ok(out)
    }
}

/// Current values of a part as the reducer chooses them (default policy), for checks.
pub(crate) fn current_values(p: &dyn Reads, part: &Id) -> BTreeMap<String, Value> {
    let claims = public_claims(p, part);
    zs_overlap::reduce_all(&refs(&claims), &Policy::default(), &Reliability::default())
        .into_iter()
        .map(|(k, r)| (k, r.value))
        .collect()
}

fn series(p: &dyn Reads, part: &Id) -> zs_check::CheckResult {
    let Some((maker, number)) = golden(p, part) else {
        return zs_check::series_consistency(&[], &["package"]);
    };
    let base = zs_identity::base_mpn(&number);
    let mut members = Vec::new();
    // Only this maker's numbers that start like this one, so no other new part re-runs the check.
    let maker = format!("{maker}/");
    for (key, id) in p.keys("mpn", &format!("{maker}{base}")) {
        let n = key.value[maker.len()..].to_owned();
        if zs_identity::base_mpn(&n) != base {
            continue;
        }
        let mut vals = BTreeMap::new();
        if let Some(said) = package_statement(p, &id) {
            vals.insert("package".to_owned(), Value::text(said.name));
        }
        members.push((n, vals));
    }
    zs_check::series_consistency(&members, &["package"])
}

/// The checks of a part over its footprints, symbol and current values.
struct CheckPart;

/// What there is to check of a part: every footprint route on its own, and the symbol if it is there.
struct Drawings {
    generated: Option<Hash>,
    kicad: Option<Hash>,
    librepcb: Option<Hash>,
    symbol: Option<Hash>,
}

impl Drawings {
    fn of(view: &View, part: &Id) -> Drawings {
        Drawings {
            generated: view.route("generate.footprint", part),
            kicad: view.route("import.kicad.footprint", part),
            librepcb: view.route("import.librepcb.footprint", part),
            symbol: view.known(&Goal::new(part.clone(), K::Symbol)),
        }
    }
}

impl Rule for CheckPart {
    fn id(&self) -> &str {
        "check.part"
    }
    /// 3: every footprint route is checked, not only the ones somebody asked for before. 4: pin 1 is left
    /// of the middle of the pads, wherever the origin is.
    fn version(&self) -> u32 {
        4
    }
    fn output(&self) -> K {
        K::Report
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        let d = Drawings::of(view, subject);
        let footprints: Vec<Hash> = [d.generated, d.kicad, d.librepcb].into_iter().flatten().collect();
        if footprints.is_empty() {
            return from_goal(view, subject, K::Footprint);
        }
        Plan::Inputs(footprints.into_iter().chain(d.symbol).collect())
    }
    fn run(&self, view: &View, subject: &Id, _: &[Hash]) -> Result<Output, Failure> {
        let p = view;
        let d = Drawings::of(view, subject);
        let footprint = |h: Option<Hash>| -> Result<Option<zs_ir::Footprint>, String> {
            h.map(|h| decode(view, &h)).transpose()
        };
        let generated = footprint(d.generated)?;
        let kicad = footprint(d.kicad)?;
        let librepcb = footprint(d.librepcb)?;
        let symbol: Option<zs_ir::Symbol> = d.symbol.map(|h| decode(view, &h)).transpose()?;
        let main = generated.as_ref().or(kicad.as_ref()).or(librepcb.as_ref());
        let mut results = vec![zs_check::terminal_count(
            symbol.as_ref(),
            main,
            terminals(p, subject),
        )];
        if let (Some(g), Some(k)) = (&generated, &kicad) {
            results.push(zs_check::footprint_agreement("footprint_kicad", g, k));
        }
        if let (Some(g), Some(l)) = (&generated, &librepcb) {
            results.push(zs_check::footprint_agreement("footprint_librepcb", g, l));
        }
        if let Some(m) = main {
            results.push(zs_check::pin1(m));
        }
        results.push(zs_check::ratings(&current_values(p, subject)));
        results.push(series(p, subject));
        let worst = if results.iter().any(|r| r.status == zs_check::Status::Fail) {
            "fail"
        } else if results.iter().any(|r| r.status == zs_check::Status::Warn) {
            "warn"
        } else {
            "pass"
        };
        let mut out = json(&results)?;
        out.terms.push(current_ref(p, "zapsourcing"));
        out.labels.push(worst.to_owned());
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_symbol_confirms_a_reading_only_with_every_pin() {
        let row = |(number, name): (&str, &str)| zs_extract::PinRow {
            number: number.into(),
            name: name.into(),
            pin_type: None,
            description: String::new(),
            page: 1,
            bbox: None,
        };
        let read = |v: &[(&str, &str)]| v.iter().copied().map(row).collect::<Vec<_>>();
        let symbol = [("1", "VIN"), ("2", "GND"), ("3", "~{EN}"), ("4", "PB6/XTAL1")];
        let good = [("1", "Vin"), ("2", "GND"), ("3", "EN#"), ("4", "XTAL1")];
        assert!(named_alike(&symbol, &read(&good)));
        let mut pad = good.to_vec();
        pad.push(("EP", "GND"));
        assert!(named_alike(&symbol, &read(&pad)));
        // Another variant's column, a missing pin, a reading of a bigger package.
        let swapped = [("1", "GND"), ("2", "VIN"), ("3", "EN#"), ("4", "XTAL1")];
        assert!(!named_alike(&symbol, &read(&swapped)));
        assert!(!named_alike(&symbol, &read(&good[..3])));
        pad.push(("5", "VOUT"));
        assert!(!named_alike(&symbol, &read(&pad)));
    }
}
