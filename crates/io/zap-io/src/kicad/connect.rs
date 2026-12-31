//! Connectivity of a (hierarchical) schematic as KiCad computes it: items join where their connection
//! points coincide (a wire's are its ends), a junction or a label also anywhere along a wire (crossing
//! wires and a pin on the middle of a wire stay apart), local
//! and hierarchical labels by name within one sheet instance, hierarchical labels to the sheet pins of the
//! parent, global labels and power symbols by name everywhere, and hidden power-input pins of ordinary
//! symbols by their pin name (KiCad's implicit power nets). Every sheet instance is its own copy, so a
//! sheet used twice gives two sets of parts with their own references.

use std::collections::{BTreeMap, BTreeSet};

use crate::kicad::Loss;
use crate::kicad::error::KicadError;
use crate::kicad::sch::{LabelKind, Orient, Pt, Schematic, SymbolInst};
use crate::kicad::sexpr;
use crate::kicad::symbol::{LibSymbol, PinType};

#[cfg(test)]
mod tests;

/// One placed copy of a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetInst {
    /// Index into [`Loaded::files`].
    pub file: usize,
    /// KiCad 7+ instance path: `/<root uuid>/<sheet uuid>/..`.
    pub path: String,
    /// KiCad 6 instance path: the sheet uuids only (`""` for the root).
    pub uuid_path: String,
    /// The sheet names from the root (empty for the root).
    pub names: Vec<String>,
    pub parent: Option<usize>,
    /// The sheet symbol's index in the parent's file.
    pub sheet: Option<usize>,
}

/// Every file of a hierarchy and every sheet instance, root first, children in file order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    pub files: Vec<(String, Schematic)>,
    pub sheets: Vec<SheetInst>,
}

const MAX_DEPTH: usize = 32;

/// Reads the root schematic and, through `read` (a file name as the sheet states it, relative to the
/// root's directory), every sheet below it.
pub fn load(
    root_name: &str,
    root_text: &str,
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Loaded, KicadError> {
    let mut loaded = Loaded::default();
    let root = Schematic::parse(&sexpr::parse(root_text)?)?;
    let root_uuid = root.uuid.clone();
    loaded.files.push((root_name.to_owned(), root));
    loaded.sheets.push(SheetInst {
        file: 0,
        path: format!("/{root_uuid}"),
        uuid_path: String::new(),
        names: Vec::new(),
        parent: None,
        sheet: None,
    });
    let mut next = 0;
    while next < loaded.sheets.len() {
        let inst = loaded.sheets[next].clone();
        if inst.names.len() < MAX_DEPTH {
            let sheets = loaded.files[inst.file].1.sheets.clone();
            for (k, sheet) in sheets.iter().enumerate() {
                let file = match loaded.files.iter().position(|(n, _)| *n == sheet.file) {
                    Some(i) => i,
                    None => {
                        let text =
                            read(&sheet.file).ok_or_else(|| KicadError::missing_sheet(sheet.file.clone()))?;
                        let s = Schematic::parse(&sexpr::parse(&text)?)?;
                        loaded.files.push((sheet.file.clone(), s));
                        loaded.files.len() - 1
                    }
                };
                let mut names = inst.names.clone();
                names.push(sheet.name.clone());
                loaded.sheets.push(SheetInst {
                    file,
                    path: format!("{}/{}", inst.path, sheet.uuid),
                    uuid_path: format!("{}/{}", inst.uuid_path, sheet.uuid),
                    names,
                    parent: Some(next),
                    sheet: Some(k),
                });
            }
        }
        next += 1;
    }
    Ok(loaded)
}

/// A part of the netlist: one reference, with every unit placed for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub reference: String,
    /// What drew it: the same in every copy of its sheet, and of no other part of the sheet.
    pub drawn: String,
    /// The reference that the sheet states, whatever it is in this copy.
    pub local: String,
    pub lib_id: String,
    pub value: String,
    pub footprint: String,
    pub fields: Vec<(String, String)>,
    /// The sheet instance of its first unit.
    pub sheet: usize,
    /// The first placed unit's pose.
    pub orient: Orient,
    pub units: Vec<u32>,
    pub on_board: bool,
    pub in_bom: bool,
    pub dnp: bool,
}

/// What a sheet calls a net, the strongest name first by `rank`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Called {
    pub sheet: usize,
    /// 0 a port of the sheet, 1 a label, 2 a supply, 3 another name.
    pub rank: u8,
    pub name: String,
    /// The direction the port states, as the meaning of a port here.
    pub meaning: Option<&'static str>,
}

/// Nets that leave a sheet together.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Bundle {
    pub sheet: usize,
    pub name: String,
    /// The type of a harness; none for a bus, whose members are numbered.
    pub kind: Option<String>,
    /// (the member's name, the name of its net if it has pins)
    pub members: Vec<(String, Option<String>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    /// From a label or power symbol; else KiCad's automatic `Net-(R1-Pad1)`.
    pub name: String,
    /// The name comes from a label or a power symbol.
    pub labelled: bool,
    /// A global name (global label, power symbol, implicit power pin).
    pub global: bool,
    /// Sorted.
    pub called: Vec<Called>,
    /// (reference, pin number), sorted.
    pub nodes: BTreeSet<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Netlist {
    pub parts: BTreeMap<String, Part>,
    /// Nets with at least one pin, by name.
    pub nets: Vec<Net>,
    /// Pins with a no-connect flag on them.
    pub no_connect: BTreeSet<(String, String)>,
    /// Every library symbol the parts use, by `lib_id`.
    pub lib: BTreeMap<String, LibSymbol>,
    pub losses: Vec<Loss>,
    /// Net names that come from power symbols.
    pub power_names: BTreeSet<String>,
    /// The shape of every global label by name (`input`, `output`, `bidirectional`, ..).
    pub label_shapes: BTreeMap<String, String>,
    pub bundles: Vec<Bundle>,
}

impl Netlist {
    /// The net of every pin.
    pub fn net_of(&self) -> BTreeMap<(String, String), &str> {
        let mut map = BTreeMap::new();
        for net in &self.nets {
            for node in &net.nodes {
                map.insert(node.clone(), net.name.as_str());
            }
        }
        map
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Point(usize, Pt),
    Wire(usize, usize),
    Pin(String, String),
    Name(String),
}

#[derive(Default)]
struct Union {
    index: BTreeMap<Key, usize>,
    parent: Vec<usize>,
}

impl Union {
    fn id(&mut self, key: Key) -> usize {
        let n = self.parent.len();
        let id = *self.index.entry(key).or_insert(n);
        if id == n {
            self.parent.push(n);
        }
        id
    }

    fn find(&mut self, mut a: usize) -> usize {
        while self.parent[a] != a {
            self.parent[a] = self.parent[self.parent[a]];
            a = self.parent[a];
        }
        a
    }

    fn join(&mut self, a: Key, b: Key) {
        let (a, b) = (self.id(a), self.id(b));
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = (ra.min(rb), ra.max(rb));
            self.parent[hi] = lo;
        }
    }
}

fn on_segment(p: Pt, a: Pt, b: Pt) -> bool {
    let cross = i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(b.y - a.y) * i128::from(p.x - a.x);
    cross == 0 && p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// The reference and unit of a placed symbol in a sheet instance.
fn reference_of(sym: &SymbolInst, inst: &SheetInst, root: &Schematic) -> (String, u32) {
    if let Some((_, r, u)) = sym.instances.iter().find(|(p, _, _)| *p == inst.path) {
        return (r.clone(), *u);
    }
    let old = format!("{}/{}", inst.uuid_path, sym.uuid);
    if let Some((r, u)) = root.symbol_instances.get(&old) {
        return (r.clone(), *u);
    }
    (sym.reference.clone(), sym.unit)
}

/// The pins and the names of one connected group.
type Group = (BTreeSet<(String, String)>, Vec<String>);

/// The meaning of a port with the shape of a label.
fn way(shape: &str) -> Option<&'static str> {
    match shape {
        "input" => Some("Input"),
        "output" => Some("Output"),
        "bidirectional" | "tri_state" => Some("Digital"),
        _ => None,
    }
}

/// The nets of a loaded hierarchy.
pub fn connect(loaded: &Loaded) -> Netlist {
    let mut out = Netlist::default();
    let mut u = Union::default();
    let mut bus_files = BTreeSet::new();
    let mut nc_points: BTreeSet<(usize, Pt)> = BTreeSet::new();
    let mut unannotated = 0;
    let mut called: Vec<(Key, Called)> = Vec::new();
    let Some((_, root)) = loaded.files.first() else {
        return out;
    };
    for (si, inst) in loaded.sheets.iter().enumerate() {
        let file = &loaded.files[inst.file].1;
        if file.buses > 0 && bus_files.insert(inst.file) {
            out.losses.push(Loss::new(
                "schematic.bus",
                format!(
                    "`{}` has {} buses; bus members are not connected",
                    loaded.files[inst.file].0, file.buses
                ),
            ));
        }
        let mut points: BTreeSet<Pt> = BTreeSet::new();
        for sym in &file.symbols {
            let Some(lib) = file.lib_symbols.get(&sym.lib_id) else {
                out.losses.push(Loss::new(
                    "schematic.symbol",
                    format!(
                        "the library symbol `{}` is not in `{}`",
                        sym.lib_id, loaded.files[inst.file].0
                    ),
                ));
                continue;
            };
            let (mut reference, unit) = reference_of(sym, inst, root);
            if lib.power {
                let name = if sym.value.is_empty() {
                    lib.pins.first().map(|p| p.name.clone()).unwrap_or_default()
                } else {
                    sym.value.clone()
                };
                for pin in lib.unit_pins(unit) {
                    let at = sym.orient.apply(pin.at);
                    points.insert(at);
                    // Only a power input names a net; `PWR_FLAG` (a power output) just marks one.
                    if pin.kind == PinType::PowerIn {
                        u.join(Key::Point(si, at), Key::Name(format!("g:{name}")));
                        out.power_names.insert(name.clone());
                        let of = Called {
                            sheet: si,
                            rank: 2,
                            name: name.clone(),
                            meaning: None,
                        };
                        called.push((Key::Point(si, at), of));
                    } else {
                        u.id(Key::Point(si, at));
                    }
                }
                continue;
            }
            if reference.is_empty() || reference.ends_with('?') {
                unannotated += 1;
                reference = format!("{}{}", reference.trim_end_matches('?'), 9000 + unannotated);
            }
            out.lib.entry(sym.lib_id.clone()).or_insert_with(|| lib.clone());
            let part = out.parts.entry(reference.clone()).or_insert_with(|| Part {
                reference: reference.clone(),
                drawn: sym.uuid.clone(),
                local: sym.reference.clone(),
                lib_id: sym.lib_id.clone(),
                value: sym.value.clone(),
                footprint: sym.footprint.clone(),
                fields: sym.fields.clone(),
                sheet: si,
                orient: sym.orient,
                units: Vec::new(),
                on_board: sym.on_board,
                in_bom: sym.in_bom,
                dnp: sym.dnp,
            });
            if part.units.first().is_some_and(|&first| unit < first) {
                part.orient = sym.orient;
                part.sheet = si;
                part.drawn.clone_from(&sym.uuid);
                part.local.clone_from(&sym.reference);
            }
            part.units.push(unit);
            part.units.sort_unstable();
            for pin in lib.unit_pins(unit) {
                let at = sym.orient.apply(pin.at);
                points.insert(at);
                let key = Key::Pin(reference.clone(), pin.number.clone());
                u.join(key.clone(), Key::Point(si, at));
                if pin.hidden && pin.kind == PinType::PowerIn && !pin.name.is_empty() && pin.name != "~" {
                    u.join(key, Key::Name(format!("g:{}", pin.name)));
                }
            }
        }
        for label in &file.labels {
            points.insert(label.at);
            if label.kind == LabelKind::Global && !label.shape.is_empty() {
                out.label_shapes.insert(label.name.clone(), label.shape.clone());
            }
            let name = match label.kind {
                LabelKind::Global => format!("g:{}", label.name),
                LabelKind::Local | LabelKind::Hierarchical => format!("l:{si}:{}", label.name),
            };
            u.join(Key::Point(si, label.at), Key::Name(name));
            let is_port = label.kind == LabelKind::Hierarchical;
            let of = Called {
                sheet: si,
                rank: u8::from(!is_port),
                name: label.name.clone(),
                meaning: is_port.then_some(label.shape.as_str()).and_then(way),
            };
            called.push((Key::Point(si, label.at), of));
        }
        for &j in &file.junctions {
            points.insert(j);
            u.id(Key::Point(si, j));
        }
        for &p in &file.no_connects {
            points.insert(p);
            nc_points.insert((si, p));
        }
        for (k, sheet) in file.sheets.iter().enumerate() {
            let child = loaded
                .sheets
                .iter()
                .position(|c| c.parent == Some(si) && c.sheet == Some(k));
            for (name, at) in &sheet.pins {
                points.insert(*at);
                if let Some(child) = child {
                    u.join(Key::Point(si, *at), Key::Name(format!("l:{child}:{name}")));
                }
            }
        }
        for &(a, b) in &file.wires {
            points.insert(a);
            points.insert(b);
        }
        // KiCad joins items only at shared connection points and splits wires at junctions; a label also
        // joins the wire it sits on anywhere. A pin or a wire end on the middle of a wire does not connect.
        let mid_ok: BTreeSet<Pt> = file
            .junctions
            .iter()
            .copied()
            .chain(file.labels.iter().map(|l| l.at))
            .collect();
        for (w, &(a, b)) in file.wires.iter().enumerate() {
            let (lo, hi) = (
                Pt {
                    x: a.x.min(b.x),
                    y: a.y.min(b.y),
                },
                Pt {
                    x: a.x.max(b.x),
                    y: a.y.max(b.y),
                },
            );
            for &p in points.range(Pt { x: lo.x, y: i64::MIN }..=Pt { x: hi.x, y: i64::MAX }) {
                let end = p == a || p == b;
                if p.y >= lo.y && p.y <= hi.y && (end || mid_ok.contains(&p)) && on_segment(p, a, b) {
                    u.join(Key::Wire(si, w), Key::Point(si, p));
                }
            }
        }
    }
    if unannotated > 0 {
        out.losses.push(Loss::new(
            "schematic.unannotated",
            format!("{unannotated} symbols have no reference (`R?`); they got numbers from 9001"),
        ));
    }
    // Group the pins by their root.
    let keys: Vec<(Key, usize)> = u.index.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let mut groups: BTreeMap<usize, Group> = BTreeMap::new();
    let mut nc_roots = BTreeSet::new();
    for (key, id) in &keys {
        let root = u.find(*id);
        match key {
            Key::Pin(r, n) => {
                groups.entry(root).or_default().0.insert((r.clone(), n.clone()));
            }
            Key::Name(n) => groups.entry(root).or_default().1.push(n.clone()),
            Key::Point(si, p) if nc_points.contains(&(*si, *p)) => {
                nc_roots.insert(root);
            }
            _ => {}
        }
    }
    let depth = |name: &str| -> (u8, usize, String) {
        if let Some(g) = name.strip_prefix("g:") {
            return (0, 0, g.to_owned());
        }
        let rest = name.strip_prefix("l:").unwrap_or(name);
        let (si, n) = rest.split_once(':').unwrap_or(("0", rest));
        let si: usize = si.parse().unwrap_or(0);
        let d = loaded.sheets.get(si).map_or(0, |s| s.names.len());
        (1, d, n.to_owned())
    };
    let mut calls: BTreeMap<usize, Vec<Called>> = BTreeMap::new();
    for (key, of) in called {
        let id = u.id(key);
        calls.entry(u.find(id)).or_default().push(of);
    }
    for (root, (pins, names)) in groups {
        if pins.is_empty() {
            continue;
        }
        if nc_roots.contains(&root) && pins.len() == 1 {
            out.no_connect.extend(pins);
            continue;
        }
        let best = names.iter().map(|n| depth(n)).min();
        let (name, labelled, global) = match best {
            Some((kind, _, n)) => (n, true, kind == 0),
            None => {
                let (r, n) = pins.iter().next().cloned().unwrap_or_default();
                (format!("Net-({r}-Pad{n})"), false, false)
            }
        };
        let mut called = calls.remove(&root).unwrap_or_default();
        called.sort();
        called.dedup();
        out.nets.push(Net {
            name,
            labelled,
            global,
            called,
            nodes: pins,
        });
    }
    out.nets
        .sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.nodes.cmp(&b.nodes)));
    out
}
