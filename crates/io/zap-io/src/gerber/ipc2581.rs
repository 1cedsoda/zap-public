//! The whole product as one file of IPC-2581 revision C: stackup, copper, masks, legend, drills, outline, parts, netlist,
//! parts lists of every variant and who makes the parts. Names and nesting are those of the consortium's schema
//! (`IPC-2581C.xsd`), which the tests validate the file against.
//!
//! Three things the schema does not say, taken from the consortium's own test cases:
//! - A part on the bottom has `mirror` and `rotation`: the package is turned first and mirrored at its y axis then. We turn
//!   after mirroring, so the angle is the opposite of ours.
//! - The features of a solder mask layer are its openings, and the layer is `POSITIVE` all the same.
//! - Whoever is not known is called `UNKNOWN`.
//!
//! The schema wants every `RefDes` name and every number of an entry once in the file, over all parts lists. So only the list
//! of the first variant names the parts as the board does; the others put the variant before it, `UsbOnly:R1`, which the
//! schema allows for names. A number that a list has twice, for two stages or for a part that is not fitted, is counted:
//! `GRM155 (2)`.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Angle, Nm, Point2, Vec2, math};
use zap_geom::layers::{CopperUse, LayerKind, PhysicalLayer, Side};

use crate::gerber::Software;
use crate::gerber::bom::BomLine;
use crate::gerber::fmt::{degrees, mm};
use crate::gerber::model::{
    AperFunction, CopperSide, DrillFunction, DrillProcess, DrillSet, FabData, Flash, Hole, LayerFunction,
    Object, ObjectAttrs, PadShape, PlacedPart, Region, Stroke, copper_side,
};

mod xml;

#[cfg(test)]
mod tests;

use xml::Xml;

const UNITS: (&str, &str) = ("units", "MILLIMETER");
const UNKNOWN: &str = "UNKNOWN";
const OWNER: &str = "Owner";
/// The layer of the V-scores of a panel.
const SCORES: &str = "scores";
/// The date of a file whose build has none; the schema wants one.
const NO_DATE: &str = "1970-01-01T00:00:00Z";

/// What one variant puts on the board.
#[derive(Clone, Debug)]
pub struct Variant {
    pub name: String,
    pub data: FabData,
    /// The parts list, by instance path.
    pub lines: Vec<BomLine>,
}

/// What two variants have that one file cannot describe: they are not the same board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherBoard {
    pub variant: String,
    /// What is different, in words: `the copper of L1`.
    pub what: String,
}

/// The file for the board of `variants`, of which the first is the one the board is described by. `findings` counts what the
/// board is made in spite of. None without a variant.
pub fn write(
    variants: &[Variant],
    software: &Software,
    findings: usize,
) -> Result<Option<String>, OtherBoard> {
    let Some((main, others)) = variants.split_first() else {
        return Ok(None);
    };
    for other in others {
        if let Some(what) = difference(&main.data, &other.data) {
            return Err(OtherBoard {
                variant: other.name.clone(),
                what,
            });
        }
    }
    let file = File {
        main,
        variants,
        software,
        findings,
        shapes: BTreeMap::new(),
        widths: BTreeSet::new(),
    };
    Ok(Some(file.write()))
}

/// The first thing that makes `other` another board than `one`.
fn difference(one: &FabData, other: &FabData) -> Option<String> {
    if one.stackup != other.stackup {
        return Some("the stackup".to_owned());
    }
    for (a, b) in one.layers.iter().zip(&other.layers) {
        if a != b {
            return Some(match a.function {
                LayerFunction::Copper { .. } => format!("the copper of {}", a.name),
                LayerFunction::Profile => "the outline".to_owned(),
                _ => format!("the layer {}", a.name),
            });
        }
    }
    if one.layers.len() != other.layers.len() {
        return Some("the layers".to_owned());
    }
    if one.drills != other.drills {
        return Some("the holes".to_owned());
    }
    let places = |data: &FabData| -> BTreeMap<String, (String, Point2, Angle, Side)> {
        let all = data.parts.iter().chain(&data.unfitted);
        all.map(|p| {
            (
                p.reference.clone(),
                (p.footprint.clone(), p.position, p.rotation, p.side),
            )
        })
        .collect()
    };
    (places(one) != places(other)).then(|| "the places of the parts".to_owned())
}

/// `text` as a name of the schema: not empty, and without the colon that separates a prefix.
fn name(text: &str) -> String {
    match text.is_empty() {
        true => "NONE".to_owned(),
        false => text.replace(':', "_"),
    }
}

fn spec_of(layer: &PhysicalLayer) -> String {
    format!("SPEC_LAYER_{}", name(&layer.name))
}

fn side(side: Side) -> &'static str {
    if side.is_bottom() { "BOTTOM" } else { "TOP" }
}

/// What the part of a line is called throughout the file: what it is bought as, or what it is where nobody has chosen.
fn number(line: &BomLine) -> String {
    let maker = line.manufacturer.as_deref().unwrap_or_default();
    match &line.mpn {
        Some(mpn) => format!("{maker} {mpn}").trim().to_owned(),
        None => {
            let value = line.value.as_ref().map(|v| v.text.as_str()).unwrap_or_default();
            generic(&line.part, value, &line.footprint)
        }
    }
}

fn generic(part: &str, value: &str, footprint: &str) -> String {
    let value = if value == part { "" } else { value };
    let words = [part, value, footprint].into_iter().filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// One entry of a parts list.
struct Item<'a> {
    number: String,
    parts: Vec<&'a PlacedPart>,
    populated: bool,
    line: Option<&'a BomLine>,
}

impl Variant {
    /// Every part of the board once: those of the lines, then those nobody buys, then those that are not fitted.
    fn items(&self) -> Vec<Item<'_>> {
        let mut left: BTreeMap<&str, &PlacedPart> =
            self.data.parts.iter().map(|p| (p.path.as_str(), p)).collect();
        let mut out = Vec::new();
        for line in &self.lines {
            let parts: Vec<&PlacedPart> = line
                .references
                .iter()
                .filter_map(|path| left.remove(path.as_str()))
                .collect();
            if !parts.is_empty() {
                out.push(Item {
                    number: number(line),
                    parts,
                    populated: true,
                    line: Some(line),
                });
            }
        }
        for (parts, populated) in [
            (left.into_values().collect(), true),
            (self.data.unfitted.iter().collect(), false),
        ] {
            let mut by_number: BTreeMap<String, Vec<&PlacedPart>> = BTreeMap::new();
            let parts: Vec<&PlacedPart> = parts;
            for part in parts {
                let number = generic(&part.part, &part.value, &part.footprint);
                by_number.entry(number).or_default().push(part);
            }
            out.extend(by_number.into_iter().map(|(number, parts)| Item {
                number,
                parts,
                populated,
                line: None,
            }));
        }
        let mut taken = BTreeSet::new();
        for item in &mut out {
            let of = item.number.clone();
            let mut count = 1;
            while !taken.insert(item.number.clone()) {
                count += 1;
                item.number = format!("{of} ({count})");
            }
        }
        out
    }
}

/// The holes and pads at one place, which readers want as one thing.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Padstack {
    /// Diameter and plating of each hole.
    holes: Vec<(Nm, &'static str)>,
    /// Layer, shape and rotation of each pad.
    pads: Vec<(String, PadShape, Angle)>,
}

type Place = (i64, i64);

/// The element of a shape and its attributes.
type Primitive = (&'static str, Vec<(&'static str, String)>);

struct File<'a> {
    main: &'a Variant,
    variants: &'a [Variant],
    software: &'a Software,
    findings: usize,
    /// The shapes in use, by id.
    shapes: BTreeMap<String, Primitive>,
    /// The widths of the lines in use.
    widths: BTreeSet<Nm>,
}

impl<'a> File<'a> {
    fn write(mut self) -> String {
        // The dictionaries stand first in the file and are known last.
        let mut ecad = Xml::new(1);
        self.ecad(&mut ecad);
        let mut out = Xml::new(0);
        out.open(
            "IPC-2581",
            &[("revision", "C"), ("xmlns", "http://webstds.ipc.org/2581")],
        );
        self.content(&mut out);
        self.logistics(&mut out);
        for variant in self.variants {
            self.bom(&mut out, variant);
        }
        out.append(ecad);
        self.vendors(&mut out);
        out.close("IPC-2581");
        out.finish()
    }

    fn data(&self) -> &'a FabData {
        &self.main.data
    }

    fn date(&self) -> &str {
        self.software.date.as_deref().unwrap_or(NO_DATE)
    }

    fn content(&self, out: &mut Xml) {
        out.open("Content", &[("roleRef", OWNER)]);
        out.leaf("FunctionMode", &[("mode", "USERDEF")]);
        out.leaf("StepRef", &[("name", &self.data().name)]);
        for layer in self.layer_names() {
            out.leaf("LayerRef", &[("name", &layer)]);
        }
        for variant in self.variants {
            out.leaf("BomRef", &[("name", &variant.name)]);
        }
        if !self.numbers().is_empty() {
            out.leaf("AvlRef", &[("name", "AVL")]);
        }
        out.open("DictionaryLineDesc", &[UNITS]);
        for width in &self.widths {
            out.open("EntryLineDesc", &[("id", &line_id(*width))]);
            out.leaf("LineDesc", &[("lineEnd", "ROUND"), ("lineWidth", &mm(*width))]);
            out.close("EntryLineDesc");
        }
        out.close("DictionaryLineDesc");
        out.open("DictionaryStandard", &[UNITS]);
        for (id, (element, attrs)) in &self.shapes {
            let attrs: Vec<(&str, &str)> = attrs.iter().map(|(k, v)| (*k, v.as_str())).collect();
            out.open("EntryStandard", &[("id", id)]);
            out.leaf(element, &attrs);
            out.close("EntryStandard");
        }
        out.close("DictionaryStandard");
        out.close("Content");
    }

    fn logistics(&self, out: &mut Xml) {
        out.open("LogisticHeader", &[]);
        out.leaf("Role", &[("id", OWNER), ("roleFunction", "SENDER")]);
        out.leaf("Enterprise", &[("id", UNKNOWN), ("code", UNKNOWN)]);
        let makers: BTreeSet<String> = self.numbers().into_values().map(|(maker, _)| maker).collect();
        for maker in makers.iter().filter(|m| *m != UNKNOWN) {
            out.leaf("Enterprise", &[("id", maker), ("name", maker), ("code", UNKNOWN)]);
        }
        let person = [("name", UNKNOWN), ("enterpriseRef", UNKNOWN), ("roleRef", OWNER)];
        out.leaf("Person", &person);
        out.close("LogisticHeader");
        let software = format!("{} {}", self.software.application, self.software.version);
        let dates = (self.date(), self.date());
        out.open(
            "HistoryRecord",
            &[
                ("number", "1"),
                ("origination", dates.0),
                ("software", &software),
                ("lastChange", dates.1),
            ],
        );
        let comment = match self.findings {
            0 => String::new(),
            1 => "made in spite of 1 finding".to_owned(),
            n => format!("made in spite of {n} findings"),
        };
        out.open("FileRevision", &[("fileRevisionId", "1"), ("comment", &comment)]);
        let program = [
            ("name", self.software.application.as_str()),
            ("vendor", self.software.vendor.as_str()),
            ("revision", self.software.version.as_str()),
        ];
        out.open("SoftwarePackage", &program);
        out.leaf("Certification", &[("certificationStatus", "SELFTEST")]);
        out.close("SoftwarePackage");
        out.close("FileRevision");
        out.close("HistoryRecord");
    }

    /// The outer copper layer of a side, which parts and entries of parts lists refer to.
    fn outer(&self, side: Side) -> String {
        let stackup = &self.data().stackup;
        let layer = stackup
            .outer(LayerKind::Copper, side)
            .and_then(|i| stackup.layer(i));
        layer.map_or_else(|| "NONE".to_owned(), |l| name(&l.name))
    }

    /// What a variant calls a part in its parts list.
    fn ref_des(&self, variant: &Variant, part: &PlacedPart) -> String {
        self.own(variant, name(&part.reference))
    }

    /// `text` as the parts list of `variant` has it, once in the file.
    fn own(&self, variant: &Variant, text: String) -> String {
        match variant.name == self.main.name {
            true => text,
            false => format!("{}:{text}", name(&variant.name)),
        }
    }

    fn bom(&self, out: &mut Xml, variant: &Variant) {
        let items = variant.items();
        // The schema wants an entry in every list, and a board without parts has none.
        if items.is_empty() {
            return;
        }
        let day = self.date().split('T').next().unwrap_or_default();
        let packages = self.packages();
        out.open("Bom", &[("name", &variant.name)]);
        out.open(
            "BomHeader",
            &[("assembly", &variant.data.name), ("revision", day)],
        );
        out.leaf("StepRef", &[("name", &self.data().name)]);
        out.close("BomHeader");
        for item in items {
            let quantity = if item.populated { item.parts.len() } else { 0 };
            let pins = item.parts.first().map_or(0, |p| p.pins.len());
            let described = match (item.populated, item.line) {
                (false, _) => "not fitted",
                (true, None) => "not in the parts list",
                (true, Some(line)) => line.part.as_str(),
            };
            out.open(
                "BomItem",
                &[
                    ("OEMDesignNumberRef", &*self.own(variant, item.number.clone())),
                    ("quantity", &quantity.to_string()),
                    ("pinCount", &pins.to_string()),
                    ("category", "ELECTRICAL"),
                    ("description", described),
                ],
            );
            for part in &item.parts {
                let package = packages
                    .get(&part.reference)
                    .map_or("NONE", |(id, _)| id.as_str());
                out.leaf(
                    "RefDes",
                    &[
                        ("name", &self.ref_des(variant, part)),
                        ("packageRef", package),
                        ("populate", if item.populated { "true" } else { "false" }),
                        ("layerRef", &self.outer(part.side)),
                    ],
                );
            }
            out.open("Characteristics", &[("category", "ELECTRICAL")]);
            for (what, text) in characteristics(&item) {
                out.leaf(
                    "Textual",
                    &[
                        ("definitionSource", self.software.vendor.as_str()),
                        ("textualCharacteristicName", what),
                        ("textualCharacteristicValue", &text),
                    ],
                );
            }
            out.close("Characteristics");
            out.close("BomItem");
        }
        out.close("Bom");
    }

    /// Who makes which part under which number, by what the part is called in the file.
    fn numbers(&self) -> BTreeMap<String, (String, String)> {
        let mut out = BTreeMap::new();
        for variant in self.variants {
            for item in variant.items() {
                let Some(line) = item.line else { continue };
                let Some(mpn) = line.mpn.clone().filter(|m| !m.is_empty()) else {
                    continue;
                };
                let maker = line.manufacturer.clone().filter(|m| !m.is_empty());
                let maker = maker.unwrap_or_else(|| UNKNOWN.to_owned());
                out.insert(self.own(variant, item.number), (maker, mpn));
            }
        }
        out
    }

    fn vendors(&self, out: &mut Xml) {
        let numbers = self.numbers();
        if numbers.is_empty() {
            return;
        }
        out.open("Avl", &[("name", "AVL")]);
        let header = [
            ("title", self.data().name.as_str()),
            ("source", self.software.vendor.as_str()),
            ("author", UNKNOWN),
            ("datetime", self.date()),
            ("version", "1"),
        ];
        out.leaf("AvlHeader", &header);
        for (number, (maker, mpn)) in &numbers {
            out.open("AvlItem", &[("OEMDesignNumber", number)]);
            out.open("AvlVmpn", &[("qualified", "false"), ("chosen", "true")]);
            out.leaf("AvlMpn", &[("name", &name(mpn)), ("rank", "1")]);
            out.leaf("AvlVendor", &[("enterpriseRef", maker)]);
            out.close("AvlVmpn");
            out.close("AvlItem");
        }
        out.close("Avl");
    }

    fn ecad(&mut self, out: &mut Xml) {
        let data = self.data();
        out.open("Ecad", &[("name", &name(&data.name))]);
        self.specs(out);
        out.open("CadData", &[]);
        self.layers(out);
        self.stackup(out);
        self.step(out);
        out.close("CadData");
        out.close("Ecad");
    }

    fn specs(&self, out: &mut Xml) {
        out.open("CadHeader", &[UNITS]);
        for layer in self.data().stackup.layers() {
            out.open("Spec", &[("name", &spec_of(layer))]);
            // The material of a mask or a legend is its colour.
            let what: &[(&str, &str)] = match layer.kind {
                LayerKind::Mask | LayerKind::Silk => &[("type", "OTHER"), ("comment", "COLOR")],
                _ => &[("type", "MATERIAL")],
            };
            out.open("General", what);
            out.leaf("Property", &[("text", &layer.material)]);
            out.close("General");
            if let Some(weight) = layer.copper_weight {
                let ounces = mm(Nm(i64::from(weight.0) * 1_000));
                out.open("Conductor", &[("type", "WEIGHT")]);
                out.leaf("Property", &[("value", &ounces), ("unit", "OZ")]);
                out.close("Conductor");
            }
            out.close("Spec");
        }
        for set in self
            .data()
            .drills
            .iter()
            .filter(|s| s.process == DrillProcess::Back)
        {
            // One end is an outer layer, the other the first one that stays joined.
            let (start, keep) = if set.from == 1 {
                (set.from, set.to)
            } else {
                (set.to, set.from)
            };
            out.open("Spec", &[("name", &format!("SPEC_{}", drill_name(set)))]);
            for (what, position) in [("START_LAYER", start), ("MUST_NOT_CUT_LAYER", keep)] {
                out.open("Backdrill", &[("type", what)]);
                out.leaf("Property", &[("layerOrGroupRef", &self.copper_name(position))]);
                out.close("Backdrill");
            }
            out.close("Spec");
        }
        for protection in self.protections() {
            out.open("Spec", &[("name", &protection_spec(protection))]);
            out.open("General", &[("type", "STANDARD"), ("comment", "VIA_PROTECTION")]);
            out.leaf("Property", &[("text", &format!("IPC-4761 type {protection}"))]);
            out.close("General");
            out.close("Spec");
        }
        out.close("CadHeader");
    }

    fn protections(&self) -> BTreeSet<&'static str> {
        let holes = self.data().drills.iter().flat_map(|set| &set.holes);
        holes
            .filter_map(|h| h.protection)
            .filter(|p| *p != "None")
            .collect()
    }

    /// The copper layer at a position counted from 1.
    fn copper_name(&self, position: usize) -> String {
        let stackup = &self.data().stackup;
        let index = stackup.copper().get(position.saturating_sub(1)).copied();
        let layer = index.and_then(|i| stackup.layer(i));
        layer.map_or_else(|| "NONE".to_owned(), |l| name(&l.name))
    }

    fn scores(&self) -> Vec<&'a Object> {
        let objects = self.data().layers.iter().flat_map(|l| &l.objects);
        objects
            .filter(|o| function(o) == Some(AperFunction::Score))
            .collect()
    }

    fn layer_names(&self) -> Vec<String> {
        let data = self.data();
        let mut out: Vec<String> = data.stackup.layers().iter().map(|l| name(&l.name)).collect();
        out.extend(data.drills.iter().map(drill_name));
        if !self.scores().is_empty() {
            out.push(SCORES.to_owned());
        }
        out
    }

    fn layers(&self, out: &mut Xml) {
        let data = self.data();
        let stackup = &data.stackup;
        let positive = ("polarity", "POSITIVE");
        for (i, layer) in stackup.layers().iter().enumerate() {
            let function = match (layer.kind, layer.copper_use) {
                (LayerKind::Copper, Some(CopperUse::Signal)) => "SIGNAL",
                (LayerKind::Copper, Some(CopperUse::Plane)) => "PLANE",
                (LayerKind::Copper, Some(CopperUse::Mixed)) => "MIXED",
                (LayerKind::Copper, None) => "CONDUCTOR",
                (LayerKind::Dielectric, _) => "DIELBASE",
                (LayerKind::Mask, _) => "SOLDERMASK",
                (LayerKind::Silk, _) => "SILKSCREEN",
                (LayerKind::Paste, _) => "SOLDERPASTE",
            };
            let place = match stackup.copper_position(i) {
                Some(position) => match copper_side(position + 1, data.copper_count) {
                    CopperSide::Top => "TOP",
                    CopperSide::Inner => "INTERNAL",
                    CopperSide::Bottom => "BOTTOM",
                },
                None => stackup.side_of(i).map_or("INTERNAL", side),
            };
            let named = [
                ("name", &*name(&layer.name)),
                ("layerFunction", function),
                ("side", place),
                positive,
            ];
            out.open("Layer", &named);
            out.leaf("SpecRef", &[("id", &spec_of(layer))]);
            out.close("Layer");
        }
        for set in &data.drills {
            let own = drill_name(set);
            out.open(
                "Layer",
                &[
                    ("name", &own),
                    ("layerFunction", "DRILL"),
                    ("side", "ALL"),
                    positive,
                ],
            );
            if set.process == DrillProcess::Back {
                out.leaf("SpecRef", &[("id", &format!("SPEC_{own}"))]);
            }
            let (from, to) = (self.copper_name(set.from), self.copper_name(set.to));
            out.leaf("Span", &[("fromLayer", &from), ("toLayer", &to)]);
            out.close("Layer");
        }
        if !self.scores().is_empty() {
            out.leaf(
                "Layer",
                &[
                    ("name", SCORES),
                    ("layerFunction", "V_CUT"),
                    ("side", "ALL"),
                    positive,
                ],
            );
        }
    }

    fn stackup(&self, out: &mut Xml) {
        let data = self.data();
        let exact = [("tolPlus", "0"), ("tolMinus", "0")];
        let thickness = mm(data.thickness);
        let mut attrs = vec![("name", "PRIMARY"), ("overallThickness", thickness.as_str())];
        attrs.extend(exact);
        attrs.extend([("whereMeasured", "MASK"), ("stackupStatus", "PROPOSED")]);
        out.open("Stackup", &attrs);
        let mut attrs = vec![("name", "GROUP_PRIMARY"), ("thickness", thickness.as_str())];
        attrs.extend(exact);
        out.open("StackupGroup", &attrs);
        let made = data
            .stackup
            .layers()
            .iter()
            .filter(|l| l.kind != LayerKind::Paste);
        for (i, layer) in made.enumerate() {
            let (own, thickness, sequence) = (name(&layer.name), mm(layer.thickness), (i + 1).to_string());
            let mut attrs = vec![("layerOrGroupRef", own.as_str()), ("thickness", &thickness)];
            attrs.extend(exact);
            attrs.push(("sequence", &sequence));
            out.open("StackupLayer", &attrs);
            out.leaf("SpecRef", &[("id", &spec_of(layer))]);
            out.close("StackupLayer");
        }
        out.close("StackupGroup");
        out.close("Stackup");
    }

    fn step(&mut self, out: &mut Xml) {
        let main = self.main;
        let data = &main.data;
        let (stacks, stack_at) = padstacks(data);
        out.open(
            "Step",
            &[("name", &data.name), ("type", "BOARD"), ("stackupRef", "PRIMARY")],
        );
        for (stack, id) in &stacks {
            self.padstack(out, stack, id);
        }
        out.leaf("Datum", &[("x", "0"), ("y", "0")]);
        self.profile(out);
        let packages = self.packages();
        let mut written = BTreeSet::new();
        for (id, part) in packages.values() {
            if written.insert(id) {
                self.package(out, id, part);
            }
        }
        let numbers: BTreeMap<&str, String> = main
            .items()
            .into_iter()
            .flat_map(|item| {
                let number = item.number;
                item.parts
                    .into_iter()
                    .map(move |p| (p.reference.as_str(), number.clone()))
            })
            .collect();
        for part in board_parts(data) {
            let package = packages
                .get(&part.reference)
                .map_or("NONE", |(id, _)| id.as_str());
            let number = numbers
                .get(part.reference.as_str())
                .map_or(UNKNOWN, String::as_str);
            self.component(out, part, package, number);
        }
        nets(out, data);
        self.features(out, &stack_at);
        out.close("Step");
    }

    fn padstack(&mut self, out: &mut Xml, stack: &Padstack, id: &str) {
        out.open("PadStackDef", &[("name", id)]);
        for (i, (diameter, plating)) in stack.holes.iter().enumerate() {
            out.leaf(
                "PadstackHoleDef",
                &[
                    ("name", &format!("{id}_{}", i + 1)),
                    ("diameter", &mm(*diameter)),
                    ("platingStatus", plating),
                    ("plusTol", "0"),
                    ("minusTol", "0"),
                    ("x", "0"),
                    ("y", "0"),
                ],
            );
        }
        for (layer, shape, rotation) in &stack.pads {
            out.open("PadstackPadDef", &[("layerRef", layer), ("padUse", "REGULAR")]);
            turned(out, *rotation);
            location(out, Point2::ORIGIN);
            self.shape(out, *shape);
            out.close("PadstackPadDef");
        }
        out.close("PadStackDef");
    }

    fn profile(&mut self, out: &mut Xml) {
        let data = &self.main.data;
        let strokes = data
            .layers
            .iter()
            .flat_map(|l| &l.objects)
            .filter_map(|o| match o {
                Object::Stroke(s) if s.function == Some(AperFunction::Profile) => Some(s),
                _ => None,
            });
        let mut rings = strokes.map(|s| s.points.as_slice()).peekable();
        if rings.peek().is_none() {
            return;
        }
        out.open("Profile", &[]);
        for (i, ring) in rings.enumerate() {
            polygon(out, if i == 0 { "Polygon" } else { "Cutout" }, ring);
        }
        out.close("Profile");
    }

    /// The package of each part by its reference, and a part that shows it. Parts whose footprints have one name and other
    /// pads have packages of their own.
    fn packages(&self) -> BTreeMap<String, (String, &'a PlacedPart)> {
        let mut known: BTreeMap<&str, Vec<&'a PlacedPart>> = BTreeMap::new();
        let mut out = BTreeMap::new();
        for part in board_parts(self.data()) {
            let of_name = known.entry(part.footprint.as_str()).or_default();
            let same = of_name.iter().position(|p| p.is_same_package(part));
            let position = same.unwrap_or_else(|| {
                of_name.push(part);
                of_name.len() - 1
            });
            let id = match position {
                0 => name(&part.footprint),
                n => format!("{}_{}", name(&part.footprint), n + 1),
            };
            out.insert(part.reference.clone(), (id, of_name[position]));
        }
        out
    }

    fn package(&mut self, out: &mut Xml, id: &str, part: &PlacedPart) {
        let first = part.first_pin().map(|p| name(&p.pad));
        let height = mm(part.height);
        let mut attrs = vec![("name", id), ("type", "OTHER")];
        attrs.extend(first.as_deref().map(|pin| ("pinOne", pin)));
        attrs.extend([("pinOneOrientation", "OTHER"), ("height", height.as_str())]);
        out.open("Package", &attrs);
        out.open("Outline", &[]);
        match part.outline.len() {
            0..3 => polygon(out, "Polygon", &[Point2::ORIGIN; 3]),
            _ => polygon(out, "Polygon", &part.outline),
        }
        self.line(out, Nm::ZERO);
        out.close("Outline");
        for pin in &part.pins {
            let (kind, mount) = match pin.through {
                true => ("THRU", "THROUGH_HOLE_PIN"),
                false => ("SURFACE", "SURFACE_MOUNT_PAD"),
            };
            let electrical = if pin.pin.is_some() {
                "ELECTRICAL"
            } else {
                "UNDEFINED"
            };
            let attrs = [
                ("number", &*name(&pin.pad)),
                ("type", kind),
                ("electricalType", electrical),
                ("mountType", mount),
            ];
            out.open("Pin", &attrs);
            match pin.land.as_slice() {
                [] => {
                    turned(out, pin.rotation);
                    location(out, pin.own);
                    self.shape(out, pin.shape);
                }
                land => {
                    location(out, Point2::ORIGIN);
                    contour(out, land, &[]);
                }
            }
            out.close("Pin");
        }
        out.close("Package");
    }

    fn component(&self, out: &mut Xml, part: &PlacedPart, package: &str, number: &str) {
        let mount = match (part.tht, part.smd) {
            (true, _) => "THMT",
            (false, true) => "SMT",
            (false, false) => "OTHER",
        };
        out.open(
            "Component",
            &[
                ("refDes", &*name(&part.reference)),
                ("packageRef", package),
                ("part", number),
                ("layerRef", &self.outer(part.side)),
                ("mountType", mount),
                ("height", &mm(part.height)),
            ],
        );
        match part.side.is_bottom() {
            true => {
                let rotation = degrees(Angle(-part.rotation.0).normalized());
                out.leaf("Xform", &[("rotation", &rotation), ("mirror", "true")]);
            }
            false => turned(out, part.rotation),
        }
        location(out, part.position);
        out.close("Component");
    }

    fn features(&mut self, out: &mut Xml, stack_at: &BTreeMap<Place, String>) {
        let main = self.main;
        let data = &main.data;
        let listed: BTreeSet<&str> = board_parts(data).map(|p| p.reference.as_str()).collect();
        for layer in &data.layers {
            let is_copper = matches!(layer.function, LayerFunction::Copper { .. });
            if matches!(layer.function, LayerFunction::Profile | LayerFunction::Score)
                || layer.objects.is_empty()
            {
                continue;
            }
            out.open("LayerFeature", &[("layerRef", &name(&layer.name))]);
            let same = |a: &Object, b: &Object| {
                function(a) == function(b)
                    && attrs(a).net == attrs(b).net
                    && attrs(a).component == attrs(b).component
            };
            for set in layer.objects.chunk_by(same) {
                let (Some(what), of) = (set.first().map(function), set.first().map(attrs)) else {
                    continue;
                };
                let mut own: Vec<(&str, String)> = Vec::new();
                let net = of.and_then(|a| a.net.as_ref()).filter(|n| !n.is_empty());
                own.extend(net.map(|n| ("net", name(n))));
                let usage = match what {
                    Some(AperFunction::SmdPad | AperFunction::ComponentPad) if is_copper => {
                        Some("TERMINATION")
                    }
                    Some(AperFunction::ViaPad) if is_copper => Some("VIA"),
                    Some(AperFunction::Fiducial) if is_copper => Some("FIDUCIAL"),
                    _ => None,
                };
                own.extend(usage.map(|u| ("padUsage", u.to_owned())));
                let component = of.and_then(|a| a.component.as_ref());
                own.extend(component.map(|c| ("componentRef", name(c))));
                let own: Vec<(&str, &str)> = own.iter().map(|(k, v)| (*k, v.as_str())).collect();
                out.open("Set", &own);
                for object in set {
                    match object {
                        Object::Flash(flash) => {
                            let place = (flash.at.x.0, flash.at.y.0);
                            let stack = stack_at.get(&place).filter(|_| is_copper);
                            self.pad(out, flash, stack, &listed);
                        }
                        Object::Region(region) => area(out, region, &listed),
                        Object::Stroke(stroke) => self.stroke(out, stroke),
                    }
                }
                out.close("Set");
            }
            out.close("LayerFeature");
        }
        self.holes(out, stack_at);
        let scores = self.scores();
        if !scores.is_empty() {
            out.open("LayerFeature", &[("layerRef", SCORES)]);
            out.open("Set", &[]);
            for object in scores {
                if let Object::Stroke(stroke) = object {
                    self.stroke(out, stroke);
                }
            }
            out.close("Set");
            out.close("LayerFeature");
        }
    }

    fn holes(&mut self, out: &mut Xml, stack_at: &BTreeMap<Place, String>) {
        let main = self.main;
        let mut count = 0;
        for set in &main.data.drills {
            out.open("LayerFeature", &[("layerRef", &drill_name(set))]);
            for hole in &set.holes {
                count += 1;
                let id = format!("H{count}");
                let mut own: Vec<(&str, String)> = Vec::new();
                let net = hole.attrs.net.as_ref().filter(|n| !n.is_empty());
                own.extend(net.map(|n| ("net", name(n))));
                let stack = stack_at.get(&(hole.at.x.0, hole.at.y.0));
                own.extend(
                    stack
                        .filter(|_| hole.end.is_none())
                        .map(|s| ("geometry", s.clone())),
                );
                own.extend(hole.attrs.component.as_ref().map(|c| ("componentRef", name(c))));
                let own: Vec<(&str, &str)> = own.iter().map(|(k, v)| (*k, v.as_str())).collect();
                out.open("Set", &own);
                self.hole(out, set, hole, &id);
                out.close("Set");
            }
            out.close("LayerFeature");
        }
    }

    fn hole(&mut self, out: &mut Xml, set: &DrillSet, hole: &Hole, id: &str) {
        let made = [
            ("name", id),
            ("platingStatus", plating(set, hole)),
            ("plusTol", "0"),
            ("minusTol", "0"),
        ];
        let Some(end) = hole.end else {
            let (diameter, x, y) = (mm(hole.diameter), mm(hole.at.x), mm(hole.at.y));
            let mut attrs = made.to_vec();
            attrs.extend([("diameter", diameter.as_str()), ("x", &x), ("y", &y)]);
            match hole.protection.filter(|p| *p != "None") {
                Some(protection) => {
                    out.open("Hole", &attrs);
                    out.leaf("SpecRef", &[("id", &protection_spec(protection))]);
                    out.close("Hole");
                }
                None => out.leaf("Hole", &attrs),
            }
            return;
        };
        let along = Vec2::new(Nm(end.x.0 - hole.at.x.0), Nm(end.y.0 - hole.at.y.0));
        let (length, rotation) = match (along.x.0, along.y.0) {
            (x, 0) => (x.abs(), Angle::ZERO),
            (0, y) => (y.abs(), Angle::RIGHT),
            (x, y) => {
                let turn = Angle::from_radians_f64(math::atan2(y as f64, x as f64));
                (
                    math::hypot(x as f64, y as f64).round() as i64,
                    turn.unwrap_or(Angle::ZERO),
                )
            }
        };
        let center = Point2::new(Nm(hole.at.x.0 + along.x.0 / 2), Nm(hole.at.y.0 + along.y.0 / 2));
        out.open("SlotCavity", &made);
        location(out, center);
        turned(out, rotation);
        // The schema takes a reference to the dictionary here too; the reader `ipc2581` wants the shape itself.
        let (width, height) = (mm(Nm(length + hole.diameter.0)), mm(hole.diameter));
        out.leaf("Oval", &[("width", &width), ("height", &height)]);
        out.close("SlotCavity");
    }

    fn pad(&mut self, out: &mut Xml, flash: &Flash, stack: Option<&String>, listed: &BTreeSet<&str>) {
        let stack = stack.map(|s| ("padstackDefRef", s.as_str()));
        out.open("Pad", stack.as_slice());
        turned(out, flash.rotation);
        location(out, flash.at);
        self.shape(out, flash.shape);
        pin_ref(out, &flash.attrs, listed);
        out.close("Pad");
    }

    fn stroke(&mut self, out: &mut Xml, stroke: &Stroke) {
        let Some((first, rest)) = stroke.points.split_first() else {
            return;
        };
        out.open("Features", &[]);
        out.open("Polyline", &[]);
        out.leaf("PolyBegin", &[("x", &mm(first.x)), ("y", &mm(first.y))]);
        let closing = (stroke.closed || rest.is_empty()).then_some(first);
        for p in rest.iter().chain(closing) {
            out.leaf("PolyStepSegment", &[("x", &mm(p.x)), ("y", &mm(p.y))]);
        }
        self.line(out, stroke.width);
        out.close("Polyline");
        out.close("Features");
    }

    /// Refers to the line of `width`, which the dictionary gets.
    fn line(&mut self, out: &mut Xml, width: Nm) {
        self.widths.insert(width);
        out.leaf("LineDescRef", &[("id", &line_id(width))]);
    }

    /// Refers to `shape`, which the dictionary gets.
    fn shape(&mut self, out: &mut Xml, shape: PadShape) {
        let size = |w: Nm, h: Nm| vec![("width", mm(w)), ("height", mm(h))];
        let (id, element, attrs) = match shape {
            PadShape::Circle { diameter } => (
                format!("CIRCLE_{}", mm(diameter)),
                "Circle",
                vec![("diameter", mm(diameter))],
            ),
            PadShape::Rect { w, h } => (format!("RECT_{}x{}", mm(w), mm(h)), "RectCenter", size(w, h)),
            PadShape::Obround { w, h } => (format!("OVAL_{}x{}", mm(w), mm(h)), "Oval", size(w, h)),
            PadShape::RoundRect { w, h, r } => {
                let mut attrs = size(w, h);
                attrs.push(("radius", mm(r)));
                let corners = ["upperRight", "upperLeft", "lowerLeft", "lowerRight"];
                attrs.extend(corners.map(|corner| (corner, "true".to_owned())));
                (
                    format!("ROUNDRECT_{}x{}x{}", mm(w), mm(h), mm(r)),
                    "RectRound",
                    attrs,
                )
            }
        };
        out.leaf("StandardPrimitiveRef", &[("id", &id)]);
        self.shapes.entry(id).or_insert((element, attrs));
    }
}

/// Every part of the board, fitted or not.
fn board_parts(data: &FabData) -> impl Iterator<Item = &PlacedPart> {
    data.parts.iter().chain(&data.unfitted)
}

/// What a parts list says of an entry beside its number.
fn characteristics(item: &Item<'_>) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let mut say = |what, text: &str| {
        if !text.is_empty() {
            out.push((what, text.to_owned()));
        }
    };
    match (item.line, item.parts.first()) {
        (Some(line), _) => {
            say("Value", line.value.as_ref().map_or("", |v| v.text.as_str()));
            say("Package", &line.package);
            say("Manufacturer", line.manufacturer.as_deref().unwrap_or_default());
            say(
                "Manufacturer part number",
                line.mpn.as_deref().unwrap_or_default(),
            );
            say("Market", line.market_text());
            if let Some(supply) = &line.supply {
                say("Distributor", &supply.distributor);
                say("SKU", &supply.sku);
                say("Alternates", &supply.alternates.join("; "));
            }
        }
        (None, Some(part)) => {
            say("Value", &part.value);
            say("Package", &part.package);
        }
        (None, None) => {}
    }
    out
}

/// The padstacks of the round holes, and which one is where.
fn padstacks(data: &FabData) -> (BTreeMap<Padstack, String>, BTreeMap<Place, String>) {
    let mut at: BTreeMap<Place, Padstack> = BTreeMap::new();
    for set in data.drills.iter().filter(|s| s.plated) {
        for hole in set.holes.iter().filter(|h| h.end.is_none()) {
            let stack = at.entry((hole.at.x.0, hole.at.y.0)).or_insert_with(|| Padstack {
                holes: Vec::new(),
                pads: Vec::new(),
            });
            stack.holes.push((hole.diameter, plating(set, hole)));
        }
    }
    for layer in &data.layers {
        if !matches!(layer.function, LayerFunction::Copper { .. }) {
            continue;
        }
        for object in &layer.objects {
            let Object::Flash(flash) = object else { continue };
            let is_of_a_hole = matches!(
                flash.function,
                Some(AperFunction::ViaPad | AperFunction::ComponentPad)
            );
            if let Some(stack) = at.get_mut(&(flash.at.x.0, flash.at.y.0)).filter(|_| is_of_a_hole) {
                let pad = (name(&layer.name), flash.shape, flash.rotation);
                // Vias that stand on each other have a pad each on the layer they share.
                if !stack.pads.contains(&pad) {
                    stack.pads.push(pad);
                }
            }
        }
    }
    let kinds: BTreeSet<&Padstack> = at.values().collect();
    let ids = kinds.into_iter().enumerate();
    let ids: BTreeMap<Padstack, String> = ids
        .map(|(i, s)| (s.clone(), format!("PADSTACK_{}", i + 1)))
        .collect();
    let places = at
        .iter()
        .filter_map(|(place, stack)| Some((*place, ids.get(stack)?.clone())));
    let places = places.collect();
    (ids, places)
}

/// The pins of each net, by name of the net.
fn nets(out: &mut Xml, data: &FabData) {
    let mut nets: BTreeMap<&str, BTreeSet<(&str, &str)>> = BTreeMap::new();
    for part in board_parts(data) {
        for pin in part.pins.iter().filter(|p| !p.net.is_empty()) {
            nets.entry(&pin.net)
                .or_default()
                .insert((&part.reference, &pin.pad));
        }
    }
    for (net, pins) in nets {
        out.open("LogicalNet", &[("name", &name(net))]);
        for (part, pad) in pins {
            out.leaf("PinRef", &[("componentRef", &name(part)), ("pin", &name(pad))]);
        }
        out.close("LogicalNet");
    }
}

fn drill_name(set: &DrillSet) -> String {
    format!("DRILL_{}", set.file_suffix())
}

fn line_id(width: Nm) -> String {
    format!("ROUND_{}", mm(width))
}

fn protection_spec(protection: &str) -> String {
    format!("SPEC_VIA_PROTECTION_{protection}")
}

fn plating(set: &DrillSet, hole: &Hole) -> &'static str {
    match (set.plated, hole.function) {
        (false, _) => "NONPLATED",
        (true, DrillFunction::ViaDrill) if hole.protection == Some("VII") => "VIA_CAPPED",
        (true, DrillFunction::ViaDrill) => "VIA",
        (true, _) => "PLATED",
    }
}

fn function(object: &Object) -> Option<AperFunction> {
    match object {
        Object::Flash(o) => o.function,
        Object::Stroke(o) => o.function,
        Object::Region(o) => o.function,
    }
}

fn attrs(object: &Object) -> &ObjectAttrs {
    match object {
        Object::Flash(o) => &o.attrs,
        Object::Stroke(o) => &o.attrs,
        Object::Region(o) => &o.attrs,
    }
}

fn turned(out: &mut Xml, rotation: Angle) {
    let rotation = rotation.normalized();
    if rotation != Angle::ZERO {
        out.leaf("Xform", &[("rotation", &degrees(rotation))]);
    }
}

fn location(out: &mut Xml, at: Point2) {
    out.leaf("Location", &[("x", &mm(at.x)), ("y", &mm(at.y))]);
}

/// Which pin a pad is of; the marks for cameras are of no part in the lists.
fn pin_ref(out: &mut Xml, attrs: &ObjectAttrs, listed: &BTreeSet<&str>) {
    if let Some(pin) = attrs
        .pin
        .as_ref()
        .filter(|p| listed.contains(p.reference.as_str()))
    {
        let (part, pad) = (name(&pin.reference), name(&pin.pad));
        out.leaf("PinRef", &[("componentRef", &part), ("pin", &pad)]);
    }
}

/// A filled area: a pad with an outline of its own, or copper of a net.
fn area(out: &mut Xml, region: &Region, listed: &BTreeSet<&str>) {
    let element = if region.attrs.pin.is_some() {
        "Pad"
    } else {
        "Features"
    };
    out.open(element, &[]);
    location(out, Point2::ORIGIN);
    contour(out, &region.outer, &region.holes);
    pin_ref(out, &region.attrs, listed);
    out.close(element);
}

fn contour(out: &mut Xml, outer: &[Point2], holes: &[Vec<Point2>]) {
    out.open("Contour", &[]);
    polygon(out, "Polygon", outer);
    for hole in holes {
        polygon(out, "Cutout", hole);
    }
    out.close("Contour");
}

fn polygon(out: &mut Xml, element: &str, ring: &[Point2]) {
    let Some((first, rest)) = ring.split_first() else {
        return;
    };
    out.open(element, &[]);
    out.leaf("PolyBegin", &[("x", &mm(first.x)), ("y", &mm(first.y))]);
    let closing = (rest.last() != Some(first)).then_some(first);
    for p in rest.iter().chain(closing) {
        out.leaf("PolyStepSegment", &[("x", &mm(p.x)), ("y", &mm(p.y))]);
    }
    out.close(element);
}
