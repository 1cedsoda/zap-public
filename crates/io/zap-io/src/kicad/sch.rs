//! A `.kicad_sch` file (KiCad 6 to 9) as plain data: library symbols, placed symbols with their fields and
//! per-sheet-instance references, wires, junctions, no-connect flags, labels and hierarchical sheets.
//! Coordinates are KiCad's (millimeters as nanometers, +y down).

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm};

use crate::kicad::error::KicadError;
use crate::kicad::sexpr::Sexpr;
use crate::kicad::symbol::LibSymbol;

#[cfg(test)]
mod tests;

/// A point in KiCad coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pt {
    pub x: i64,
    pub y: i64,
}

impl Pt {
    pub fn new(x: Nm, y: Nm) -> Pt {
        Pt { x: x.0, y: y.0 }
    }
}

/// Where a placed symbol is and how it is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Orient {
    pub at: Pt,
    /// Counterclockwise as seen on screen.
    pub angle: Angle,
    /// Mirrored across the horizontal axis (`(mirror x)`), after the rotation.
    pub mirror_x: bool,
    /// Mirrored across the vertical axis (`(mirror y)`).
    pub mirror_y: bool,
}

impl Orient {
    /// A library point (+y up) in the sheet (+y down).
    pub fn apply(&self, (x, y): (Nm, Nm)) -> Pt {
        let (x, y) = (x.0, -y.0);
        let (mut rx, mut ry) = match self.angle.quarter_turns().unwrap_or(0) {
            // Counterclockwise on screen, where +y points down.
            1 => (y, -x),
            2 => (-x, -y),
            3 => (-y, x),
            _ => (x, y),
        };
        if self.mirror_x {
            ry = -ry;
        }
        if self.mirror_y {
            rx = -rx;
        }
        Pt {
            x: self.at.x + rx,
            y: self.at.y + ry,
        }
    }
}

/// A placed symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolInst {
    pub lib_id: String,
    pub orient: Orient,
    pub unit: u32,
    pub uuid: String,
    /// The `Reference` property; the per-instance reference is in `instances`.
    pub reference: String,
    pub value: String,
    pub footprint: String,
    /// The other properties, in file order (`Datasheet`, `LCSC`, ..), without `ki_` ones.
    pub fields: Vec<(String, String)>,
    /// `(sheet instance path, reference, unit)` from the symbol's `instances` block (KiCad 7+).
    pub instances: Vec<(String, String, u32)>,
    pub on_board: bool,
    pub in_bom: bool,
    pub dnp: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LabelKind {
    Local,
    Global,
    Hierarchical,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub kind: LabelKind,
    pub name: String,
    pub at: Pt,
    /// `input`, `output`, `bidirectional`, `tri_state`, `passive` for global and hierarchical labels.
    pub shape: String,
}

/// A hierarchical sheet symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub uuid: String,
    pub name: String,
    pub file: String,
    pub pins: Vec<(String, Pt)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schematic {
    pub version: u32,
    pub uuid: String,
    pub lib_symbols: BTreeMap<String, LibSymbol>,
    pub symbols: Vec<SymbolInst>,
    pub wires: Vec<(Pt, Pt)>,
    pub buses: usize,
    pub junctions: Vec<Pt>,
    pub no_connects: Vec<Pt>,
    pub labels: Vec<Label>,
    pub sheets: Vec<Sheet>,
    /// KiCad 6's root `symbol_instances`: symbol path (`/sheet uuid/../symbol uuid`) to (reference, unit).
    pub symbol_instances: BTreeMap<String, (String, u32)>,
}

fn pt(node: &Sexpr) -> Option<Pt> {
    Some(Pt::new(node.mm(0)?, node.mm(1)?))
}

impl Schematic {
    pub fn parse(root: &Sexpr) -> Result<Schematic, KicadError> {
        if root.head() != Some("kicad_sch") {
            return Err(KicadError::format(
                "kicad_sch".to_owned(),
                root.head().unwrap_or("").to_owned(),
            ));
        }
        let mut s = Schematic {
            version: root.value("version").and_then(|v| v.parse().ok()).unwrap_or(0),
            uuid: root.value("uuid").unwrap_or("").to_owned(),
            ..Schematic::default()
        };
        if let Some(lib) = root.child("lib_symbols") {
            for sym in lib.children("symbol") {
                let sym = LibSymbol::parse(sym);
                s.lib_symbols.insert(sym.id.clone(), sym);
            }
        }
        for item in root.items().iter().skip(1) {
            match item.head() {
                Some("symbol") => {
                    if let Some(sym) = symbol(item) {
                        s.symbols.push(sym);
                    }
                }
                Some("wire") => {
                    let pts: Vec<Pt> = item
                        .child("pts")
                        .map(|p| p.children("xy").filter_map(pt).collect())
                        .unwrap_or_default();
                    for w in pts.windows(2) {
                        s.wires.push((w[0], w[1]));
                    }
                }
                Some("bus") => s.buses += 1,
                Some("junction") => s.junctions.extend(item.child("at").and_then(pt)),
                Some("no_connect") => s.no_connects.extend(item.child("at").and_then(pt)),
                Some(head @ ("label" | "global_label" | "hierarchical_label")) => {
                    let kind = match head {
                        "global_label" => LabelKind::Global,
                        "hierarchical_label" => LabelKind::Hierarchical,
                        _ => LabelKind::Local,
                    };
                    if let (Some(name), Some(at)) = (item.arg(0), item.child("at").and_then(pt)) {
                        s.labels.push(Label {
                            kind,
                            name: name.to_owned(),
                            at,
                            shape: item.value("shape").unwrap_or("").to_owned(),
                        });
                    }
                }
                Some("sheet") => s.sheets.push(sheet(item)),
                Some("symbol_instances") => {
                    for path in item.children("path") {
                        let reference = path.value("reference").unwrap_or("").to_owned();
                        let unit = path.value("unit").and_then(|u| u.parse().ok()).unwrap_or(1);
                        s.symbol_instances
                            .insert(path.arg(0).unwrap_or("").to_owned(), (reference, unit));
                    }
                }
                _ => {}
            }
        }
        Ok(s)
    }
}

fn properties(node: &Sexpr) -> Vec<(String, String)> {
    node.children("property")
        .filter_map(|p| Some((p.arg(0)?.to_owned(), p.arg(1)?.to_owned())))
        .collect()
}

fn yes(node: &Sexpr, head: &str, default: bool) -> bool {
    node.value(head).map_or(default, |v| v == "yes")
}

fn symbol(node: &Sexpr) -> Option<SymbolInst> {
    let at = node.child("at")?;
    let mirror = node.value("mirror").unwrap_or("");
    let props = properties(node);
    let get = |k: &str| {
        props
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let mut instances = Vec::new();
    if let Some(inst) = node.child("instances") {
        for project in inst.children("project") {
            for path in project.children("path") {
                instances.push((
                    path.arg(0).unwrap_or("").to_owned(),
                    path.value("reference").unwrap_or("").to_owned(),
                    path.value("unit").and_then(|u| u.parse().ok()).unwrap_or(1),
                ));
            }
        }
    }
    Some(SymbolInst {
        lib_id: node.value("lib_id")?.to_owned(),
        orient: Orient {
            at: pt(at)?,
            angle: at.angle(2).unwrap_or(Angle::ZERO),
            mirror_x: mirror == "x",
            mirror_y: mirror == "y",
        },
        unit: node.value("unit").and_then(|u| u.parse().ok()).unwrap_or(1),
        uuid: node.value("uuid").unwrap_or("").to_owned(),
        reference: get("Reference"),
        value: get("Value"),
        footprint: get("Footprint"),
        fields: props
            .iter()
            .filter(|(k, _)| {
                !matches!(k.as_str(), "Reference" | "Value" | "Footprint") && !k.starts_with("ki_")
            })
            .cloned()
            .collect(),
        instances,
        on_board: yes(node, "on_board", true),
        in_bom: yes(node, "in_bom", true),
        dnp: yes(node, "dnp", false),
    })
}

fn sheet(node: &Sexpr) -> Sheet {
    let props = properties(node);
    let get = |a: &str, b: &str| {
        props
            .iter()
            .find(|(n, _)| n == a || n == b)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    Sheet {
        uuid: node.value("uuid").unwrap_or("").to_owned(),
        name: get("Sheetname", "Sheet name"),
        file: get("Sheetfile", "Sheet file"),
        pins: node
            .children("pin")
            .filter_map(|p| Some((p.arg(0)?.to_owned(), p.child("at").and_then(pt)?)))
            .collect(),
    }
}
