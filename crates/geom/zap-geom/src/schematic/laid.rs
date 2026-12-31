//! A sheet laid out, as plain data: what the design says about it ([`Sheet`]), where everything went
//! ([`Arranged`]) and how it is wired ([`Wired`]). `zap_solvers::schematic` makes it, `zap_scene::schematic`
//! draws it; neither knows the other.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_model::schematic::{BoxLayout, FixedWire, LabelKind, PassiveKind, RailKind};
use zap_model::{Design, Net, Netlist, Path, Value};

use crate::schematic::drawing::PartSymbol;
use crate::schematic::symbol::{Drawn, Field, PinIn, Sym};
use crate::schematic::{Xf, Xy};

/// A design prepared for laying out and drawing its sheets: with its netlist, computed once and shared by
/// every sheet.
#[derive(Debug)]
pub struct DesignNets<'a> {
    pub design: &'a Design,
    netlist: Arc<Netlist>,
    symbols: Option<&'a BTreeMap<Path, PartSymbol>>,
}

impl<'a> DesignNets<'a> {
    pub fn new(design: &'a Design) -> DesignNets<'a> {
        DesignNets::with_netlist(design, design.netlist())
    }

    /// With the netlist of `design`, or of one with the same nodes and connections: the nets are the same.
    pub fn with_netlist(design: &'a Design, netlist: Arc<Netlist>) -> DesignNets<'a> {
        DesignNets {
            design,
            netlist,
            symbols: None,
        }
    }

    /// With the drawings the design has for its own parts.
    #[must_use]
    pub fn with_symbols(mut self, symbols: &'a BTreeMap<Path, PartSymbol>) -> DesignNets<'a> {
        self.symbols = Some(symbols);
        self
    }

    /// How the design draws the part at `path`; `None` for boxes.
    pub fn symbol(&self, path: &Path) -> Option<&'a PartSymbol> {
        self.symbols?.get(path)
    }

    /// Every net of the design, in path order of their names.
    pub fn nets(&self) -> &[Net] {
        self.netlist.nets()
    }

    /// The net `path` is on.
    pub fn net_of(&self, path: &Path) -> Option<&Net> {
        self.netlist.net_of(path)
    }
}

/// A pin of a symbol on the sheet: indices into the symbol list and its pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Term {
    pub sym: usize,
    pub pin: usize,
}

/// A net as seen on one sheet.
#[derive(Clone, Debug)]
pub struct NetInfo {
    pub name: String,
    /// What its labels say on this sheet: its name in the module the sheet shows. No two nets of a sheet have the
    /// same one.
    pub text: String,
    /// Named by a declared net or port rather than derived from a pin.
    pub named: bool,
    pub rail: Option<RailKind>,
    /// It is no net but a bus: an interface connection drawn as one line.
    pub bus: Option<Cable>,
    /// Its labels found no room where the grid router was to wire it: the arrangement keeps some.
    pub roomy: bool,
    /// The pins of the sheet's symbols on this net, in symbol then pin order.
    pub terms: Vec<Term>,
}

/// What a bus carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cable {
    /// The interface port it is called by.
    pub port: Path,
    /// The nets in it by the member of that port they are on (`sda`), in path order.
    pub members: Vec<(String, String)>,
    /// A wire of it is stated.
    pub stated: bool,
}

/// A member's way out of a bus on the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tap {
    /// The bus and the member's net, by net index.
    pub bus: usize,
    pub net: usize,
    /// Where the entry meets the bus, and where the member's wire or label begins.
    pub on: Xy,
    pub at: Xy,
}
/// An instance (or one unit of it) or a port of the sheet, with its pins.
#[derive(Debug)]
pub struct Raw<'a> {
    /// The instance; for the port tab the sheet's own instance.
    pub path: &'a Path,
    /// The symbol's own path: the instance's, or for one unit of several `instance.unit`.
    pub sym_path: Path,
    /// The port tab, all ports of the sheet on one symbol, rather than an instance.
    pub port: bool,
    pub part: bool,
    pub component: &'a str,
    pub params: Option<&'a BTreeMap<String, Value>>,
    pub pins: Vec<&'a Path>,
    /// How it is drawn.
    pub drawn: Drawn,
    /// The drawing the design has for the part.
    pub own: Option<&'a PartSymbol>,
    /// Where its pins go on a box, when the part states it.
    pub plan: PinPlan,
}

/// Where the pins of a box go.
#[derive(Clone, Debug)]
pub enum PinPlan {
    /// By their roles and groups.
    Auto,
    /// Numbered in order, on one side (two rows: the first port left, the second right).
    Connector,
    /// As the part states (`Symbol::Box`).
    Stated(BoxLayout),
}

impl Raw<'_> {
    pub fn passive(&self) -> bool {
        self.part && self.pins.len() == 2 && matches!(self.drawn, Drawn::Passive(_))
    }
}

/// What the design says about one sheet.
#[derive(Debug)]
pub struct Sheet<'a> {
    /// The instances of the sheet in path order, then the tab with the ports of its own component.
    pub raws: Vec<Raw<'a>>,
    /// Label styles stated per pin of the sheet, and per net.
    pub pin_style: BTreeMap<&'a Path, LabelKind>,
    pub net_style: BTreeMap<String, LabelKind>,
    pub nets: Vec<NetInfo>,
    pub net_index: BTreeMap<String, usize>,
    pub net_of_pin: BTreeMap<&'a Path, String>,
    pub rail_of_pin: BTreeMap<&'a Path, RailKind>,
    /// A path that names each net, for stated fields by net path.
    pub net_paths: BTreeMap<&'a str, &'a Path>,
    /// The port of the sheet's own component each net reaches it through, bundled in a bus or not, by net name.
    pub ports: BTreeMap<String, &'a Path>,
    /// The bus pin each pin gathered into one lies in.
    pub bundled: BTreeMap<&'a Path, &'a Path>,
    /// The net of each of them, by name.
    pub bundled_net: BTreeMap<&'a Path, String>,
    /// The generated symbol of each raw, in its own frame, not yet turned.
    pub local: Vec<Sym>,
    /// What each instance's symbol is built from, to build it again: a passive once its orientation is
    /// known, a block once its pins are ordered.
    pub rebuild: Vec<Option<Recipe>>,
    /// `symbol` values the library could not use, by instance.
    pub diagnostics: Vec<(Path, zap_base::diag::Diagnostic)>,
    /// The interface ports a bus can be drawn to.
    pub bus_ports: BTreeSet<&'a Path>,
    /// Of each raw.
    pub evidence: Vec<Evidence>,
    /// The nets that are rails by their meaning alone, not by a name or a pin.
    pub rails_by_meaning: BTreeSet<usize>,
}

/// What the design says of a symbol that no wire shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    /// Its place among the statements of the sheet.
    pub order: usize,
    /// A connector: signals and supplies come in and go out there.
    pub plug: bool,
    /// The pins that provide a supply (the output of a regulator).
    pub gives: Vec<usize>,
}
/// What an instance's symbol is built from.
#[derive(Debug)]
pub struct Recipe {
    /// The kind of a drawn passive.
    pub passive: Option<PassiveKind>,
    pub name: String,
    pub fields: Vec<Field>,
    pub pins: Vec<PinIn>,
}

impl Sheet<'_> {
    /// The label pin `pin` gets where it is not wired.
    pub fn label_of(&self, pin: &Path) -> Option<LabelKind> {
        label_for(
            pin,
            (&self.pin_style, &self.net_style),
            &self.net_of_pin,
            &self.rail_of_pin,
        )
    }

    /// The label of pin `k` of symbol `s`.
    pub fn kind_of(&self, s: usize, k: usize) -> LabelKind {
        self.label_of(self.raws[s].pins[k]).unwrap_or(LabelKind::Net)
    }

    /// The index of the net on `pin`.
    pub fn net_at(&self, pin: &Path) -> Option<usize> {
        self.net_of_pin
            .get(pin)
            .and_then(|name| self.net_index.get(name.as_str()))
            .copied()
    }

    /// The name net `i` is picked by on the sheet of `sheet`: on a block's sheet, a net that reaches the block
    /// through one of its ports is the port (`bar.rail.gnd`), the name it has inside the block; otherwise the
    /// net's own name (`gnd`, `bar.r1.b`).
    pub fn pick_name(&self, sheet: &Path, i: usize) -> String {
        let net = &self.nets[i];
        let port = self.ports.get(&net.name).filter(|_| !sheet.is_root());
        port.map_or_else(|| net.name.clone(), ToString::to_string)
    }
}

/// The label a pin gets where it is not wired: stated for the pin, for its net, a rail symbol, or a
/// plain net flag. `None` for a pin on no net.
pub fn label_for(
    pin: &Path,
    (pin_style, net_style): (&BTreeMap<&Path, LabelKind>, &BTreeMap<String, LabelKind>),
    net_of_pin: &BTreeMap<&Path, String>,
    rail_of_pin: &BTreeMap<&Path, RailKind>,
) -> Option<LabelKind> {
    let net = net_of_pin.get(pin)?;
    Some(
        pin_style
            .get(pin)
            .or_else(|| net_style.get(net))
            .copied()
            .or_else(|| rail_of_pin.get(pin).map(|r| rail_label(*r)))
            .unwrap_or(LabelKind::Net),
    )
}

/// Where everything goes, in sheet coordinates.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// Translation of each symbol's local coordinates.
    pub offset: Vec<Xy>,
    /// Wire segments by net index.
    pub wires: Vec<(usize, Xy, Xy)>,
    pub junctions: Vec<(usize, Xy)>,
    /// Pins that get a net label.
    pub labels: Vec<(usize, Term)>,
    /// Pins that get a rail symbol.
    pub rails: Vec<(usize, Term)>,
    /// The box around the symbols, their labels and the channels.
    pub min: Xy,
    pub max: Xy,
}

/// The symbols of a sheet in place.
#[derive(Clone, Debug)]
pub struct Arranged<'a> {
    /// The port tab, if the sheet's component has ports.
    pub tab: Option<usize>,
    /// The stated position of each symbol, if any; the port tab's too, which goes to the sheet's edge once
    /// everything else is placed.
    pub fixed: Vec<Option<Xf>>,
    /// Each symbol as laid out: turned where stated, in its own frame.
    pub syms: Vec<Sym>,
    /// Where each symbol's frame lies on the sheet.
    pub offset: Vec<Xy>,
    /// Each symbol's frame on the sheet, for the symbol as generated (`Sheet::local`).
    pub frames: Vec<Xf>,
    pub pin_term: BTreeMap<&'a Path, Term>,
    /// Nets the column router cannot take: with a pin on a stated symbol or a stated wire.
    pub free: BTreeSet<usize>,
    /// Stated wires and the index of their net.
    pub wire_nets: Vec<(usize, &'a FixedWire)>,
    /// The symbols placed automatically, and each one's index among them.
    pub auto: Vec<usize>,
    pub auto_of: BTreeMap<usize, usize>,
    /// The column of each automatic symbol.
    pub column: Vec<usize>,
    /// The automatic part as the column router left it, before `shift`.
    pub layout: Layout,
    /// How far the automatic part moves to lie beside the stated one.
    pub shift: Xy,
}

/// A net label that stands on a wire instead of at a pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Flag {
    pub net: usize,
    /// The point of the wire it stands on, and the way it leaves it.
    pub at: Xy,
    pub out: Xy,
}
/// The nets of a sheet as wired.
#[derive(Clone, Debug)]
pub struct Wired {
    /// The segments of each wired net, by net index.
    pub segs: BTreeMap<usize, Vec<(Xy, Xy)>>,
    /// The pins that get a label (or a rail symbol) instead of a wire, with their net.
    pub labelled: Vec<(usize, Term)>,
    /// Labels on the wires of pieces no pin of which has one.
    pub flags: Vec<Flag>,
    /// Where members leave the buses.
    pub taps: Vec<Tap>,
}

/// A sheet laid out: what the design says about it, where everything went and how it is wired. Painting
/// reads it and nothing else.
#[derive(Debug)]
pub struct Laid<'a> {
    pub sheet: Sheet<'a>,
    pub arranged: Arranged<'a>,
    pub wired: Wired,
}

/// The label a rail gets at a pin: its symbol.
pub fn rail_label(rail: RailKind) -> LabelKind {
    match rail {
        RailKind::Supply => LabelKind::Supply,
        RailKind::Ground => LabelKind::Ground,
    }
}
