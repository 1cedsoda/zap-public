//! Tracks as stated in layout files (`docs/07-layout.typ`, "Tracks are constrained geometry", "Track nodes"),
//! as plain data with absolute paths: a chain of nodes joined by spans. Nodes are pads, fixed points,
//! points relative to an anchor (they follow the part), free points the router chooses, and vias, which
//! change the layer. Each span is `manual` (its vertices are constants) or `auto` (left to the router).
//! The board view resolves nodes against the placed footprints and routes.

use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2, Vec2};

use crate::{Path, PlaceAnchor};

/// A copper layer as a track names it.
pub type TrackLayer = crate::ZoneLayer;

/// Where a node is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NodePos {
    /// The center of the pad a pin sits on; the track is attached to it and follows the part.
    Pad { part: Path, pin: Path },
    /// A constant point in the frame of the instance that states the track (`at (12mm, 4mm)`).
    Fixed(Point2),
    /// An offset from an anchor in the anchor's part frame (`at (1mm, 0mm) from u1.vdd`): it moves and
    /// turns with the part.
    Relative { anchor: PlaceAnchor, offset: Vec2 },
    /// A node of another track of the same layout (`main_bus.n2`): a junction where this track joins it.
    Junction { track: Path, node: String },
    /// Open: the router places it on the route between its neighbours (`free`, or no `at`).
    Free,
}

/// One node of a track.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrackNode {
    /// The node's name (`n1`); a pad is named by its pin path.
    pub name: String,
    pub pos: NodePos,
    /// Snap the position to this grid.
    pub grid: Option<Nm>,
    /// The segment arriving at this node runs at a multiple of this angle; the node is
    /// moved onto the nearest such ray from the previous node.
    pub angle: Option<Angle>,
    /// The width from this node on (`width 0.5mm`): a spec change along the track.
    pub width: Option<Nm>,
    /// A via: the track continues on this layer (`via v1 at (..) to bottom`).
    pub via: Option<TrackLayer>,
    /// A via's copper diameter and drill (`size 0.45mm drill 0.2mm`); the fab target's where `None`.
    pub via_size: Option<(Nm, Nm)>,
    /// How the via is made; `None` is one through the board.
    pub via_style: Option<Box<crate::ViaSpec>>,
    pub span: Span,
}

/// How a span between two consecutive nodes is routed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpanMode {
    /// Straight through these vertices (in the stating instance's frame); none is a straight line.
    Manual(Vec<Point2>),
    /// Left to the router.
    Auto,
}

/// The form of a meander.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TuneShape {
    Trombone,
    #[default]
    Accordion,
    Sawtooth,
}

/// The side of a track lobes stand on, seen along it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TuneSide {
    #[default]
    Both,
    Left,
    Right,
}

/// One `tune`: the copper of the tracks gets meanders until each is as long as asked. The nodes of the tracks stay as
/// stated; the lobes follow from them on every build.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TuneSpec {
    pub tracks: Vec<Path>,
    /// Without it, as long as the longest of them.
    pub to: Option<Nm>,
    /// How far from the target a length may be.
    pub tolerance: Nm,
    /// The most the two tracks of a pair (a bundle of two) may differ.
    pub skew: Option<Nm>,
    pub shape: TuneShape,
    pub amplitude: Nm,
    pub spacing: Nm,
    pub side: TuneSide,
    /// Lobes stand only between these two items of the first track.
    pub between: Option<(String, String)>,
    pub span: Span,
}

/// The span from node `i` to node `i + 1`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrackSpanSpec {
    pub mode: SpanMode,
    /// Overrides the width the nodes give.
    pub width: Option<Nm>,
    pub span: Span,
}

/// One `track`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrackSpec {
    /// The stating instance's path with the track's name (`vbus`, `ch[0].sw`): identity is the path.
    pub path: Path,
    /// The instance whose frame fixed points and manual vertices are in.
    pub instance: Path,
    /// The net the track says it is on; without one it has that of what it joins.
    pub net: Option<Path>,
    /// Two or more, or a single via on a net that is stated.
    pub nodes: Vec<TrackNode>,
    /// `nodes.len() - 1` spans, in order.
    pub spans: Vec<TrackSpanSpec>,
    /// The stated width; without one it follows from the net's fields.
    pub width: Option<Nm>,
    /// Gives the width on each layer where none is stated.
    pub profile: Option<ImpedanceSpec>,
    pub clearance: Option<Nm>,
    /// The layer of the first span; `Top` unless stated.
    pub layer: TrackLayer,
    /// Taken out of the track's copper, in the frame of the instance.
    pub cut: Option<crate::ZoneShape>,
    pub span: Span,
}

impl TrackSpec {
    /// The pins the track is attached to, in chain order.
    pub fn pins(&self) -> impl Iterator<Item = &Path> {
        self.nodes.iter().filter_map(|n| match &n.pos {
            NodePos::Pad { pin, .. } => Some(pin),
            _ => None,
        })
    }

    /// What says which net the track is on: the net it states, then its pins.
    pub fn on_net(&self) -> impl Iterator<Item = &Path> {
        self.net.iter().chain(self.pins())
    }
}

/// `bundle name [a, b, ..] spacing d`: tracks routed as one group, keeping their order and spacing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BundleSpec {
    pub path: Path,
    /// The member tracks' paths, in the stated order (across the bundle).
    pub members: Vec<Path>,
    /// The gap between neighbouring members' copper.
    pub spacing: Nm,
    /// How much the lengths of a pair may differ; the router's own tolerance where nobody says.
    pub skew: Option<Nm>,
    pub span: Span,
}

/// `route(all)` or `route(net, width:, clearance:)`: the board's router connects the pads of every
/// net (or of the named one) that no track joins yet; nets with a zone are joined by their pour.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AutoRouteSpec {
    /// The net (a leaf net, port or pin of it), absolute; `None` for `all`.
    pub net: Option<Path>,
    pub width: Option<Nm>,
    pub clearance: Option<Nm>,
    /// The copper layers the route runs on. A pad on another layer is left within a millimetre of it.
    /// Without them every layer but the planes.
    pub layers: Option<Vec<crate::ZoneLayer>>,
    /// The kinds of via the route may change layers through; none keeps it on its layer.
    pub vias: Vec<crate::ViaKind>,
    /// Gives the width where none is stated.
    pub profile: Option<ImpedanceSpec>,
    pub span: Span,
}

impl AutoRouteSpec {
    /// A route that states nothing but its net.
    pub fn of(net: Option<Path>, span: Span) -> AutoRouteSpec {
        AutoRouteSpec {
            net,
            width: None,
            clearance: None,
            layers: None,
            vias: vec![crate::ViaKind::Through],
            profile: None,
            span,
        }
    }
}

/// What a width follows from: the impedance of a trace, or of a pair, over the planes of a net.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImpedanceSpec {
    /// Of a single trace, or with a `gap` the differential one of a pair.
    pub milliohms: i64,
    /// Between the copper of the two halves of a pair.
    pub gap: Option<Nm>,
    /// The layers the profile is for; empty for any.
    pub layers: Vec<crate::ZoneLayer>,
    /// The net whose zones are the reference planes.
    pub reference: Path,
}
