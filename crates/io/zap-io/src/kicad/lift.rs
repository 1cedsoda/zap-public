//! The literal lifting of a KiCad design into a Zap project (`docs/13-interop.typ`, "Import in two
//! steps"): one component per library symbol (its pins as ports with meanings from their electrical
//! types, the pin numbers as its pin-to-pad map, its pin sides as a box symbol), one instance per
//! reference with its value and fields, the nets of the schematic as connections, every footprint of the
//! board as a fixed footprint (`footprints/<name>.kicad_mod`, `Fixed("<name>")`), the placements, the
//! outline, the zones and the tracks as facts with explicit items. Every instance stands on its own with fixed
//! coordinates; making it idiomatic is left to later refactorings.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use zap_base::num::{Angle, Nm};
use zap_geom::footprint::Footprint;
use zap_model::ViaKind;

use crate::kicad::Loss;
use crate::kicad::connect::{Called, Loaded, Netlist, connect};
use crate::kicad::footprint::{Defaults, convert, library_form, zap_rotation};
use crate::kicad::geom;
use crate::kicad::names::{Scope, ident, string};
use crate::kicad::pcb::{Board, Edge, PadType, PcbFootprint};
use crate::kicad::sch::Pt;
use crate::kicad::symbol::{LibSymbol, PinSide, PinType};
use crate::kicad::units::{zap_deg, zap_mm};

pub(crate) mod more;
#[cfg(test)]
mod tests;
mod tree;

pub(crate) use more::{Area, Keepout, Lettering, More, On, Override, Stroke, Waived};
pub(crate) use tree::SheetOf;

/// What to import: the schematic hierarchy, the board, or both.
#[derive(Clone, Debug, Default)]
pub struct Input {
    /// The project name (`zap.toml`).
    pub name: String,
    pub schematic: Option<Loaded>,
    pub board: Option<Board>,
}

/// A generated project: files by path relative to the project root, and what did not carry over.
#[derive(Clone, Debug, Default)]
pub struct Output {
    pub files: Vec<(String, String)>,
    pub losses: Vec<Loss>,
    /// The fixed footprints, by name, as the board will generate them.
    pub footprints: BTreeMap<String, Footprint>,
    /// Pads whose net on the board differs from the schematic's connectivity (as pin pairs).
    pub net_mismatches: usize,
    pub stats: Stats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub components: usize,
    pub instances: usize,
    pub nets: usize,
    pub footprints: usize,
    pub tracks: usize,
    pub zones: usize,
}

/// The longest line the writer fills with entries.
const LINE: usize = 100;

/// `open`, the entries and `close`, on one line where they fit, else with the entries on lines of their own.
pub(super) fn entries(open: &str, items: &[String], close: &str) -> String {
    let one = format!("{open}{}{close}", items.join(", "));
    if one.chars().count() <= LINE {
        return one;
    }
    let mut out = open.trim_end().to_owned();
    let mut room = 0;
    for item in items {
        let width = item.chars().count() + 2;
        if width > room {
            out.push_str("\n  ");
            room = LINE - 2;
        } else {
            out.push(' ');
        }
        out.push_str(item);
        out.push(',');
        room = room.saturating_sub(width);
    }
    out.push('\n');
    out.push_str(close.trim_start());
    out
}

/// The tolerance arcs are approximated with (track arcs, outline arcs).
pub const ARC_TOLERANCE: i64 = 1_000;

/// Edge cut ends this close (nanometers, per axis) are one point of the outline.
pub const OUTLINE_EPSILON: i64 = 20_000;

#[derive(Clone, Debug)]
pub(super) struct Port {
    pub name: String,
    pub number: String,
    pub meaning: Option<&'static str>,
}

#[derive(Clone, Debug)]
struct Comp {
    name: String,
    doc: String,
    ports: Vec<Port>,
    symbol: String,
    /// User fields as parameters: (KiCad name, parameter name).
    params: Vec<(String, String)>,
    /// The arguments of each `body`.
    bodies: Vec<String>,
}

impl Comp {
    /// The pin-to-pad map.
    fn pads(&self, before: &str) -> String {
        let entry = |p: &Port| {
            let plain = p.number.len() < 9
                && !p.number.starts_with('0')
                && p.number.bytes().all(|b| b.is_ascii_digit());
            match &p.number {
                n if n.is_empty() => format!("{}: []", p.name),
                n if plain => format!("{}: {n}", p.name),
                n => format!("{}: {}", p.name, string(n)),
            }
        };
        let map: Vec<String> = self.ports.iter().map(entry).collect();
        entries(&format!("{before}{{ "), &map, " }")
    }

    fn port_of(&self, number: &str) -> Option<&Port> {
        self.ports.iter().find(|p| p.number == number)
    }
}

#[derive(Clone, Debug)]
struct Inst {
    /// The identifier (the reference when it is one), from `Main`.
    name: String,
    reference: String,
    comp: String,
    value: String,
    fields: Vec<(String, String)>,
    board: Option<usize>,
    /// Registered footprint name.
    footprint: Option<String>,
    /// None of a part that only the board has.
    sheet: Option<usize>,
    sch_at: Option<(Pt, Angle)>,
    /// [`Part::drawn`](crate::kicad::Part) and [`Part::local`](crate::kicad::Part).
    drawn: String,
    local: String,
    /// The ports of its component.
    ports: Vec<String>,
}

struct ZNet {
    /// From `Main`.
    name: String,
    /// What the tool calls it.
    source: String,
    called: Vec<Called>,
    labelled: bool,
    nodes: Vec<(usize, String)>,
    ground: bool,
    style: Option<&'static str>,
}

fn family(meaning: &str) -> u8 {
    match meaning {
        "Return" => 2,
        "Supply" | "SupplyIn" => 1,
        _ => 0,
    }
}

fn is_ground(name: &str) -> bool {
    // KiCad writes an index as `V_{SS}`.
    let n = name.to_ascii_lowercase().replace(['_', '{', '}'], "");
    n.contains("gnd") || n.contains("vss") || n == "0v" || n.starts_with("ep") && n.len() <= 3
}

pub(super) fn meaning_of(pin: &crate::kicad::symbol::LibPin) -> Option<&'static str> {
    Some(match pin.kind {
        PinType::PowerIn if is_ground(&pin.name) => "Return",
        PinType::PowerIn => "SupplyIn",
        PinType::PowerOut if is_ground(&pin.name) => "Return",
        PinType::PowerOut => "Supply",
        PinType::Input => "Input",
        PinType::Output => "Output",
        PinType::OpenCollector | PinType::OpenEmitter => "OpenDrain",
        PinType::Bidirectional | PinType::TriState => "Digital",
        _ => return None,
    })
}

fn pin_groups(groups: &[Vec<&str>]) -> String {
    let groups: Vec<String> = groups.iter().map(|g| format!("[{}]", g.join(", "))).collect();
    format!("[{}]", groups.join(", "))
}

/// The drawing of a library symbol: a standard two-pin passive by its name, else a box with the pins on
/// the sides KiCad draws them.
pub(super) fn symbol_expr(lib: &LibSymbol, ports: &[Port]) -> String {
    let name = lib.id.rsplit(':').next().unwrap_or(&lib.id).to_ascii_lowercase();
    if ports.len() == 2 {
        let passive = [
            ("c_polarized", "PolarizedCapacitor"),
            ("cp", "PolarizedCapacitor"),
            ("led", "Led"),
            ("d_schottky", "Schottky"),
            ("d_zener", "Zener"),
            ("d_tvs", "Tvs"),
            ("ferritebead", "Ferrite"),
            ("crystal", "Crystal"),
            ("r", "Resistor"),
            ("c", "Capacitor"),
            ("l", "Inductor"),
            ("d", "Diode"),
        ];
        for (prefix, symbol) in passive {
            let rest = name.strip_prefix(prefix);
            if rest.is_some_and(|r| r.is_empty() || r.starts_with('_')) {
                return symbol.to_owned();
            }
        }
    }
    let by_number: BTreeMap<&str, &str> = ports
        .iter()
        .map(|p| (p.number.as_str(), p.name.as_str()))
        .collect();
    let mut sides: BTreeMap<PinSide, Vec<(u32, i64, &str)>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for pin in &lib.pins {
        if pin.hidden || !seen.insert(pin.number.as_str()) {
            continue;
        }
        let Some(port) = by_number.get(pin.number.as_str()) else {
            continue;
        };
        let (x, y) = (pin.at.0.0, pin.at.1.0);
        let key = match pin.side() {
            PinSide::Left | PinSide::Right => -y,
            PinSide::Top | PinSide::Bottom => x,
        };
        sides.entry(pin.side()).or_default().push((pin.unit, key, port));
    }
    let mut fields = Vec::new();
    for (side, word) in [
        (PinSide::Left, "left"),
        (PinSide::Right, "right"),
        (PinSide::Top, "top"),
        (PinSide::Bottom, "bottom"),
    ] {
        let Some(mut pins) = sides.remove(&side) else {
            continue;
        };
        pins.sort();
        let mut groups: Vec<Vec<&str>> = Vec::new();
        let mut last: Option<(u32, i64)> = None;
        for (unit, key, port) in pins {
            match groups.last_mut() {
                Some(group) if last.is_some_and(|(u, k)| u == unit && key - k <= 2_540_000) => {
                    group.push(port)
                }
                _ => groups.push(vec![port]),
            }
            last = Some((unit, key));
        }
        fields.push(format!("{word}: {}", pin_groups(&groups)));
    }
    if fields.is_empty() {
        "Auto".to_owned()
    } else {
        entries("Box { ", &fields, " }")
    }
}

fn component_of(lib: &LibSymbol, types: &mut Scope) -> Comp {
    let mut scope = Scope::new();
    let pins = lib.distinct_pins();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for pin in &pins {
        *counts.entry(ident(&pin.name, true)).or_default() += 1;
    }
    let ports = pins
        .iter()
        .map(|pin| {
            let base = ident(&pin.name, true);
            let number = ident(&pin.number, true);
            let base = if base.is_empty() {
                format!("p{number}")
            } else if counts.get(&base).copied().unwrap_or(0) > 1 {
                format!("{base}_{number}")
            } else {
                base
            };
            Port {
                name: scope.fresh(&base, &format!("p{number}")),
                number: pin.number.clone(),
                meaning: meaning_of(pin),
            }
        })
        .collect::<Vec<_>>();
    let symbol = symbol_expr(lib, &ports);
    Comp {
        name: types.fresh(&ident(&lib.id, false), "Part"),
        doc: lib.description.clone(),
        ports,
        symbol,
        params: Vec::new(),
        bodies: Vec::new(),
    }
}

fn mm(v: i64) -> String {
    zap_mm(Nm(v))
}

/// A KiCad point as a Zap point (+y up).
fn zpt(p: Pt) -> String {
    format!("({}, {})", mm(p.x), mm(-p.y))
}

/// Imports a KiCad design.
pub fn lift(input: &Input) -> Output {
    let file = match (&input.schematic, &input.board) {
        (Some(s), _) => s.files.first().map(|f| f.0.clone()).unwrap_or_default(),
        (None, Some(_)) => format!("{}.kicad_pcb", input.name),
        _ => String::new(),
    };
    let sheets = input.schematic.iter().flat_map(|s| &s.sheets);
    write_project(&Source {
        words: &KICAD,
        name: &input.name,
        file,
        netlist: input.schematic.as_ref().map(connect),
        sheets: sheets
            .map(|s| SheetOf {
                names: s.names.clone(),
                parent: s.parent,
                file: (input.schematic.iter())
                    .filter_map(|l| l.files.get(s.file))
                    .map(|(name, _)| name.clone())
                    .collect(),
            })
            .collect(),
        board: input.board.as_ref(),
        more: More::default(),
        losses: Vec::new(),
    })
}

/// What the written files say about the tool a design comes from.
pub(crate) struct Words {
    pub tool: &'static str,
    pub command: &'static str,
    pub report: &'static str,
}

const KICAD: Words = Words {
    tool: "KiCad",
    command: "zap import kicad",
    report: "kicad-import.md",
};

/// A design of any tool, in KiCad's terms.
pub(crate) struct Source<'a> {
    pub words: &'static Words,
    pub name: &'a str,
    /// The file the header of `main.zap` names.
    pub file: String,
    pub netlist: Option<Netlist>,
    /// [`Part::sheet`](crate::kicad::Part) counts them.
    pub sheets: Vec<SheetOf>,
    pub board: Option<&'a Board>,
    pub more: More,
    /// What was already lost on the way into KiCad's terms.
    pub losses: Vec<Loss>,
}

/// Writes the Zap project of a design.
pub(crate) fn write_project(source: &Source<'_>) -> Output {
    let mut out = Output::default();
    let words = source.words;
    let netlist = &source.netlist;
    if let Some(n) = netlist {
        out.losses.extend(n.losses.iter().cloned());
    }
    out.losses.extend(source.losses.iter().cloned());
    let board = source.board;
    let defaults = board.map_or_else(Defaults::default, |b| Defaults {
        mask: b.mask_margin,
        paste: b.paste_margin,
    });

    // Footprints: one fixed footprint per distinct library form.
    let mut fp_names: Vec<Option<String>> = Vec::new();
    let mut fp_files: BTreeMap<String, String> = BTreeMap::new();
    if let Some(b) = board {
        for fp in &b.footprints {
            let form = library_form(fp, defaults);
            let (zfp, losses) = convert(&form, defaults);
            for l in losses {
                if !out.losses.contains(&l) {
                    out.losses.push(l);
                }
            }
            let base = fp.name().to_owned();
            let mut name = base.clone();
            let mut n = 2;
            loop {
                match out.footprints.get(&name) {
                    Some(existing) if existing.pads == zfp.pads => break,
                    Some(_) => {
                        name = format!("{base}__{n}");
                        n += 1;
                    }
                    None => {
                        let mut zfp = zfp.clone();
                        zfp.name = name.clone();
                        out.footprints.insert(name.clone(), zfp);
                        let mut form = form.clone();
                        if let Some(items) = form.items_mut()
                            && items.len() > 1
                        {
                            items[1] = crate::kicad::sexpr::Sexpr::string(&name);
                        }
                        fp_files.insert(name.clone(), form.write());
                        break;
                    }
                }
            }
            fp_names.push(Some(name));
        }
    }

    // Components and instances.
    let mut types = Scope::new();
    let mut comps: BTreeMap<String, Comp> = BTreeMap::new();
    let mut insts: Vec<Inst> = Vec::new();
    let mut main_scope = Scope::new();
    let board_by_ref: BTreeMap<&str, usize> = board
        .map(|b| {
            b.footprints
                .iter()
                .enumerate()
                .filter(|(_, f)| !f.reference.is_empty())
                .map(|(i, f)| (f.reference.as_str(), i))
                .collect()
        })
        .unwrap_or_default();
    let mut used_fp = BTreeSet::new();
    if let Some(n) = netlist {
        for part in n.parts.values() {
            let Some(lib) = n.lib.get(&part.lib_id) else {
                continue;
            };
            let bi = board_by_ref.get(part.reference.as_str()).copied();
            if lib.pins.is_empty() && bi.is_none() {
                continue;
            }
            if !comps.contains_key(&part.lib_id) {
                let c = component_of(lib, &mut types);
                comps.insert(part.lib_id.clone(), c);
            }
            if let Some(bi) = bi {
                used_fp.insert(bi);
            }
            insts.push(Inst {
                name: main_scope.fresh(&ident(&part.reference, false), "U"),
                reference: part.reference.clone(),
                comp: part.lib_id.clone(),
                value: part.value.clone(),
                fields: part.fields.clone(),
                board: bi,
                footprint: bi.and_then(|i| fp_names.get(i).cloned().flatten()),
                sheet: Some(part.sheet),
                sch_at: Some((part.orient.at, part.orient.angle)),
                drawn: part.drawn.clone(),
                local: part.local.clone(),
                ports: Vec::new(),
            });
            if part.orient.mirror_x || part.orient.mirror_y {
                out.losses.push(Loss::new(
                    "schematic.mirror",
                    format!(
                        "`{}` is mirrored in the schematic; it is drawn unmirrored",
                        part.reference
                    ),
                ));
            }
            if part.units.len() > 1 {
                out.losses.push(Loss::new(
                    "schematic.units",
                    format!(
                        "`{}` is drawn as {} units; it is one symbol",
                        part.reference,
                        part.units.len()
                    ),
                ));
            }
        }
    }
    if let Some(b) = board {
        for (i, fp) in b.footprints.iter().enumerate() {
            if used_fp.contains(&i) {
                continue;
            }
            let fp_name = fp_names.get(i).cloned().flatten().unwrap_or_default();
            let key = format!("fp:{fp_name}");
            if !comps.contains_key(&key) {
                let mut scope = Scope::new();
                let mut seen = BTreeSet::new();
                let ports = fp
                    .pads
                    .iter()
                    .filter(|p| {
                        !p.number.is_empty() && p.kind != PadType::NpThruHole && seen.insert(p.number.clone())
                    })
                    .map(|p| Port {
                        name: scope.fresh(&format!("p{}", ident(&p.number, true)), "p"),
                        number: p.number.clone(),
                        meaning: None,
                    })
                    .collect::<Vec<_>>();
                let symbol = if ports.is_empty() {
                    "Auto".to_owned()
                } else {
                    let pins = ports.iter().map(|p| p.name.as_str()).collect();
                    format!("Box {{ left: {} }}", pin_groups(&[pins]))
                };
                comps.insert(
                    key.clone(),
                    Comp {
                        name: types.fresh(&format!("Fp_{}", ident(&fp_name, false)), "Footprint"),
                        doc: format!(
                            "The footprint `{}` of the board, without a schematic symbol.",
                            fp.lib_id
                        ),
                        ports,
                        symbol,
                        params: Vec::new(),
                        bodies: Vec::new(),
                    },
                );
            }
            let reference = if fp.reference.is_empty() || fp.reference.contains('*') {
                "FP".to_owned()
            } else {
                fp.reference.clone()
            };
            insts.push(Inst {
                name: main_scope.fresh(&ident(&reference, false), "FP"),
                reference: fp.reference.clone(),
                comp: key,
                value: fp.value.clone(),
                fields: Vec::new(),
                board: Some(i),
                footprint: Some(fp_name),
                sheet: None,
                sch_at: None,
                drawn: format!("fp:{i}"),
                local: fp.reference.clone(),
                ports: Vec::new(),
            });
        }
    }
    // A pin without a pad is none on this land pattern: the parts on it are of a component without the pin.
    for inst in &mut insts {
        let (Some(comp), Some(fp)) = (
            comps.get(&inst.comp),
            inst.footprint.as_ref().and_then(|f| out.footprints.get(f)),
        ) else {
            continue;
        };
        let lacks = |number: &str| !number.is_empty() && fp.pad(number).is_none();
        let missing: Vec<&str> = (comp.ports.iter())
            .map(|p| p.number.as_str())
            .filter(|n| lacks(n))
            .collect();
        let lib = netlist.as_ref().and_then(|n| n.lib.get(&inst.comp));
        let (Some(lib), false) = (lib, missing.is_empty()) else {
            continue;
        };
        let missing = missing.join(", ");
        out.losses.push(Loss::new(
            "board.pin_without_pad",
            format!(
                "`{}`: the footprint `{}` has no pad {missing}; the pin is left out",
                inst.reference, fp.name
            ),
        ));
        let key = format!("{} without {missing}", inst.comp);
        if !comps.contains_key(&key) {
            let mut lib = lib.clone();
            lib.pins.retain(|p| !lacks(&p.number));
            comps.insert(key.clone(), component_of(&lib, &mut types));
        }
        inst.comp = key;
    }
    for inst in &mut insts {
        let ports = comps.get(&inst.comp).into_iter().flat_map(|c| &c.ports);
        inst.ports = ports.map(|p| p.name.clone()).collect();
    }
    let is_used = |key: &String| insts.iter().any(|i| i.comp == *key);
    comps.retain(|key, _| is_used(key));
    // User fields become string parameters of their component.
    for inst in &insts {
        let Some(comp) = comps.get_mut(&inst.comp) else {
            continue;
        };
        for (k, _) in &inst.fields {
            if k == "Description" || comp.params.iter().any(|(n, _)| n == k) {
                continue;
            }
            let mut scope = Scope::new();
            for p in &comp.params {
                scope.reserve(&p.1);
            }
            let name = scope.fresh(&ident(k, true), "field");
            comp.params.push((k.clone(), name));
        }
    }
    // What stands on the land pattern is a matter of the component here: one that has several gets none.
    for (key, comp) in &mut comps {
        let of = insts.iter().filter(|i| i.comp == *key);
        let mut bodies: Vec<Option<&Vec<String>>> =
            of.map(|i| source.more.bodies.get(&i.reference)).collect();
        bodies.sort();
        bodies.dedup();
        match bodies.as_slice() {
            [Some(bodies)] => comp.bodies.clone_from(bodies),
            [] | [None] => {}
            _ => out.losses.push(Loss::new(
                "board.model",
                format!(
                    "the parts `{}` have several 3D models or places of it; they get a plain body",
                    comp.name
                ),
            )),
        }
    }

    // Nets: the schematic's connectivity, else the board's pad nets.
    let inst_by_ref: BTreeMap<String, usize> = insts
        .iter()
        .enumerate()
        .filter(|(_, i)| !i.reference.is_empty())
        .map(|(k, i)| (i.reference.clone(), k))
        .collect();
    let port_name = |reference: &str, number: &str| -> Option<(usize, String)> {
        let k = *inst_by_ref.get(reference)?;
        let comp = comps.get(&insts[k].comp)?;
        Some((k, comp.port_of(number)?.name.clone()))
    };

    let mut nets: Vec<ZNet> = Vec::new();
    // (reference, number) -> index into nets
    let mut pin_net: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut nc: Vec<(usize, String)> = Vec::new();
    match netlist {
        Some(n) => {
            for net in &n.nets {
                if !net.labelled && net.nodes.len() < 2 {
                    continue;
                }
                let nodes: Vec<(usize, String)> =
                    net.nodes.iter().filter_map(|(r, p)| port_name(r, p)).collect();
                if nodes.is_empty() {
                    continue;
                }
                let base = if net.labelled {
                    ident(&net.name, true)
                } else {
                    let (r, p) = net.nodes.iter().next().cloned().unwrap_or_default();
                    format!("net_{}_{}", ident(&r, true), ident(&p, true))
                };
                let k = nets.len();
                for node in &net.nodes {
                    pin_net.insert(node.clone(), k);
                }
                let style = if n.power_names.contains(&net.name) {
                    Some(if is_ground(&net.name) { "ground" } else { "power" })
                } else {
                    n.label_shapes.get(&net.name).and_then(|s| match s.as_str() {
                        "input" => Some("input"),
                        "output" => Some("output"),
                        "bidirectional" | "tri_state" => Some("bidir"),
                        _ => None,
                    })
                };
                nets.push(ZNet {
                    name: main_scope.fresh(&base, "net"),
                    source: net.name.clone(),
                    called: net.called.clone(),
                    labelled: net.labelled,
                    nodes,
                    ground: is_ground(&net.name),
                    style,
                });
            }
            for (r, p) in &n.no_connect {
                if let Some(node) = port_name(r, p) {
                    nc.push(node);
                }
            }
        }
        None => {
            if let Some(b) = board {
                let mut by_name: BTreeMap<&str, Vec<(String, String)>> = BTreeMap::new();
                for fp in &b.footprints {
                    for pad in &fp.pads {
                        if let Some(net) = pad.net.as_deref()
                            && !net.starts_with("unconnected-")
                        {
                            by_name
                                .entry(net)
                                .or_default()
                                .push((fp.reference.clone(), pad.number.clone()));
                        }
                    }
                }
                for (name, pins) in by_name {
                    let nodes: BTreeSet<(usize, String)> =
                        pins.iter().filter_map(|(r, p)| port_name(r, p)).collect();
                    if nodes.len() < 2 && name.starts_with("Net-") {
                        continue;
                    }
                    let k = nets.len();
                    for pin in pins {
                        pin_net.insert(pin, k);
                    }
                    nets.push(ZNet {
                        name: main_scope.fresh(&ident(name.trim_start_matches('/'), true), "net"),
                        source: name.to_owned(),
                        called: Vec::new(),
                        labelled: true,
                        nodes: nodes.into_iter().collect(),
                        ground: is_ground(name),
                        style: None,
                    });
                }
            }
        }
    }

    // A part that only the board has is on the nets the board gives it.
    let mut of_board: BTreeMap<String, usize> =
        board.map_or_else(BTreeMap::new, |b| board_net_map(b, &pin_net));
    if let (Some(_), Some(b)) = (netlist, board) {
        for (k, inst) in insts.iter().enumerate().filter(|(_, i)| i.sch_at.is_none()) {
            let Some(fp) = inst.board.and_then(|i| b.footprints.get(i)) else {
                continue;
            };
            for pad in &fp.pads {
                let net = pad.net.as_ref().filter(|n| !n.starts_with("unconnected-"));
                let port = comps.get(&inst.comp).and_then(|c| c.port_of(&pad.number));
                let (Some(net), Some(port)) = (net, port) else {
                    continue;
                };
                let index = *of_board.entry(net.clone()).or_insert_with(|| {
                    nets.push(ZNet {
                        name: main_scope.fresh(&ident(net.trim_start_matches('/'), true), "net"),
                        source: net.clone(),
                        called: Vec::new(),
                        labelled: true,
                        nodes: Vec::new(),
                        ground: is_ground(net),
                        style: None,
                    });
                    nets.len() - 1
                });
                let node = (k, port.name.clone());
                if !nets[index].nodes.contains(&node) {
                    nets[index].nodes.push(node);
                }
            }
        }
    }

    // Meanings: a net must not mix families (signal, supply, return); the lower family drops its meaning on
    // that pin of the component, for every instance.
    loop {
        let mut drop: BTreeSet<(String, String)> = BTreeSet::new();
        for net in &nets {
            let mut fams: BTreeMap<u8, Vec<(String, String)>> = BTreeMap::new();
            for (k, port) in &net.nodes {
                let comp_key = &insts[*k].comp;
                let Some(m) = comps
                    .get(comp_key)
                    .and_then(|c| c.ports.iter().find(|p| p.name == *port))
                    .and_then(|p| p.meaning)
                else {
                    continue;
                };
                fams.entry(family(m))
                    .or_default()
                    .push((comp_key.clone(), port.clone()));
            }
            if fams.len() > 1 {
                let top = fams.keys().max().copied().unwrap_or(0);
                for (f, pins) in fams {
                    if f != top {
                        drop.extend(pins);
                    }
                }
            }
        }
        if drop.is_empty() {
            break;
        }
        for (comp_key, port) in drop {
            if let Some(p) = comps
                .get_mut(&comp_key)
                .and_then(|c| c.ports.iter_mut().find(|p| p.name == port))
            {
                p.meaning = None;
            }
        }
    }

    let in_main = source.more.classes.iter().flat_map(|(_, of)| of);
    let tree = tree::build(
        tree::Flat {
            sheets: &source.sheets,
            insts: &insts,
            nets: &nets,
            bundles: netlist.as_ref().map_or(&[], |n| &n.bundles),
            in_main: in_main.filter_map(|n| of_board.get(n)).copied().collect(),
            meaning: &|k, port| {
                let ports = &comps.get(&insts[k].comp)?.ports;
                ports.iter().find(|p| p.name == port)?.meaning
            },
        },
        &mut types,
    );
    let tree = tree.filter(|tree| {
        if !tree.is_faithful {
            out.losses.push(Loss::new(
                "schematic.hierarchy",
                "the sheets are not modules: their nets would not be those of the schematic".to_owned(),
            ));
        }
        tree.is_faithful
    });
    if let Some(tree) = &tree {
        out.losses.extend(tree.losses.iter().cloned());
        main_scope = tree.scope.clone();
        for (inst, path) in insts.iter_mut().zip(&tree.parts) {
            inst.name.clone_from(path);
        }
        for (net, path) in nets.iter_mut().zip(&tree.nets) {
            net.name.clone_from(path);
        }
    }

    // main.zap
    let mut main = String::new();
    let _ = writeln!(
        main,
        "// Imported from {} (`{}`) by `{}`: every part on its own, connected as the",
        words.tool, source.file, words.command
    );
    let _ = writeln!(
        main,
        "// schematic connects it. The board is in main.pcb.zap, the drawing of the schematic in main.sch.zap,"
    );
    let _ = writeln!(
        main,
        "// the footprints in footprints/. What the import could not carry over is in {}.",
        words.report
    );
    if tree.is_some() {
        main.push_str("// Every sheet is a module in sheets/, with its drawing beside it.\n");
    } else {
        main.push_str(IMPORTS);
    }
    let mut library = format!("// The components and interfaces of the design.\n{IMPORTS}");
    // Where the component is that a module uses.
    let mut home: BTreeMap<&str, String> = BTreeMap::new();
    let mut comp_list: Vec<&Comp> = comps.values().collect();
    comp_list.sort_by(|a, b| a.name.cmp(&b.name));
    // A component with a body has files of its own: the body stands in one of its facet.
    let (with_body, plain): (Vec<&Comp>, Vec<&Comp>) =
        comp_list.into_iter().partition(|c| !c.bodies.is_empty());
    let mut modules = Scope::new();
    for comp in with_body {
        let module = modules.fresh(&comp.name.to_ascii_lowercase(), "part");
        if tree.is_none() {
            let _ = writeln!(main, "use ./parts/{module}::{}", comp.name);
        }
        home.insert(&comp.name, format!("parts/{module}"));
        let mut text = IMPORTS.to_owned();
        write_component(&mut text, comp);
        out.files.push((format!("src/parts/{module}.zap"), text));
        let bodies = comp
            .bodies
            .iter()
            .enumerate()
            .fold(String::new(), |mut out, (n, body)| {
                let _ = writeln!(out, "let body_{} = body({body})", n + 1);
                out
            });
        out.files.push((format!("src/parts/{module}.mech.zap"), bodies));
    }
    for comp in plain {
        write_component(if tree.is_some() { &mut library } else { &mut main }, comp);
        home.insert(&comp.name, "components".to_owned());
    }
    let mut blocks: Vec<Vec<String>> = vec![Vec::new(); insts.len()];
    for net in &nets {
        for (k, port) in &net.nodes {
            blocks[*k].push(format!("{port}: {}", net.name));
        }
    }
    for (k, port) in &nc {
        blocks[*k].push(format!("{port}: nc"));
    }
    // Every pin is connected or says that it is not.
    let named: BTreeSet<(usize, &str)> = nets
        .iter()
        .flat_map(|n| &n.nodes)
        .chain(&nc)
        .map(|(k, port)| (*k, port.as_str()))
        .collect();
    for (k, inst) in insts.iter().enumerate() {
        let ports = comps.get(&inst.comp).map_or(&[][..], |c| &c.ports);
        let open: Vec<&str> = ports
            .iter()
            .map(|p| p.name.as_str())
            .filter(|p| !named.contains(&(k, *p)))
            .collect();
        if open.is_empty() {
            continue;
        }
        blocks[k].extend(open.iter().map(|p| format!("{p}: nc")));
        if inst.sch_at.is_some() {
            out.losses.push(Loss::new(
                "schematic.open_pin",
                format!(
                    "`{}`: {} joined nothing in the schematic, without a no-connect flag; now `nc`",
                    inst.reference,
                    open.join(", ")
                ),
            ));
        }
    }
    let call = |k: usize, name: &str, mut block: Vec<String>| -> Option<String> {
        let inst = &insts[k];
        let comp = comps.get(&inst.comp)?;
        let mut args = Vec::new();
        if !inst.value.is_empty() {
            args.push(format!("value: {}", string(&inst.value)));
        }
        if let Some(fp) = &inst.footprint {
            args.push(format!("package: Fixed({})", string(fp)));
        }

        for (field, value) in &inst.fields {
            if value.is_empty() || value == "~" {
                continue;
            }
            if let Some((_, p)) = comp.params.iter().find(|(n, _)| n == field) {
                args.push(format!("{p}: {}", string(value)));
            }
        }
        block.sort();
        block.dedup();
        let call = format!("let {name} = {}({})", comp.name, args.join(", "));
        let text = if block.is_empty() {
            call
        } else {
            entries(&format!("{call} {{ "), &block, " }")
        };
        Some(text.lines().fold(String::new(), |mut out, line| {
            let _ = writeln!(out, "  {line}");
            out
        }))
    };
    match &tree {
        None => {
            main.push_str("\nboard Main() {\n");
            for net in &nets {
                let ground = if net.ground { " is Return" } else { "" };
                let _ = writeln!(main, "  net {}{ground}", net.name);
            }
            for (k, block) in blocks.into_iter().enumerate() {
                main.extend(call(k, &insts[k].name, block));
            }
            main.push_str("}\n");
        }
        Some(tree) => {
            for (name, members) in &tree.interfaces {
                let _ = writeln!(library, "\ninterface {name} {{");
                for member in members {
                    let _ = writeln!(library, "  net {member}");
                }
                library.push_str("}\n");
            }
            let comp_of = |k: usize| comps.get(&insts[k].comp).map(|c| c.name.as_str());
            for (n, module) in tree.modules.iter().enumerate() {
                let is_main = n + 1 == tree.modules.len();
                let (kind, up) = if is_main {
                    ("board", "./")
                } else {
                    ("module", "../")
                };
                let mut uses: BTreeSet<(&str, &str)> = (module.parts.iter())
                    .filter_map(|(k, _)| comp_of(*k))
                    .filter_map(|name| Some((home.get(name)?.as_str(), name)))
                    .collect();
                uses.extend(module.interfaces.iter().map(|i| ("components", i.as_str())));
                let mut by_file: BTreeMap<&str, Vec<String>> = BTreeMap::new();
                for (file, name) in uses {
                    by_file.entry(file).or_default().push(name.to_owned());
                }
                let mut text = if is_main {
                    std::mem::take(&mut main)
                } else {
                    String::new()
                };
                if module
                    .declared
                    .iter()
                    .any(|line| line.contains("Net") || line.contains(" is "))
                {
                    text.push_str("use std::electrical::*\n");
                }
                if module.parts.iter().any(|(k, _)| insts[*k].footprint.is_some()) {
                    text.push_str("use std::package::*\n");
                }
                for (file, names) in by_file {
                    let names = match names.as_slice() {
                        [name] => name.clone(),
                        names => entries("{", names, "}"),
                    };
                    let _ = writeln!(text, "use {up}{file}::{names}");
                }
                for used in &module.uses {
                    let of = &tree.modules[*used];
                    let folder = if is_main { "./sheets/" } else { "./" };
                    let _ = writeln!(text, "use {folder}{}::{}", of.file, of.name);
                }
                text.push('\n');
                if !is_main {
                    let _ = writeln!(text, "/// {}", module.doc.replace(['\n', '\r'], " "));
                }
                let _ = writeln!(text, "{kind} {}() {{", module.name);
                for line in module.declared.iter().chain(&module.placed) {
                    let _ = writeln!(text, "  {line}");
                }
                let mut blocks: BTreeMap<usize, Vec<String>> = BTreeMap::new();
                for (k, port, net) in &module.joined {
                    blocks.entry(*k).or_default().push(format!("{port}: {net}"));
                }
                for (k, name) in &module.parts {
                    text.extend(call(*k, name, blocks.remove(k).unwrap_or_default()));
                }
                text.push_str("}\n");
                if is_main {
                    main = text;
                } else {
                    out.files.push((format!("src/sheets/{}.zap", module.file), text));
                }
            }
            out.files.push(("src/components.zap".to_owned(), library));
        }
    }
    out.files.push(("src/main.zap".to_owned(), main));
    out.stats.components = comps.len();
    out.stats.instances = insts.len();
    out.stats.nets = nets.len();

    // main.sch.zap
    let drawn = format!(
        "// The schematic as {} drew it: every symbol at its sheet position (y up). Wires are routed again.\n\n",
        words.tool
    );
    for module in tree.iter().flat_map(|t| &t.modules) {
        let mut sch = drawn.clone();
        for (k, name) in &module.parts {
            if let Some((at, angle)) = insts[*k].sch_at {
                let _ = writeln!(sch, "{}", place(name, at, angle));
            }
        }
        if !module.labels.is_empty() {
            sch.push('\n');
        }
        for (net, style) in &module.labels {
            let _ = writeln!(sch, "label({net}, style: {style})");
        }
        out.files.push((
            match module.file.as_str() {
                "" => "src/main.sch.zap".to_owned(),
                file => format!("src/sheets/{file}.sch.zap"),
            },
            sch,
        ));
    }
    if netlist.is_some() && tree.is_none() {
        let sheets = &source.sheets;
        let mut sch = drawn;
        if sheets.len() > 1 {
            out.losses.push(Loss::new(
                "schematic.sheets",
                format!("the {} sheets are side by side on one canvas", sheets.len()),
            ));
        }
        // Where the next sheet begins; the first stays where it is.
        let mut from: Option<i64> = None;
        for (si, sheet) in sheets.iter().enumerate() {
            let placed: Vec<(&Inst, Pt, Angle)> = insts
                .iter()
                .filter(|i| i.sheet == Some(si))
                .filter_map(|i| i.sch_at.map(|(at, angle)| (i, at, angle)))
                .collect();
            let (Some(least), Some(most)) = (
                placed.iter().map(|(_, at, _)| at.x).min(),
                placed.iter().map(|(_, at, _)| at.x).max(),
            ) else {
                continue;
            };
            let shift = from.map_or(0, |from| up_to_step(from - least));
            from = Some(most + shift + SHEET_GAP);
            if sheets.len() > 1 {
                let name = if si == 0 && sheet.names.is_empty() {
                    "The root sheet".to_owned()
                } else {
                    format!("Sheet {}", sheet.names.join(" / "))
                };
                let _ = writeln!(
                    sch,
                    "{}// {}.",
                    if si == 0 { "" } else { "\n" },
                    name.replace(['\n', '\r'], " ")
                );
            }
            for (inst, at, angle) in placed {
                let at = Pt {
                    x: at.x + shift,
                    y: at.y,
                };
                let _ = writeln!(sch, "{}", place(&inst.name, at, angle));
            }
        }
        if nets.iter().any(|n| n.style.is_some()) {
            sch.push('\n');
        }
        for net in &nets {
            if let Some(style) = net.style {
                let _ = writeln!(sch, "label({}, style: {style})", net.name);
            }
        }
        out.files.push(("src/main.sch.zap".to_owned(), sch));
    }

    // main.pcb.zap
    if let Some(b) = board {
        let zap_net_of_board: BTreeMap<String, String> = (of_board.iter())
            .filter_map(|(net, k)| Some((net.clone(), nets.get(*k)?.name.clone())))
            .collect();
        if netlist.is_some() {
            out.net_mismatches = mismatches(b, &pin_net);
            if out.net_mismatches > 0 {
                out.losses.push(Loss::new(
                    "board.net_mismatch",
                    format!(
                        "{} pads are on a board net that differs from the schematic's connectivity; the schematic wins",
                        out.net_mismatches
                    ),
                ));
            }
        }
        let mut pcb = more::imports(&source.more);
        let _ = writeln!(
            pcb,
            "// The board as {} laid it out: placements, outline, zones and tracks with fixed nodes (y up).\n",
            words.tool
        );
        for inst in &insts {
            let Some(fp) = inst.board.and_then(|i| b.footprints.get(i)) else {
                continue;
            };
            let rot = zap_rotation(fp);
            let rot = if rot == Angle::ZERO {
                String::new()
            } else {
                format!(", rot: {}", zap_deg(rot))
            };
            let side = if fp.bottom { ", side: bottom" } else { "" };
            let _ = writeln!(
                pcb,
                "place({}, at: {}{rot}{side}, locked: true)",
                inst.name,
                zpt(fp.at)
            );
        }
        pcb.push('\n');
        let mut board_edge = None;
        match outline(b, &mut out.losses) {
            Some(points) if source.more.target.is_some() => {
                board_edge = Some(more::outline(&source.more, &points, &mut main_scope, &mut pcb));
            }
            Some(points) => {
                let points: Vec<String> = points.iter().map(|p| zpt(*p)).collect();
                let _ = writeln!(pcb, "{}", entries("board_outline(polygon([", &points, "]))"));
            }
            None => pcb.push_str("board_outline(fits(all, margin: 1mm))\n"),
        }
        let pin_of = |fp: &PcbFootprint, number: &str| -> Option<String> {
            let k = *inst_by_ref.get(fp.reference.as_str())?;
            if insts[k].board.is_none_or(|i| !std::ptr::eq(&b.footprints[i], fp)) {
                return None;
            }
            let comp = comps.get(&insts[k].comp)?;
            Some(format!("{}.{}", insts[k].name, comp.port_of(number)?.name))
        };
        zones(
            b,
            board_edge.as_ref().and_then(|e| e.inside.as_deref()),
            &zap_net_of_board,
            &mut main_scope,
            &mut pcb,
            &mut out.losses,
            &mut out.stats,
        );
        tracks(
            b,
            &zap_net_of_board,
            &pin_of,
            &mut main_scope,
            &mut pcb,
            &mut out.losses,
            &mut out.stats,
        );
        more::board(
            &source.more,
            b.zap_layers,
            &zap_net_of_board,
            board_edge.as_ref().map(|e| e.outline.as_str()),
            &mut main_scope,
            &mut pcb,
        );
        out.files.push(("src/main.pcb.zap".to_owned(), pcb));
    }

    for (name, text) in fp_files {
        out.files.push((format!("footprints/{name}.kicad_mod"), text));
    }
    out.stats.footprints = out.footprints.len();
    out.files.push((
        "zap.toml".to_owned(),
        format!("[package]\nname = {}\n", string(source.name)),
    ));
    let four = board.is_some_and(|b| b.zap_layers == 4);
    let param = |inst: &Inst, field: &str| {
        let comp = comps.get(&inst.comp)?;
        comp.params
            .iter()
            .find(|(n, _)| n == field)
            .map(|(_, p)| p.clone())
    };
    // On the board a part in a module keeps the designator it had there, without the path.
    let mut designated = String::new();
    for inst in insts.iter().filter(|_| tree.is_some()) {
        if inst.name != inst.reference && !inst.reference.is_empty() {
            let _ = writeln!(
                designated,
                "  designate({}, {})",
                inst.name,
                string(&inst.reference)
            );
        }
    }
    let text = match &source.more.target {
        Some(_) => more::contexts(source, &insts, &designated, &param),
        None => contexts(words, four, &designated),
    };
    out.files.extend(source.more.files.iter().cloned());
    out.files.push(("src/contexts.zap".to_owned(), text));
    out.files.push((words.report.to_owned(), report(source, &out)));
    out
}

/// What `main.zap` and a library of components use.
const IMPORTS: &str = "use std::electrical::*\nuse std::package::*\nuse std::symbol::Symbol\n";

/// `contexts.zap`: a part keeps the reference it has in KiCad, which is its name here, and a board with inner layers gets
/// the target whose stackup has them.
fn contexts(words: &Words, four_layers: bool, designated: &str) -> String {
    let (fab, target) = if four_layers {
        ("use std::fab::JlcpcbStandard4L\n", "  target: JlcpcbStandard4L\n")
    } else {
        ("", "")
    };
    let design = if designated.is_empty() {
        ""
    } else {
        "use std::design::designate\n"
    };
    format!(
        "// What the board is built with. A part is called what {tool} calls it: by its name in `Main`.
        use std::build::*
        {design}{fab}use ./main::Main

context Default {{
  root: Main()
{target}  designators: Designators {{ print: scope(of: board, policy: by((part, n) => \"{{part}}\")) }}
{designated}}}
",
        tool = words.tool
    )
}

/// The statement that places a symbol, by quarter turns.
fn place(name: &str, at: Pt, angle: Angle) -> String {
    let rot = match angle.quarter_turns().unwrap_or(0) {
        0 => String::new(),
        quarter => format!(", rot: {}", zap_deg(Angle(i64::from(quarter) * 90_000_000))),
    };
    format!("place({name}, at: {}{rot})", zpt(at))
}

fn write_component(main: &mut String, comp: &Comp) {
    main.push('\n');
    for line in comp.doc.lines().filter(|l| !l.trim().is_empty()) {
        let _ = writeln!(main, "/// {}", line.trim());
    }
    let _ = writeln!(main, "component {}(", comp.name);
    main.push_str("  value: String = \"\",\n");
    main.push_str("  package: Package = Unspecified,\n");
    if !comp.ports.is_empty() {
        let pads = comp.pads("pads: {Pin: PadId} = ");
        for line in format!("{pads},").lines() {
            let _ = writeln!(main, "  {line}");
        }
    }
    for line in format!("symbol: Symbol = {},", comp.symbol).lines() {
        let _ = writeln!(main, "  {line}");
    }
    for (_, p) in &comp.params {
        let _ = writeln!(main, "  {p}: String = \"\",");
    }
    main.push_str(") {\n");
    for port in &comp.ports {
        match port.meaning {
            Some(m) => {
                let _ = writeln!(main, "  port {}: Net is {m}", port.name);
            }
            None => {
                let _ = writeln!(main, "  port {}: Net", port.name);
            }
        }
    }

    main.push_str("}\n");
}

/// Between two sheets of a schematic on the canvas.
const SHEET_GAP: i64 = 127_000_000;

/// The next multiple of ten grid squares, so what was on the grid stays on it.
fn up_to_step(x: i64) -> i64 {
    const STEP: i64 = 25_400_000;
    let over = x.rem_euclid(STEP);
    if over == 0 { x } else { x - over + STEP }
}

/// The symbols of a library as Zap components (without power symbols), for `zap import kicad lib.kicad_sym`.
pub fn components_source(symbols: &BTreeMap<String, LibSymbol>) -> String {
    let mut out = format!("// Imported from a KiCad symbol library by `zap import kicad`.\n{IMPORTS}");
    let mut types = Scope::new();
    for lib in symbols.values().filter(|s| !s.power && !s.pins.is_empty()) {
        write_component(&mut out, &component_of(lib, &mut types));
    }
    out
}

fn report(source: &Source<'_>, out: &Output) -> String {
    let mut text = format!("# {} import of `{}`\n\n", source.words.tool, source.name);
    let s = out.stats;
    let _ = writeln!(
        text,
        "{} components, {} instances, {} nets, {} footprints, {} tracks, {} zones.\n",
        s.components, s.instances, s.nets, s.footprints, s.tracks, s.zones
    );
    if out.losses.is_empty() {
        text.push_str("Nothing was lost.\n");
    } else {
        text.push_str("## Not carried over\n\n");
        for l in &out.losses {
            let _ = writeln!(text, "- `{}`: {}", l.kind, l.message);
        }
    }
    text
}

/// The Zap net of every board net, by the majority of its pads' schematic nets.
fn board_net_map(b: &Board, pin_net: &BTreeMap<(String, String), usize>) -> BTreeMap<String, usize> {
    let mut votes: BTreeMap<&str, BTreeMap<usize, usize>> = BTreeMap::new();
    for fp in &b.footprints {
        for pad in &fp.pads {
            let Some(net) = pad.net.as_deref() else { continue };
            if let Some(k) = pin_net.get(&(fp.reference.clone(), pad.number.clone())) {
                *votes.entry(net).or_default().entry(*k).or_default() += 1;
            }
        }
    }
    votes
        .into_iter()
        .filter_map(|(net, v)| {
            let (k, _) = v.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?;
            Some((net.to_owned(), k))
        })
        .collect()
}

/// Pads whose board net does not match the schematic: pairs of pads together on one side and apart on
/// the other, counted per pad.
fn mismatches(b: &Board, pin_net: &BTreeMap<(String, String), usize>) -> usize {
    let mut board: BTreeMap<(String, String), &str> = BTreeMap::new();
    for fp in &b.footprints {
        for pad in &fp.pads {
            if let Some(net) = pad.net.as_deref().filter(|n| !n.starts_with("unconnected-")) {
                board.insert((fp.reference.clone(), pad.number.clone()), net);
            }
        }
    }
    let a: BTreeMap<(String, String), String> =
        pin_net.iter().map(|(k, v)| (k.clone(), v.to_string())).collect();
    let b: BTreeMap<(String, String), String> = board.into_iter().map(|(k, v)| (k, v.to_owned())).collect();
    crate::kicad::netlist::compare(&a, &b).len()
}

/// The board outline: the edge drawings chained into closed loops, the largest one.
fn outline(b: &Board, losses: &mut Vec<Loss>) -> Option<Vec<Pt>> {
    let mut pieces: Vec<Vec<Pt>> = Vec::new();
    let mut loops: Vec<Vec<Pt>> = Vec::new();
    for e in &b.edges {
        match e {
            Edge::Line(a, c) => pieces.push(vec![*a, *c]),
            Edge::Arc { start, mid, end } => {
                let mut pts = vec![*start];
                pts.extend(geom::arc(*start, *mid, *end, ARC_TOLERANCE));
                pieces.push(pts);
            }
            Edge::Circle { center, end } => loops.push(geom::circle(*center, *end, ARC_TOLERANCE)),
            Edge::Rect(a, c) => loops.push(vec![*a, Pt { x: c.x, y: a.y }, *c, Pt { x: a.x, y: c.y }]),
            Edge::Poly(pts) => loops.push(pts.clone()),
        }
    }
    // Chain open pieces end to end. Ends closer than KiCad's chaining tolerance join (an arc drawn by hand
    // can miss a line by micrometers); the chain keeps the point it has.
    let near = |a: Pt, b: Pt| (a.x - b.x).abs() <= OUTLINE_EPSILON && (a.y - b.y).abs() <= OUTLINE_EPSILON;
    while let Some(mut chain) = pieces.pop() {
        loop {
            let (first, last) = (chain[0], chain[chain.len() - 1]);
            if near(first, last) && chain.len() > 2 {
                chain.pop();
                loops.push(chain);
                break;
            }
            let Some(i) = pieces
                .iter()
                .position(|p| near(p[0], last) || near(p[p.len() - 1], last))
            else {
                losses.push(Loss::new(
                    "board.outline_open",
                    "an edge cut does not close; it is left out".to_owned(),
                ));
                break;
            };
            let mut next = pieces.swap_remove(i);
            if !near(next[0], last) {
                next.reverse();
            }
            chain.extend(next.into_iter().skip(1));
        }
    }
    let area = |pts: &Vec<Pt>| -> i128 {
        let mut a: i128 = 0;
        for (i, p) in pts.iter().enumerate() {
            let q = pts[(i + 1) % pts.len()];
            a += i128::from(p.x) * i128::from(q.y) - i128::from(q.x) * i128::from(p.y);
        }
        a.abs()
    };
    loops.retain(|l| l.len() >= 3);
    loops.sort_by_key(|l| std::cmp::Reverse(area(l)));
    if loops.len() > 1 {
        losses.push(Loss::new(
            "board.cutout",
            format!("{} cutouts inside the outline are not imported", loops.len() - 1),
        ));
    }
    loops.into_iter().next()
}

fn side_layer(n: u8, layer: &str) -> Option<String> {
    copper_position(n, layer).map(|l| layer_word(l, n))
}

/// A closed ring of points as a region.
fn polygon(points: &[Pt]) -> String {
    let points: Vec<String> = points.iter().map(|p| zpt(*p)).collect();
    entries("polygon([", &points, "])")
}

/// A ring without what is inside of `holes`.
fn region(outline: &[Pt], holes: &[Vec<Pt>]) -> String {
    let mut out = polygon(outline);
    for hole in holes.iter().filter(|h| h.len() >= 3) {
        let _ = write!(out, " - {}", polygon(hole));
    }
    out
}

fn zones(
    b: &Board,
    inside: Option<&str>,
    nets: &BTreeMap<String, String>,
    names: &mut Scope,
    pcb: &mut String,
    losses: &mut Vec<Loss>,
    stats: &mut Stats,
) {
    let mut first = true;
    for z in &b.zones {
        if z.keepout {
            losses.push(Loss::new(
                "board.keepout",
                "a rule area (keepout) is not imported".to_owned(),
            ));
            continue;
        }
        let Some(net) = z.net.as_ref().and_then(|n| nets.get(n)) else {
            losses.push(Loss::new(
                "board.zone_net",
                format!(
                    "a zone of `{}` has no net with pins; it is not imported",
                    z.net.as_deref().unwrap_or("no net")
                ),
            ));
            continue;
        };
        if z.outline.len() < 3 {
            continue;
        }
        let mut layers: Vec<String> = Vec::new();
        for l in &z.layers {
            match l.as_str() {
                "F&B.Cu" => layers.extend(["top".to_owned(), "bottom".to_owned()]),
                "*.Cu" => {
                    let n = b.zap_layers;
                    layers.extend((0..n).map(|l| layer_word(l, n)));
                }
                other => match side_layer(b.zap_layers, other) {
                    Some(s) => layers.push(s),
                    None => losses.push(Loss::new(
                        "board.inner_layer",
                        format!("a zone of `{net}` on `{other}` is not imported (Zap boards have two or four copper layers)"),
                    )),
                },
            }
        }
        if first {
            pcb.push('\n');
            first = false;
        }
        let connect = match z.pads.as_deref() {
            Some("yes") => "solid".to_owned(),
            other => {
                if other == Some("no") {
                    losses.push(Loss::new(
                        "board.zone_connect",
                        format!("a zone of `{net}` does not connect pads; it gets thermal reliefs"),
                    ));
                }
                format!(
                    "thermal(spoke: {}, gap: {})",
                    zap_mm(z.thermal_width),
                    zap_mm(z.thermal_gap)
                )
            }
        };
        let points: Vec<String> = z.outline.iter().map(|p| zpt(*p)).collect();
        let mut holes: String = z.holes.iter().map(|h| format!(" - {}", polygon(h))).collect();
        for (outline, inner) in &z.off {
            let area = region(outline, inner);
            let area = if inner.is_empty() {
                area
            } else {
                format!("({area})")
            };
            let _ = write!(holes, " - {area}");
        }
        let priority = if z.priority == 0 {
            String::new()
        } else {
            format!(", priority: {}", z.priority)
        };
        for layer in layers {
            let name = names.fresh(&format!("zone_{}", stats.zones + 1), "zone");
            let islands = if z.islands { ", islands: keep" } else { "" };
            let (group, within) = match inside {
                Some(inside) => ("(", format!(") & {inside}")),
                None => ("", String::new()),
            };
            let rest = format!(
                "]){holes}{within}, clearance: {}, connect: {connect}{priority}{islands})",
                zap_mm(z.clearance)
            );
            let open = format!("let {name} = zone({net}, on: {layer}, area: {group}polygon([");
            let _ = writeln!(pcb, "{}", entries(&open, &points, &rest));
            stats.zones += 1;
        }
    }
}

/// A vertex of a net's copper graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum V {
    At(Pt, u8),
    Via(Pt),
}

impl V {
    fn pt(self) -> Pt {
        match self {
            V::At(p, _) | V::Via(p) => p,
        }
    }
}

#[derive(Clone, Debug)]
struct E {
    a: V,
    b: V,
    width: Nm,
    layer: u8,
}

/// The Zap name of copper layer `l` (from the top) of a board with `n` copper layers: `top`, `bottom`,
/// or `inner(1)`, `inner(2)` in between.
fn layer_word(l: u8, n: u8) -> String {
    if l == 0 {
        "top".to_owned()
    } else if l + 1 >= n {
        "bottom".to_owned()
    } else {
        format!("inner({l})")
    }
}

/// The position (from the top) on a Zap board of `n` layers of the KiCad copper layer `name`; `None` for a layer the
/// Zap stackup lacks (inner layers past the second of a KiCad board with more than four).
fn copper_position(n: u8, name: &str) -> Option<u8> {
    if name == "F.Cu" {
        return Some(0);
    }
    if name == "B.Cu" {
        return Some(n - 1);
    }
    let i: u8 = name.strip_prefix("In")?.strip_suffix(".Cu")?.parse().ok()?;
    (i >= 1 && i + 1 < n).then_some(i)
}

/// The layer a via at a chain's end goes to from `l`: the bottom from any layer but the bottom, else the
/// top (a Zap via is drilled through; the far layer only names where the track goes on).
fn other_layer(l: u8, n: u8) -> u8 {
    if l + 1 >= n { 0 } else { n - 1 }
}

/// Tracks: per net, the segments and arcs as a graph; chains between special vertices (pads, vias, ends,
/// branches, width changes) become `track` statements, pads as pins and other points as fixed nodes,
/// shared vertices as junctions to the first chain that names them. Chains are written outward from the
/// pins, so a chain without a pad of its own takes its net through its junction.
#[allow(clippy::too_many_arguments)]
fn tracks(
    b: &Board,
    nets: &BTreeMap<String, String>,
    pin_of: &dyn Fn(&PcbFootprint, &str) -> Option<String>,
    names: &mut Scope,
    pcb: &mut String,
    losses: &mut Vec<Loss>,
    stats: &mut Stats,
) {
    let n = b.zap_layers;
    let layer_of = |l: &str| copper_position(n, l);
    let all: Vec<u8> = (0..n).collect();
    let bottom = [n - 1];
    // Pads by (point, layer) -> pin path, for pins of the zap net.
    let mut pads: BTreeMap<(Pt, u8), (String, Option<String>)> = BTreeMap::new();
    for fp in &b.footprints {
        for pad in &fp.pads {
            let Some(pin) = pin_of(fp, &pad.number) else {
                continue;
            };
            let net = pad.net.as_ref().and_then(|n| nets.get(n)).cloned();
            let center = fp.pad_center(pad);
            let layers: &[u8] = match pad.kind {
                PadType::ThruHole => &all,
                PadType::NpThruHole => &[],
                // The board lists a pad's copper on its own side: a part's near side, or the far one for a
                // finger on the back.
                _ if pad.layers.iter().any(|l| l == "B.Cu") => &bottom,
                _ => &[0],
            };
            for l in layers {
                pads.entry((center, *l)).or_insert((pin.clone(), net.clone()));
            }
        }
    }
    // Pads as disks of their shorter half side, for track ends inside a pad but off its center.
    let mut disks: Vec<(Pt, i64, u8, String, Option<String>)> = Vec::new();
    for fp in &b.footprints {
        for pad in &fp.pads {
            let Some(pin) = pin_of(fp, &pad.number) else {
                continue;
            };
            let net = pad.net.as_ref().and_then(|n| nets.get(n)).cloned();
            let layers: &[u8] = match pad.kind {
                PadType::ThruHole => &all,
                PadType::NpThruHole => &[],
                // The board lists a pad's copper on its own side: a part's near side, or the far one for a
                // finger on the back.
                _ if pad.layers.iter().any(|l| l == "B.Cu") => &bottom,
                _ => &[0],
            };
            let r = pad.size.0.min(pad.size.1).0 / 2;
            for l in layers {
                disks.push((fp.pad_center(pad), r, *l, pin.clone(), net.clone()));
            }
        }
    }
    // Every pad center of each pin: a pin on several pads attaches to the one nearest its neighbour.
    let mut pin_pads: BTreeMap<&str, Vec<Pt>> = BTreeMap::new();
    for ((p, _), (pin, _)) in &pads {
        let list = pin_pads.entry(pin.as_str()).or_default();
        if !list.contains(p) {
            list.push(*p);
        }
    }
    let dist2 = |a: Pt, b: Pt| {
        let (dx, dy) = (i128::from(a.x - b.x), i128::from(a.y - b.y));
        dx * dx + dy * dy
    };
    let mut by_net: BTreeMap<Option<String>, (Vec<E>, BTreeSet<Pt>)> = BTreeMap::new();
    let mut inner = 0;
    // Vias of another size than the default 0.6 mm / 0.3 mm state theirs.
    let mut via_sizes: BTreeMap<Pt, (Nm, Nm)> = BTreeMap::new();
    let mut open_vias: BTreeSet<Pt> = BTreeSet::new();
    // Vias that are not drilled through the board, with the layers they join; one of a layer that is not imported is
    // written as a through via.
    let mut via_kinds: BTreeMap<Pt, (ViaKind, u8, u8)> = BTreeMap::new();
    let mut other_vias = 0;
    for via in &b.vias {
        if via.kind != ViaKind::Through {
            match (layer_of(&via.layers.0), layer_of(&via.layers.1)) {
                (Some(a), Some(b)) if a != b => {
                    via_kinds.insert(via.at, (via.kind, a.min(b), a.max(b)));
                }
                _ => other_vias += 1,
            }
        }
        let net = via.net.as_ref().and_then(|n| nets.get(n)).cloned();
        by_net.entry(net).or_default().1.insert(via.at);
        if via.open {
            open_vias.insert(via.at);
        }
        if via.size != Nm(600_000) || via.drill != Nm(300_000) {
            via_sizes.insert(via.at, (via.size, via.drill));
        }
    }
    for t in &b.tracks {
        let Some(layer) = layer_of(&t.layer) else {
            inner += 1;
            continue;
        };
        let net = t.net.as_ref().and_then(|n| nets.get(n)).cloned();
        let entry = by_net.entry(net).or_default();
        let mut pts = vec![t.start];
        match t.mid {
            Some(mid) => pts.extend(geom::arc(t.start, mid, t.end, ARC_TOLERANCE)),
            None => pts.push(t.end),
        }
        for w in pts.windows(2) {
            if w[0] == w[1] {
                continue;
            }
            let v = |p: Pt| {
                if entry.1.contains(&p) {
                    V::Via(p)
                } else {
                    V::At(p, layer)
                }
            };
            entry.0.push(E {
                a: v(w[0]),
                b: v(w[1]),
                width: t.width,
                layer,
            });
        }
    }
    if inner > 0 {
        losses.push(Loss::new(
            "board.inner_layer",
            format!("{inner} track segments on inner layers past the second are not imported (Zap boards have four copper layers at most)"),
        ));
    }
    if b.tracks.iter().any(|t| t.mid.is_some()) {
        losses.push(Loss::new(
            "board.arc",
            format!("track arcs are polylines within {} nm", ARC_TOLERANCE),
        ));
    }
    let size_of = |via: &Pt| {
        let size = via_sizes.get(via).map_or(String::new(), |(s, d)| {
            format!(", drill: {}, diameter: {}", zap_mm(*d), zap_mm(*s))
        });
        let tent = if open_vias.contains(via) {
            ", tent: open"
        } else {
            ""
        };
        size + tent
    };
    let mut stray_vias = 0;
    let mut written_any = false;
    for (net, (edges, vias)) in &by_net {
        // Degree and incident edges per vertex.
        let mut incident: BTreeMap<V, Vec<usize>> = BTreeMap::new();
        for (i, e) in edges.iter().enumerate() {
            incident.entry(e.a).or_default().push(i);
            incident.entry(e.b).or_default().push(i);
        }
        let alone = vias.iter().filter(|via| !incident.contains_key(&V::Via(**via)));
        for via in alone {
            let Some(net) = net else {
                stray_vias += 1;
                continue;
            };
            let (from, to, kind) = match via_kinds.get(via) {
                Some((kind, a, b)) => (*a, *b, Some(kind)),
                None => (0, n - 1, None),
            };
            let on = if from == 0 {
                String::new()
            } else {
                format!(", on: {}", layer_word(from, n))
            };
            let made = kind.map_or(String::new(), |kind| {
                let (a, b) = (layer_word(from, n), layer_word(to, n));
                format!(", span: ({a}, {b}), kind: {}", kind.name())
            });
            let size = size_of(via);
            let track = names.fresh(&format!("trk_{}", stats.tracks + 1), "trk");
            let _ = writeln!(
                pcb,
                "{}let {track} = track([{net}]{on}, path: [via(id: \"v1\", at: {}{made}{size})])",
                if written_any { "" } else { "\n" },
                zpt(*via)
            );
            written_any = true;
            stats.tracks += 1;
        }
        let pin_at = |v: V| -> Option<&String> {
            let V::At(p, l) = v else { return None };
            pads.get(&(p, l)).filter(|(_, n)| n == net).map(|(pin, _)| pin)
        };
        let special = |v: V| -> bool {
            let inc = &incident[&v];
            if inc.len() != 2 || matches!(v, V::Via(_)) || pin_at(v).is_some() {
                return true;
            }
            let (e0, e1) = (&edges[inc[0]], &edges[inc[1]]);
            e0.width != e1.width || e0.layer != e1.layer
        };
        // Walk chains.
        let mut used = vec![false; edges.len()];
        let mut chains: Vec<(Vec<V>, Nm, u8)> = Vec::new();
        let starts: Vec<V> = incident.keys().copied().filter(|v| special(*v)).collect();
        let walk = |start: V, used: &mut Vec<bool>, chains: &mut Vec<(Vec<V>, Nm, u8)>, cyclic: bool| {
            for &ei in &incident[&start] {
                if used[ei] {
                    continue;
                }
                used[ei] = true;
                let e = &edges[ei];
                let (width, layer) = (e.width, e.layer);
                let mut chain = vec![start];
                let mut cur = if e.a == start { e.b } else { e.a };
                loop {
                    chain.push(cur);
                    if cur == start || !cyclic && special(cur) {
                        break;
                    }
                    let Some(&next) = incident[&cur].iter().find(|&&k| !used[k]) else {
                        break;
                    };
                    used[next] = true;
                    let n = &edges[next];
                    cur = if n.a == cur { n.b } else { n.a };
                }
                chains.push((chain, width, layer));
            }
        };
        for s in &starts {
            walk(*s, &mut used, &mut chains, false);
        }
        while let Some(i) = used.iter().position(|u| !u) {
            walk(edges[i].a, &mut used, &mut chains, true);
        }
        // A chain that returns to its start would name its own node as a junction: split it in two.
        let mut chains: Vec<(Vec<V>, Nm, u8)> = chains
            .into_iter()
            .flat_map(|(chain, w, l)| {
                if chain.len() > 2 && chain.first() == chain.last() {
                    let m = chain.len() / 2;
                    vec![(chain[..=m].to_vec(), w, l), (chain[m..].to_vec(), w, l)]
                } else {
                    vec![(chain, w, l)]
                }
            })
            .collect();
        // The pin at a chain end, when the board would attach the track to exactly that pad.
        let pin_end = |chain: &[V], i: usize| -> Option<String> {
            let v = chain[i];
            let pin = pin_at(v)?;
            let q = if i == 0 {
                chain.get(1)?
            } else {
                chain.get(i.checked_sub(1)?)?
            }
            .pt();
            let own = dist2(v.pt(), q);
            let nearest = pin_pads
                .get(pin.as_str())
                .is_some_and(|centers| centers.iter().all(|c| *c == v.pt() || dist2(*c, q) > own));
            nearest.then(|| pin.clone())
        };
        // The pin of a pad a chain end lies in, off the pad's center: the track then starts at the pad (a
        // short span inside its copper) so it has the pad's net.
        let pin_in = |chain: &[V], i: usize| -> Option<String> {
            let V::At(p, l) = chain[i] else { return None };
            if pin_end(chain, i).is_some() {
                return None;
            }
            disks
                .iter()
                .find(|(c, r, dl, _, n)| {
                    *dl == l && n == net && dist2(*c, p) <= i128::from(*r) * i128::from(*r)
                })
                .map(|d| d.3.clone())
        };
        let has_pin = |chain: &[V]| {
            let last = chain.len() - 1;
            [0, last]
                .iter()
                .any(|&i| pin_end(chain, i).is_some() || pin_in(chain, i).is_some())
        };
        // Emit outward from pins.
        let mut order: Vec<usize> = Vec::new();
        let mut placed = vec![false; chains.len()];
        let mut queue: VecDeque<usize> = (0..chains.len()).filter(|&c| has_pin(&chains[c].0)).collect();
        for &c in &queue {
            placed[c] = true;
        }
        loop {
            while let Some(c) = queue.pop_front() {
                order.push(c);
                let ends: Vec<V> = chains[c].0.clone();
                for (d, other) in chains.iter().enumerate() {
                    if !placed[d] && other.0.iter().any(|v| ends.contains(v)) {
                        placed[d] = true;
                        queue.push_back(d);
                    }
                }
            }
            match placed.iter().position(|p| !p) {
                Some(d) => {
                    placed[d] = true;
                    queue.push_back(d);
                }
                None => break,
            }
        }
        // Owners of shared vertices: (track name, node name).
        let mut owner: BTreeMap<V, (String, String)> = BTreeMap::new();
        let mut new_owners: Vec<(V, String)> = Vec::new();
        for c in order {
            let (chain, width, layer) = &mut chains[c];
            let layer = *layer;
            let last = chain.len() - 1;
            // A track is written from what it joins: an end of the call. Where there is nothing, an item is the end.
            let joins = |chain: &[V], owner: &BTreeMap<V, (String, String)>, i: usize| -> Option<String> {
                pin_end(chain, i)
                    .or_else(|| owner.get(&chain[i]).map(|(t, n)| format!("{t}.{n}")))
                    .or_else(|| pin_in(chain, i))
            };
            // Copper that only overlaps or touches others says its net itself.
            let stated = |ends: Vec<String>| match net {
                Some(net) if ends.is_empty() => vec![net.clone()],
                _ => ends,
            };
            if joins(chain, &owner, 0).is_none() && joins(chain, &owner, last).is_some() {
                chain.reverse();
            }
            let track = names.fresh(&format!("trk_{}", stats.tracks + 1), "trk");
            let on_vertex = |i: usize| pin_end(chain, i).is_some() || owner.contains_key(&chain[i]);
            let whole = [on_vertex(0), on_vertex(last)];
            let ends: Vec<String> = [0, last]
                .iter()
                .filter_map(|&i| joins(chain, &owner, i))
                .collect();
            let ends = stated(ends);
            let mut items = Vec::new();
            let mut base_layer = layer;
            for (i, v) in chain.iter().enumerate() {
                if i == 0 && whole[0] || i == last && whole[1] {
                    continue;
                }
                let k = items.len() + 1;
                let id = match v {
                    V::Via(p) => {
                        // The via switches to the chain's layer when it starts the chain, else to the other
                        // layer at the end.
                        let made = via_kinds
                            .get(p)
                            .filter(|(_, a, b)| i != 0 || layer == *a || layer == *b);
                        other_vias += usize::from(made.is_none() && via_kinds.contains_key(p));
                        let other = match made {
                            Some((_, a, b)) if layer == *a => *b,
                            Some((_, a, _)) => *a,
                            None => other_layer(layer, n),
                        };
                        let (from, to) = match made {
                            // The track ends at a layer between the two the via joins.
                            Some((_, a, b)) if layer != *a && layer != *b => (*a, *b),
                            _ if i == 0 => (other, layer),
                            _ => (layer, other),
                        };
                        if i == 0 {
                            base_layer = other;
                        }
                        let mut span = if from.min(to) == 0 && from.max(to) + 1 == n {
                            String::new()
                        } else {
                            format!(", span: ({}, {})", layer_word(from, n), layer_word(to, n))
                        };
                        if let Some((kind, ..)) = made {
                            let _ = write!(span, ", kind: {}", kind.name());
                        }
                        let size = size_of(p);
                        let id = format!("v{k}");
                        items.push(format!("via(id: \"{id}\", at: {}{span}{size})", zpt(*p)));
                        id
                    }
                    V::At(p, _) => {
                        let id = format!("n{k}");
                        items.push(format!("node(id: \"{id}\", at: {})", zpt(*p)));
                        id
                    }
                };
                if i == 0 || i == last {
                    new_owners.push((*v, id));
                }
            }
            for (v, id) in new_owners.drain(..) {
                owner.insert(v, (track.clone(), id));
            }
            if items.is_empty() {
                items.push("manual".to_owned());
            }
            let on = match base_layer {
                0 => String::new(),
                l => format!(", on: {}", layer_word(l, n)),
            };
            let open = format!(
                "let {track} = track([{}], width: {}{on}, path: [",
                ends.join(", "),
                zap_mm(*width)
            );
            let _ = writeln!(
                pcb,
                "{}{}",
                if written_any { "" } else { "\n" },
                entries(&open, &items, "])")
            );
            written_any = true;
            stats.tracks += 1;
        }
    }
    if other_vias > 0 {
        losses.push(Loss::new(
                "board.via_kind",
                format!(
                    "{other_vias} blind, buried or micro vias are imported as through vias, with their size: they join a layer \
                     that is not imported, or a track starts between their ends"
                ),
            ));
    }
    if stray_vias > 0 {
        losses.push(Loss::new(
            "board.stray_via",
            format!("{stray_vias} vias without a track and without a net that a part is on are not imported"),
        ));
    }
}
