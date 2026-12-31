//! Placement by constraint and the board outline as stated in source (`docs/07-layout.typ`, "Three ways to
//! place", "Constraints", "Board, stackup, panel"), as plain data with absolute instance paths. The
//! front end lowers `near`, `align_x`, `dist`, `place` and `board_outline` facts into a [`BoardLayout`]; the board
//! view resolves anchors against footprints and solves.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};

use crate::Path;

/// A point on an instance that a placement constraint holds on to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlaceAnchor {
    /// The instance's own origin (`u1.origin`).
    Origin(Path),
    /// The center of its courtyard (`u1`, `u1.center`).
    Center(Path),
    /// The center of the pad a pin sits on (`u1.vdd`): `part` is the instance that has the footprint.
    Pin { part: Path, pin: Path },
    /// The center of one pad of a pin that has several (`pad_of(u1.vdd, 22)`), by the name of the pad.
    Pad { part: Path, pin: Path, pad: String },
    /// A point beside another one, by an offset in the frame of its instance, with which it turns and moves. From the
    /// origin of a module it is a place in the layout of that module, also of one without a pose.
    Offset { anchor: Box<PlaceAnchor>, by: Point2 },
    /// An item of a track, where its copper runs. Only a [`crate::TrackRelation`] has one: the placer knows no copper.
    Item { of: Path, track: Path, name: String },
}

impl PlaceAnchor {
    /// The instance the anchor lies on.
    pub fn instance(&self) -> &Path {
        match self {
            PlaceAnchor::Origin(p) | PlaceAnchor::Center(p) | PlaceAnchor::Item { of: p, .. } => p,
            PlaceAnchor::Pin { part, .. } | PlaceAnchor::Pad { part, .. } => part,
            PlaceAnchor::Offset { anchor, .. } => anchor.instance(),
        }
    }
}

/// The value a distance asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LengthBound {
    Equal(Nm),
    AtMost(Nm),
    AtLeast(Nm),
}

/// An axis of the board frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaceAxis {
    X,
    Y,
}

impl PlaceAxis {
    #[must_use]
    pub fn other(self) -> PlaceAxis {
        match self {
            PlaceAxis::X => PlaceAxis::Y,
            PlaceAxis::Y => PlaceAxis::X,
        }
    }
}

/// What a relation between placeables measures from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RuleEnd {
    /// An instance with every part in it (itself, if it is a part).
    Parts { of: Path, parts: Vec<Path> },
    /// The pads of pins, each with the part it is on. `of` is the pin or net that stands for them.
    Pins { of: String, pins: Vec<(Path, Path)> },
    /// A point, such as the center of a part.
    Point(PlaceAnchor),
    /// An area, or a curve as an area without an inside.
    Area(ZoneShape),
    /// The copper of a track; as [`PlaceAnchor::Item`] only in a [`crate::TrackRelation`].
    Track(Path),
}

impl RuleEnd {
    /// The parts it has, in order of appearance, each once.
    pub fn parts(&self) -> Vec<&Path> {
        match self {
            RuleEnd::Parts { parts, .. } => parts.iter().collect(),
            RuleEnd::Pins { pins, .. } => {
                let mut seen = std::collections::BTreeSet::new();
                let parts = pins.iter().map(|(part, _)| part);
                parts.filter(|p| seen.insert(*p)).collect()
            }
            RuleEnd::Point(anchor) => vec![anchor.instance()],
            RuleEnd::Area(_) | RuleEnd::Track(_) => Vec::new(),
        }
    }
}

/// An arrangement whose places follow from its step and the position of the first part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arrangement {
    /// The parts divide a circle evenly, counterclockwise from the one on its right.
    Circle,
    /// Row by row downwards, each to the right, as wide as a square of all of them needs.
    Grid,
}

/// One placement constraint. Lengths and axes are in the frame of [`LayoutConstraint::scope`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LayoutRule {
    /// `dist(a, b) <= d` (`dist_x`, `dist_y` with an axis: the signed offset `b - a`).
    Dist {
        a: PlaceAnchor,
        b: PlaceAnchor,
        axis: Option<PlaceAxis>,
        bound: LengthBound,
    },
    /// `align_x(a, b, ..)`: the same x (`X`) or the same y (`Y`).
    Align {
        axis: PlaceAxis,
        anchors: Vec<PlaceAnchor>,
    },
    /// A row or a column: part `k` is `k` steps from part 0 (`row`: +x, `column`: -y).
    Pattern {
        parts: Vec<Path>,
        step: (Nm, Nm),
    },
    /// `near(a, b, max:)`, `apart(a, b, min:)`: the gap between the nearest pads, or to an area.
    Gap {
        a: RuleEnd,
        b: RuleEnd,
        bound: LengthBound,
    },
    /// `clearance(a, b, min:)`: courtyards and pads keep `min`.
    Clearance {
        a: RuleEnd,
        b: RuleEnd,
        min: Nm,
    },
    /// `inside(what, area, margin:)`, `outside(..)`: the courtyards, or the pads of pins.
    Region {
        what: RuleEnd,
        area: ZoneShape,
        margin: Nm,
        outside: bool,
    },
    SameSide {
        a: RuleEnd,
        b: RuleEnd,
    },
    /// `on(a, curve)`, `midpoint(a, of)`: on a chain of points, or at a single one.
    On {
        point: PlaceAnchor,
        curve: Vec<Point2>,
    },
    /// `b` is the mirror image of `a` about the line through two points.
    Symmetric {
        a: PlaceAnchor,
        b: PlaceAnchor,
        about: (Point2, Point2),
    },
    /// Positions along the axis that never descend.
    Order {
        axis: PlaceAxis,
        anchors: Vec<PlaceAnchor>,
        descending: bool,
    },
    /// Equal gaps along the axis between the courtyards, in the order the parts lie in.
    Distribute {
        axis: PlaceAxis,
        parts: Vec<Path>,
    },
    /// `step` is the distance of neighbours; without one any will do.
    Arrange {
        parts: Vec<Path>,
        shape: Arrangement,
        step: Option<Nm>,
    },
    /// `compact(m, max:)`: the convex hull of the courtyards, in square nanometers.
    Hull {
        what: RuleEnd,
        max: i128,
    },
    /// `loop(.., max:)`: the polygon through the pads of the pins (part, pin), in square nanometers.
    Loop {
        pins: Vec<(Path, Path)>,
        max: i128,
    },
}

impl LayoutRule {
    /// The instances the rule may move, in order of appearance.
    pub fn movable(&self) -> Vec<&Path> {
        match self {
            LayoutRule::Dist { a, b, .. } => vec![a.instance(), b.instance()],
            LayoutRule::Align { anchors, .. } => anchors.iter().map(PlaceAnchor::instance).collect(),
            LayoutRule::Pattern { parts, .. }
            | LayoutRule::Distribute { parts, .. }
            | LayoutRule::Arrange { parts, .. } => parts.iter().collect(),
            // Of a net with pins on many parts none comes to `a`.
            LayoutRule::Gap { a, b, .. } | LayoutRule::Clearance { a, b, .. } => {
                let net = matches!(b, RuleEnd::Pins { .. }) && b.parts().len() > 1;
                let mut out = a.parts();
                if !net {
                    out.extend(b.parts());
                }
                out
            }
            LayoutRule::Region { what, .. } | LayoutRule::Hull { what, .. } => what.parts(),
            // No solver chooses a side.
            LayoutRule::SameSide { .. } => Vec::new(),
            LayoutRule::On { point, .. } => vec![point.instance()],
            LayoutRule::Symmetric { a, b, .. } => vec![a.instance(), b.instance()],
            LayoutRule::Order { anchors, .. } => anchors.iter().map(PlaceAnchor::instance).collect(),
            LayoutRule::Loop { pins, .. } => pins.iter().map(|(part, _)| part).collect(),
        }
    }

    /// The instances whose place decides whether the rule holds.
    pub fn involved(&self) -> Vec<&Path> {
        match self {
            LayoutRule::Gap { a, b, .. }
            | LayoutRule::Clearance { a, b, .. }
            | LayoutRule::SameSide { a, b } => {
                let areas = [a, b].into_iter().filter_map(|end| match end {
                    RuleEnd::Area(area) => Some(area.follows()),
                    _ => None,
                });
                [a.parts(), b.parts(), areas.flatten().collect()].concat()
            }
            LayoutRule::Region { what, area, .. } => what.parts().into_iter().chain(area.follows()).collect(),
            _ => self.movable(),
        }
    }
}

/// A placement constraint with the statement that states it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayoutConstraint {
    pub rule: LayoutRule,
    pub span: Span,
    /// The instance whose layout states it and whose frame it is measured in; the root for the board.
    pub scope: Path,
}

/// Rotation, side and lock of an instance placed without coordinates (`place(c1, rot: 90deg, side: bottom)`); the
/// position is the solver's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pose {
    pub rotation: Angle,
    pub bottom: bool,
    pub locked: bool,
    pub span: Span,
}

/// The board outline as stated.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OutlineSpec {
    /// `board_outline(fits(parts, margin:), radius:)`: a rectangle around the solved parts' courtyards.
    Fit {
        /// The parts, or modules with their parts; empty for all.
        parts: Vec<Path>,
        margin: Nm,
        radius: Nm,
    },
    /// A rectangle with rounded corners.
    Rect {
        center: Point2,
        width: Nm,
        height: Nm,
        radius: Nm,
    },
    /// A polygon, counterclockwise or not.
    Polygon(Vec<Point2>),
    /// Any area in one piece, with cutouts.
    Area {
        outer: Vec<Point2>,
        holes: Vec<Vec<Point2>>,
    },
}

/// The copper layer a zone is poured on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ZoneLayer {
    /// The outer copper on the top side.
    Top,
    /// The outer copper on the bottom side.
    Bottom,
    /// The n-th inner copper layer counted from the top, from 1, of the stackup where the copper lies.
    Inner(usize),
    /// A copper layer of the stackup by its name (`on L2`, an inner plane).
    Named(String),
}

/// The area a zone covers before anything is cut away.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ZoneShape {
    /// The whole board.
    Outline,
    /// `rect(w, h) at (x, y)`.
    Rect { center: Point2, width: Nm, height: Nm },
    /// `polygon((x, y), ..)`.
    Polygon(Vec<Point2>),
    /// Any area as closed contours: one inside another is a hole.
    Contours(Vec<Vec<Point2>>),
    /// Where parts lie, of a module those in it: their courtyards, or with a `margin` the rectangle around them. Known
    /// once they have places, so only relations, rooms and zones have one.
    Around { parts: Vec<Path>, margin: Option<Nm> },
}

impl ZoneShape {
    /// The instances whose places decide where the area is.
    pub fn follows(&self) -> &[Path] {
        match self {
            ZoneShape::Around { parts, .. } => parts,
            _ => &[],
        }
    }
}

/// How pads of the zone's own net join it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZoneConnect {
    /// `thermal(spoke: w, gap: g)`: a ring of `gap` around the pad, bridged by four spokes of width `w`.
    Thermal { spoke: Nm, gap: Nm },
    /// `solid`: the zone covers the pad.
    Solid,
}

/// The default clearance of a zone without `clearance`.
pub const ZONE_CLEARANCE: Nm = Nm(300_000);
/// The default relief of a zone without `thermal(..)` or `solid`.
pub const ZONE_THERMAL: ZoneConnect = ZoneConnect::Thermal {
    spoke: Nm(300_000),
    gap: Nm(250_000),
};

/// `zone(gnd, on: bottom)`: a pour as stated (`docs/07-layout.typ`, "Copper is constructed"). The copper is never
/// stored; the board constructs it from this and the copper around it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZoneSpec {
    /// The net (a leaf net, port or pin of it), absolute.
    pub net: Path,
    /// The instance whose frame the shape is in.
    pub instance: Path,
    pub layer: ZoneLayer,
    pub shape: ZoneShape,
    /// Gap to copper of other nets and to the board edge.
    pub clearance: Nm,
    pub connect: ZoneConnect,
    /// Overlapping zones on one layer: the higher priority is poured first and the lower one keeps its
    /// clearance from it (another net) or merges with it (the same net). Equal priorities pour in
    /// statement order.
    pub priority: i64,
    /// `keep islands`: pieces that reach no copper of the net stay.
    pub keep_islands: bool,
    /// Areas on this board that take no copper. The zone reaches up to their edge.
    pub keepouts: Vec<KeepoutSpec>,
    pub span: Span,
}

/// `keepout(area, on: [top], of: copper)`: an area where the solvers put nothing of what it names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeepoutSpec {
    /// The instance whose frame the shape is in.
    pub instance: Path,
    pub shape: ZoneShape,
    pub layers: Vec<ZoneLayer>,
    /// It keeps tracks, vias and zones off its layers.
    pub copper: bool,
    /// It keeps vias off, whatever layers they join: a via is drilled through the board.
    pub vias: bool,
    /// It keeps parts off the sides whose outer copper is among its layers.
    pub parts: bool,
    pub span: Span,
}

/// `break_line(from, to, by: score)`: a line a panel is broken apart along.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BreakLineSpec {
    /// In the frame of the board.
    pub from: Point2,
    pub to: Point2,
    pub by: BreakUse,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BreakUse {
    /// The row of holes across a tab.
    Tab,
    /// A V-score, cut into both faces.
    Score,
}

/// `keepin(area, height: 3mm)`: the most height parts may have in an area, on either side of the board.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeepinSpec {
    /// The instance whose frame the shape is in.
    pub instance: Path,
    pub shape: ZoneShape,
    pub height: Nm,
    pub span: Span,
}

/// `clearance(case, pcb, min: 0.5mm)` between bodies: those of one instance, with all in it, and those of another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BodyGapSpec {
    pub a: Path,
    pub b: Path,
    pub min: Nm,
    /// The instance that is the board.
    pub board: Path,
    pub span: Span,
}
/// `room(psu, area: ..)`: the parts of an instance stay in an area, and all others out of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoomSpec {
    /// The part, or the module whose parts all stay inside.
    pub subject: Path,
    /// The instance whose frame the shape is in.
    pub instance: Path,
    /// Without a stated area the rectangle around the parts of `subject`.
    pub shape: ZoneShape,
    pub span: Span,
}

/// The layers of a side that a shape is drawn on, besides copper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArtworkKind {
    Silk,
    /// An opening of the solder mask.
    Mask,
    Paste,
    Courtyard,
    Fab,
    Assembly,
    Glue,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArtworkLayer {
    Copper(ZoneLayer),
    Side { kind: ArtworkKind, bottom: bool },
}

/// `marking(on: silk(top), shape: ..)` and `copper(net, on: top, shape: ..)`: a shape that is drawn as stated.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArtworkSpec {
    /// The instance whose frame the shape is in.
    pub instance: Path,
    pub layer: ArtworkLayer,
    /// The net of copper; `None` for copper without one (a logo).
    pub net: Option<Path>,
    /// Closed contours: one inside another is a hole.
    pub contours: Vec<Vec<Point2>>,
    pub span: Span,
}

/// Copper that keeps its distance because of the voltage between it (spec section 12.10). Nets by name, pins without one by
/// path.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ApartSpec {
    pub a: BTreeSet<String>,
    /// Without them `a` is kept from everything else.
    pub b: Option<BTreeSet<String>>,
    /// Between copper on one inner layer.
    pub inner: Nm,
    /// On an outer layer the larger one of the two pieces counts: of tracks and areas under the solder mask,
    pub covered: Nm,
    /// of other copper,
    pub bare: Nm,
    /// and of pads.
    pub lead: Nm,
    /// Along the surface, around slots at least `groove` wide.
    pub creepage: Nm,
    pub groove: Nm,
    /// `a` keeps it from the outer edge of the board, too, and from holes without copper.
    pub edge: bool,
    pub holes: bool,
    /// Asks for the places where only laminate is between the two.
    pub solid: bool,
}
/// Everything layout statements state beyond fixed placements (those stay in `Placed`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardLayout {
    /// In elaboration order.
    pub constraints: Vec<LayoutConstraint>,
    /// The hard bounds that purposes imply, each with the index of its purpose. They pull a part no statement places;
    /// none makes room for them.
    pub implied: Vec<(LayoutConstraint, usize)>,
    /// Instances placed without coordinates, by path.
    pub poses: BTreeMap<Path, Pose>,
    /// The `board_outline` of the root, with its span.
    pub outline: Option<(OutlineSpec, Span)>,
    /// `track` facts, in elaboration order. Those that an edit does not reach are shared with the design before it.
    pub tracks: Vec<Arc<crate::TrackSpec>>,
    /// Tracks that run together, in elaboration order.
    pub bundles: Vec<crate::BundleSpec>,
    /// `tune` facts, in elaboration order.
    pub tunes: Vec<crate::TuneSpec>,
    /// `teardrops`, `via_fence` and `stitching` facts, in elaboration order.
    pub generated: Vec<crate::GeneratedSpec>,
    /// Relations about tracks and their items, in elaboration order.
    pub track_relations: Vec<crate::TrackRelation>,
    /// `zone` facts of the root, in elaboration order.
    pub zones: Vec<ZoneSpec>,
    /// `route` facts of the root, in elaboration order.
    pub autoroutes: Vec<crate::AutoRouteSpec>,
    /// `marking`, `line` and `copper` facts, in elaboration order.
    pub artwork: Vec<ArtworkSpec>,
    pub keepouts: Vec<KeepoutSpec>,
    pub rooms: Vec<RoomSpec>,
    pub keepins: Vec<KeepinSpec>,
    pub body_gaps: Vec<BodyGapSpec>,
    /// `break_line` facts of the board, in elaboration order.
    pub break_lines: Vec<BreakLineSpec>,
    /// What the voltages between the nets ask for, in the order of the rules in `std::layout::spacing`.
    pub apart: Vec<ApartSpec>,
}

impl BoardLayout {
    pub fn is_empty(&self) -> bool {
        self.constraints.is_empty()
            && self.implied.is_empty()
            && self.poses.is_empty()
            && self.outline.is_none()
            && self.tracks.is_empty()
            && self.bundles.is_empty()
            && self.tunes.is_empty()
            && self.generated.is_empty()
            && self.track_relations.is_empty()
            && self.zones.is_empty()
            && self.autoroutes.is_empty()
            && self.artwork.is_empty()
            && self.keepouts.is_empty()
            && self.rooms.is_empty()
            && self.keepins.is_empty()
            && self.body_gaps.is_empty()
            && self.break_lines.is_empty()
            && self.apart.is_empty()
    }
}
