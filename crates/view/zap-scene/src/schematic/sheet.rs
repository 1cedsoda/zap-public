//! A drawn sheet: the scene, what its pick ids stand for, and the placed structure behind it.

use std::collections::BTreeMap;

use zap_base::num::Point2;
use zap_geom::schematic::Cut;
use zap_model::Path;
use zap_model::schematic::{LabelKind, Side, SymbolKind};

use crate::{PickId, Scene, Source, SourceId};

/// What a pick id stands for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PickTarget {
    Instance(Path),
    Pin(Path),
    /// A port of the sheet's own component, a pin of its port tab.
    Port(Path),
    /// A bus on the sheet by the interface port it is called by; its pins are pins and ports like any other.
    Bus(Path),
    /// A net by its derived name ([`zap_model::Net::name`]).
    Net(String),
}

impl From<&PickTarget> for Source {
    fn from(target: &PickTarget) -> Source {
        match target {
            PickTarget::Instance(path) => Source::Instance(path.clone()),
            PickTarget::Pin(path) => Source::Pin(path.clone()),
            PickTarget::Port(path) => Source::Port(path.clone()),
            PickTarget::Net(name) => Source::Net(name.clone()),
            PickTarget::Bus(path) => Source::Bus(path.clone()),
        }
    }
}

/// A pin on the sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedPin {
    pub path: Path,
    pub side: Side,
    /// The connection point.
    pub at: Point2,
    /// The net it is on; `None` if it is on no net with a pin (unconnected).
    pub net: Option<String>,
    /// A whole interface port, drawn as one bus pin.
    pub bus: bool,
}

/// A symbol on the sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedSymbol {
    /// The instance; for the port tab the sheet's own; for one unit of a part with several (a dual op-amp),
    /// the instance's path with the unit's name (`u2.a`).
    pub instance: Path,
    pub kind: SymbolKind,
    /// The column of the automatic arrangement, counted from the left within the symbol's circuit (separate
    /// circuits are arranged on their own and packed side by side); 0 for stated positions.
    pub column: u32,
    /// Placed where the schematic file says (`at`, or `near` an anchor).
    pub fixed: bool,
    /// Where the symbol's own origin lies on the sheet and how it is turned (quarter turns
    /// counterclockwise): what `place(x, at: (..), rot: ..)` states to keep it here.
    pub origin: Point2,
    pub quarter_turns: u8,

    /// `place` without `rot` draws it just so, too: it stands as it does by itself.
    pub automatic: bool,
    /// Mirrored left to right before it is turned (`mirror`).
    pub mirror: bool,
    /// How far from where its own sheet has it, to make room for the blocks drawn open: `origin` less this is what
    /// `place` states. Of an open block, how far the origin of its sheet lies from where the block stands closed.
    pub aside: Point2,
    /// A block drawn open, with its sheet inside ([`Schematic::open`]).
    pub open: bool,
    /// The box around everything the symbol draws, including room for its labels and rail symbols.
    pub min: Point2,
    pub max: Point2,
    /// In path order.
    pub pins: Vec<PlacedPin>,
}

/// One straight, axis-parallel wire segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wire {
    pub net: String,
    pub from: Point2,
    pub to: Point2,
}

/// A junction dot where three or more segments of a net meet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Junction {
    pub net: String,
    pub at: Point2,
}

/// A label or rail symbol of a net, attached to a pin or a wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetLabel {
    pub net: String,
    /// What it says: the net's name in the module of the sheet.
    pub text: String,
    /// The pin it stands at; `None` on a wire.
    pub pin: Option<Path>,
    /// The point of the pin or wire it is attached to.
    pub on: Point2,
    /// The end of its stub.
    pub at: Point2,
    pub kind: LabelKind,
}

/// An interface connection drawn as one thick line, or the port of a block that is taken apart beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bus {
    /// The interface port it is called by (`mcu.i2c`).
    pub port: Path,
    /// What it carries: each member's name in the interface and its net.
    pub members: Vec<(String, String)>,
    /// Its line, in axis-parallel pieces.
    pub wires: Vec<(Point2, Point2)>,
    pub entries: Vec<BusEntry>,
}

/// Where a member joins a bus: a 45° stub with the member's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusEntry {
    pub member: String,
    pub net: Option<String>,
    /// The pin it belongs to; `None` where a wire or a label leaves the bus on the sheet.
    pub pin: Option<Path>,
    /// Where the net goes on, and the point of the bus it enters at.
    pub at: Point2,
    pub on: Point2,
}
/// A piece of a net on a sheet: what its wires join, or one pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetPiece {
    pub net: String,
    /// A point of it.
    pub at: Point2,
    /// The labels on it, by index into [`Schematic::labels`].
    pub labels: Vec<usize>,
}

/// The sheet of a block that is drawn open on another sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSheet {
    pub sheet: Path,
    /// Where its own origin lies.
    pub at: Point2,
    /// The block around it, leads included.
    pub min: Point2,
    pub max: Point2,
    /// Where it is pulled apart for open blocks of its own, in its own coordinates.
    pub cuts: Vec<Cut>,
}
/// A realized sheet: the scene and the structure it was drawn from. Every list is in a deterministic order:
/// symbols by path, wires, junctions and labels by net name and then pin path.
#[derive(Clone, Debug)]
pub struct Schematic {
    pub scene: Scene,
    pub picks: BTreeMap<PickId, PickTarget>,
    /// What the source ids of its items stand for.
    pub sources: BTreeMap<SourceId, Source>,
    pub symbols: Vec<PlacedSymbol>,
    pub wires: Vec<Wire>,
    pub junctions: Vec<Junction>,
    pub labels: Vec<NetLabel>,
    /// By the port each is called by.
    pub buses: Vec<Bus>,
    /// Where the sheet is pulled apart for its open blocks, in this order.
    pub cuts: Vec<Cut>,
    /// The sheets drawn inside this one, each before those inside it. What they draw is in the other lists too.
    pub open: Vec<OpenSheet>,
    /// The symbols with a stated position that make room for an open block, here or on a sheet inside.
    pub moved: Vec<Path>,
    /// What the realization could not use, by instance (a `symbol` without a generator): the instance is
    /// drawn as a box instead.
    pub diagnostics: Vec<(Path, zap_base::diag::Diagnostic)>,
}

impl Schematic {
    /// The pieces every net is drawn in. Nets do not teleport: where a net has several, each has a label.
    pub fn pieces(&self) -> Vec<NetPiece> {
        fn root(parent: &[usize], mut i: usize) -> usize {
            while parent[i] != i {
                i = parent[i];
            }
            i
        }
        let mut nets: BTreeMap<&str, Vec<(Point2, Point2)>> = BTreeMap::new();
        for w in &self.wires {
            nets.entry(&w.net).or_default().push((w.from, w.to));
        }
        for pin in self.symbols.iter().flat_map(|s| &s.pins) {
            if let Some(net) = &pin.net {
                nets.entry(net).or_default().push((pin.at, pin.at));
            }
        }
        // An entry with a label stands alone beside its bus.
        for entry in self.buses.iter().flat_map(|b| &b.entries) {
            if let Some(net) = entry.net.as_deref().filter(|_| entry.pin.is_none()) {
                nets.entry(net).or_default().push((entry.at, entry.at));
            }
        }
        for (_, net) in self.buses.iter().flat_map(|b| &b.members) {
            nets.entry(net).or_default();
        }
        let through = self.through_tabs();
        let mut out = Vec::new();
        for (net, lines) in nets {
            let mut points: Vec<Point2> = lines.iter().flat_map(|l| [l.0, l.1]).collect();
            points.sort_unstable();
            points.dedup();
            let index = |p: &Point2| points.binary_search(p).unwrap_or(0);
            // A node for each point, then one for each bus with the net.
            let carries = |bus: &&Bus| bus.members.iter().any(|(_, of)| of == net);
            let buses: Vec<&Bus> = self.buses.iter().filter(carries).collect();
            let mut parent: Vec<usize> = (0..points.len() + buses.len()).collect();
            let mut join = |a: usize, b: usize| {
                let (a, b) = (root(&parent, a), root(&parent, b));
                parent[a.max(b)] = a.min(b);
            };
            for (a, b) in &lines {
                join(index(a), index(b));
            }
            // A bus joins what enters it as the net; where nothing does, it is a piece of the net on its own.
            let own = |e: &&BusEntry| e.net.as_deref() == Some(net);
            for (k, bus) in buses.iter().enumerate() {
                let entries = bus.entries.iter().filter(own);
                for i in entries.filter_map(|e| points.binary_search(&e.at).ok()) {
                    join(i, points.len() + k);
                }
            }
            let node = |pin: &PlacedPin| {
                let ends = |bus: &&Bus| bus.wires.iter().any(|w| w.0 == pin.at || w.1 == pin.at);
                match pin.bus {
                    true => buses.iter().position(ends).map(|k| points.len() + k),
                    false if pin.net.as_deref() == Some(net) => points.binary_search(&pin.at).ok(),
                    false => None,
                }
            };
            for (a, b) in &through {
                if let (Some(a), Some(b)) = (node(a), node(b)) {
                    join(a, b);
                }
            }
            let mut pieces: BTreeMap<usize, NetPiece> = BTreeMap::new();
            for (i, at) in points.iter().enumerate() {
                pieces.entry(root(&parent, i)).or_insert_with(|| NetPiece {
                    net: net.to_owned(),
                    at: *at,
                    labels: Vec::new(),
                });
            }
            for (k, label) in self.labels.iter().enumerate().filter(|(_, l)| l.net == net) {
                let on = |l: &&(Point2, Point2)| {
                    let within = |p: i64, a: i64, b: i64| a.min(b) <= p && p <= a.max(b);
                    within(label.on.x.0, l.0.x.0, l.1.x.0) && within(label.on.y.0, l.0.y.0, l.1.y.0)
                };
                let piece = lines.iter().find(on).map(|l| root(&parent, index(&l.0)));
                if let Some(piece) = piece.and_then(|r| pieces.get_mut(&r)) {
                    piece.labels.push(k);
                }
            }
            for (k, bus) in buses.iter().enumerate() {
                let start = bus.entries.iter().find(own).map(|e| e.at);
                let at = start.or(bus.wires.first().map(|w| w.0));
                let piece = root(&parent, points.len() + k);
                if let Some(at) = at.filter(|_| piece >= points.len()) {
                    let labels = self.labels.iter().enumerate();
                    let here = labels.filter(|(_, l)| l.net == net && l.on == at);
                    let piece = pieces.entry(piece).or_insert_with(|| NetPiece {
                        net: net.to_owned(),
                        at,
                        labels: Vec::new(),
                    });
                    piece.labels.extend(here.map(|(k, _)| k));
                }
            }
            out.extend(pieces.into_values());
        }
        out
    }
    /// The two sides of every port of an open block: the wires outside end at the one, those of its own sheet at the
    /// other. An interface may be one bus on one side and taken apart into its members on the other.
    fn through_tabs(&self) -> Vec<(&PlacedPin, &PlacedPin)> {
        let mut out = Vec::new();
        for block in self.symbols.iter().filter(|s| s.open) {
            let is_tab = |s: &&PlacedSymbol| s.kind == SymbolKind::Port && s.instance == block.instance;
            for inside in self.symbols.iter().filter(is_tab).flat_map(|tab| &tab.pins) {
                let is_other_side = |pin: &&PlacedPin| {
                    pin.path.starts_with(&inside.path) || inside.path.starts_with(&pin.path)
                };
                out.extend(block.pins.iter().filter(is_other_side).map(|pin| (pin, inside)));
            }
        }
        out
    }
}
