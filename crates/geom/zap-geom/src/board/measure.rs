//! What the design rules ask of a finished board: places where copper, holes, solder mask or silkscreen come closer or
//! get smaller than a limit. Who asks brings the limits and says what a place means; who answers ([`Measured`],
//! `zap_rules::drc`) knows the geometry. The rules are written in Zap and reach the board through this.

use zap_base::diag::Span;
use zap_base::num::Nm;
use zap_model::Path;

use super::copper::CopperSource;
use crate::poly::{Rect, Shape};

/// What a piece of copper, a hole or a drawing belongs to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    /// Pad `number` of the part at `part`.
    Pad { part: Path, number: String },
    /// A track or area of [`crate::board::Board::copper`], by index.
    Copper { index: usize, track: bool },
    /// A via of [`crate::board::Board::vias`], by index.
    Via { index: usize },
    /// A region of [`crate::board::Board::regions`], by index.
    Region { index: usize },
    /// A bend of [`crate::board::Board::regions`], by index.
    Bend { index: usize },
    /// The silkscreen or the courtyard of a part.
    Part { part: Path },
    /// A drawing of [`zap_model::BoardLayout::markings`], by index.
    Marking { index: usize },
    /// A layout statement itself, not what it made.
    Statement(CopperSource),
    /// A statement of [`zap_model::BoardLayout::bundles`], by index.
    Bundle { index: usize },
    /// The bodies of an instance beside the board, such as an enclosure.
    Body { path: Path },
    /// The board itself.
    Board,
    /// A statement of [`zap_model::BoardLayout::keepins`], by index.
    Keepin { index: usize },
    /// A statement of [`zap_model::BoardLayout::body_gaps`], by index.
    BodyGap { index: usize },
}

impl Owner {
    /// The instance path a finding about this belongs to.
    pub fn part(&self) -> Option<&Path> {
        match self {
            Owner::Pad { part, .. } | Owner::Part { part } | Owner::Body { path: part } => Some(part),
            _ => None,
        }
    }

    pub fn describe(&self, net: Option<&str>) -> String {
        let net = net.map_or_else(|| "no net".to_owned(), |n| format!("net `{n}`"));
        match self {
            Owner::Pad { part, number } => format!("pad {number} of `{part}` ({net})"),
            Owner::Copper { track: true, .. } => format!("a track ({net})"),
            Owner::Copper { track: false, .. } => format!("an area ({net})"),
            Owner::Via { .. } => format!("a via ({net})"),
            Owner::Part { part } | Owner::Body { path: part } => format!("`{part}`"),
            Owner::Board => "the board".to_owned(),
            Owner::Marking { .. } => "a marking".to_owned(),
            Owner::Region { .. } => "a region".to_owned(),
            Owner::Bend { .. } => "a bend".to_owned(),
            Owner::Statement(_) | Owner::Bundle { .. } | Owner::Keepin { .. } | Owner::BodyGap { .. } => {
                "a statement".to_owned()
            }
        }
    }
}

/// A question about a board, with its limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// Copper of two nets on one layer closer than this, or overlapping.
    CopperGaps { below: Nm },
    /// Tracks narrower than this, and areas with a neck or a strip narrower than it.
    NarrowCopper { below: Nm },
    /// Holes smaller than this.
    SmallHoles { pad: Nm, via: Nm },
    /// Plated pads and vias with a thinner copper ring than this; not the vias of the next two.
    ThinRings { pad: Nm, via: Nm },
    /// Vias whose drill is not smaller than their pad.
    RinglessVias,
    /// Other vias that join fewer than two copper layers.
    OneLayerVias,
    /// Holes closer than this; `vias` between two vias of one net.
    HoleGaps { below: Nm, vias: Nm },
    /// Copper closer than this to the edge of the board; not what [`Measure::OutsideBoard`] names.
    EdgeGaps { below: Nm },
    /// Copper of any net closer than this to the holes without copper of a part, one spot for each piece of copper and
    /// part, the copper first, with how many of the holes as `count`.
    HoleCopper { below: Nm },
    /// Zones poured closer to such holes than they state, but not closer than `beyond`, which [`Measure::HoleCopper`]
    /// answers: a panel puts holes beside boards that are poured already.
    PourGaps { beyond: Nm },
    /// Parts, and copper of statements, that lie outside the board or reach over its edge (`overlap`), one spot for
    /// each, the parts first. `count` is how many parts lie on the board.
    OutsideBoard,
    /// Solder mask between openings of two nets narrower than this.
    MaskGaps { below: Nm },
    /// Silkscreen narrower than this, one spot for each part or marking.
    ThinSilk { below: Nm },
    /// Gaps narrower than this that close: within one shape, or between shapes of one net or one drawing. Of copper only
    /// those that divide it, or are long; of silkscreen one spot for each part or marking, with how many as `count`.
    Slits { of: Slits, below: Nm },
    /// Silkscreen closer than this to a mask opening, one spot for each part or marking, which comes first.
    SilkOnMask { below: Nm },
    /// Courtyards on one side that overlap.
    CourtyardOverlaps,
    /// Nets whose pins the copper does not join.
    OpenNets,
    /// Pieces of areas that hang together with no pad.
    Islands,
    /// Track ends and vias that connect to nothing of their net.
    LooseEnds,
    /// Zones of which no copper is left.
    EmptyZones,
    /// Bodies that overlap in some fold state: two parts, or a part or the board and what stands beside the board.
    BodyCollisions,
    /// Stated clearances between bodies that are not kept: the two bodies, then the statement.
    BodyGaps,
    /// Parts higher than a `keepin` allows: the part, then the statement.
    TallParts,
    /// What breaks a rule of the stackup.
    Stack(StackRule),
    /// Values that statements state below a limit.
    Stated { width: Nm, clearance: Nm, drill: Nm },
    /// Copper that does not keep what the voltages ask for ([`crate::board::distances`]).
    TooClose,
    /// What an assembler asks of the parts and the board.
    Assembly(AssemblyMeasure),
}

/// What [`Measure::Slits`] looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slits {
    Copper,
    Mask,
    Silk,
}

/// Which way two pieces of [`Measure::TooClose`] are too near to each other, by the names in `std::check`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NearKind {
    /// Through air, or between the laminate of an inner layer.
    Clearance,
    /// Along the surface.
    Creepage,
    /// Copper and the edge of the board or a hole.
    Border,
    /// Only the laminate is between them.
    Solid,
}

impl NearKind {
    pub const fn name(self) -> &'static str {
        match self {
            NearKind::Clearance => "clearance",
            NearKind::Creepage => "creepage",
            NearKind::Border => "border",
            NearKind::Solid => "solid",
        }
    }
}

/// A question about putting the parts on a board and soldering them. Shares are in thousandths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssemblyMeasure {
    /// Parts whose leads, or whose balls, sit closer than this from centre to centre.
    FinePitch { leads: Nm, balls: Nm },
    /// Parts with two lands whose body is shorter than this.
    SmallChips { below: Nm },
    /// Two parts on one side, one of the first classes and one of the second, closer than this by body and lands.
    PartGaps {
        of: PackageClasses,
        to: PackageClasses,
        below: Nm,
    },
    /// Parts closer than this to the outer edge of the board; not those that reach over it.
    PartsAtEdge { below: Nm },
    /// Copper closer than this to the outer edge.
    CopperAtEdge { below: Nm },
    /// All parts on one side in one spot.
    PartsOn { bottom: bool },
    /// The fiducials on one side; `size` is how far the centre is from the outer edge.
    Fiducials { bottom: bool },
    /// Parts with lands whose paste a stencil of this thickness keeps, the worst land first; `size` is the thickest
    /// stencil that gives it, `count` how many lands there are.
    ThinApertures { stencil: Nm, ratio: u32 },
    /// Parts with two lands and a body no longer than this, one land joined to copper around this share of its edge or
    /// more and the other around less than half of that. The first comes first.
    UnlikeLands { up_to: Nm, solid: u32 },
    /// Parts with plated holes joined around this share of their edge or more to an area as large as a square of
    /// `plane`; an item for each hole.
    SolidHoles { plane: Nm, solid: u32 },
    /// Open vias that take solder from the land of a part and that [`StackRule::ViaInPad`] does not name: the hole cuts
    /// into the edge of a narrow land, or is wider than `drill` in a wide one. The land comes first.
    OpenVias { drill: Nm },
}

/// What a package is for the distance to the parts around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PackageClass {
    Chip0201,
    Chip0402,
    Chip0603,
    Chip0805,
    Chip1206,
    Sot,
    Sop,
    Qfp,
    Qfn,
    Bga,
}

impl PackageClass {
    /// By their names in `std::fab`.
    pub const NAMES: [(&'static str, PackageClass); 10] = [
        ("chip_0201", PackageClass::Chip0201),
        ("chip_0402", PackageClass::Chip0402),
        ("chip_0603", PackageClass::Chip0603),
        ("chip_0805", PackageClass::Chip0805),
        ("chip_1206", PackageClass::Chip1206),
        ("sot", PackageClass::Sot),
        ("sop", PackageClass::Sop),
        ("qfp", PackageClass::Qfp),
        ("qfn", PackageClass::Qfn),
        ("bga", PackageClass::Bga),
    ];
}

/// A set of [`PackageClass`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackageClasses(u16);

impl PackageClasses {
    pub fn contains(self, class: PackageClass) -> bool {
        self.0 & (1 << class as u16) != 0
    }
}

impl FromIterator<PackageClass> for PackageClasses {
    fn from_iter<I: IntoIterator<Item = PackageClass>>(classes: I) -> PackageClasses {
        PackageClasses(classes.into_iter().fold(0, |all, c| all | 1 << c as u16))
    }
}

/// The board as a whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    /// Of the box around the outline.
    pub width: Nm,
    pub height: Nm,
    /// Of the first region.
    pub thickness: Nm,
    pub copper_layers: usize,
    /// The lines a panel is broken apart along.
    pub break_lines: usize,
    /// Those of them that are V-scores.
    pub scores: usize,
}

/// A rule about the stackups of a board and the process that makes them (`crate::stack`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StackRule {
    ViaKind,
    ViaSpan,
    ViaDrill,
    ViaRing,
    ViaAspect,
    ViaInPad,
    ViaBackdrill,
    ViaStacking,
    ViaSpacing,
    LayerRegion,
    BendRadius,
    BendKeepout,
    Stackup,
    Stiffener,
}

impl StackRule {
    /// By their names in `std::check`.
    pub const NAMES: [(&'static str, StackRule); 14] = [
        ("via_kind", StackRule::ViaKind),
        ("via_span", StackRule::ViaSpan),
        ("via_drill", StackRule::ViaDrill),
        ("via_ring", StackRule::ViaRing),
        ("via_aspect", StackRule::ViaAspect),
        ("via_in_pad", StackRule::ViaInPad),
        ("via_backdrill", StackRule::ViaBackdrill),
        ("via_stacking", StackRule::ViaStacking),
        ("via_spacing", StackRule::ViaSpacing),
        ("layer_region", StackRule::LayerRegion),
        ("bend_radius", StackRule::BendRadius),
        ("bend_keepout", StackRule::BendKeepout),
        ("stackup", StackRule::Stackup),
        ("stiffener", StackRule::Stiffener),
    ];
}
/// What a statement states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatedKind {
    TrackWidth,
    Clearance,
    BundleSpacing,
    ZoneClearance,
    Drill,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub owner: Owner,
    pub net: Option<String>,
    /// The statement that made it; none for a pad and for what a tool made by itself.
    pub source: Option<CopperSource>,
}

/// An answer to a [`Measure`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    /// What is involved. For [`Measure::OpenNets`] the pads of the net, those of the smaller pieces first.
    pub items: Vec<Item>,
    pub at: Option<Rect>,
    /// The stackup index of the layer.
    pub layer: Option<usize>,
    /// The gap, width, hole or ring there is.
    pub size: Nm,
    /// The limit that it does not keep.
    pub limit: Nm,
    /// Whether `size` was measured; of a neck of an area only the limit is known.
    pub measured: bool,
    /// Two things that overlap rather than come close; something that lies on the board in part.
    pub overlap: bool,
    /// How many lines of silkscreen; into how many pieces an open net falls; how many parts lie on the board.
    pub count: usize,
    /// For [`Measure::Stated`]: what, of which net or statement, and where in the text of the day.
    pub stated: Option<(StatedKind, Path, Span)>,
    /// For [`Measure::Stack`]. For [`Measure::CourtyardOverlaps`] a free place, and as `limit` the part it is free for.
    pub said: Option<Said>,
    /// Of bodies: the fold states in which it is so; none on a board that does not bend.
    pub states: Vec<String>,
    /// For [`Measure::TooClose`]: the need by position in [`zap_model::BoardLayout::apart`], and how it is not kept.
    pub apart: Option<(usize, NearKind)>,
}

impl Spot {
    /// A place on the board where no limit was broken by itself.
    pub fn nowhere(at: Option<Rect>) -> Spot {
        Spot {
            items: Vec::new(),
            at,
            layer: None,
            size: Nm::ZERO,
            limit: Nm::ZERO,
            measured: false,
            overlap: false,
            count: 1,
            stated: None,
            said: None,
            states: Vec::new(),
            apart: None,
        }
    }
}
/// What is wrong, in English, as `crate::stack` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub detail: String,
    /// Whose limit it is and where it was read.
    pub limit: Option<String>,
}
/// A piece of copper with its area on the board.
#[derive(Clone, Debug)]
pub struct Piece {
    pub item: Item,
    /// Of a pair of pieces, the layer they share.
    pub layer: usize,
    pub shape: Shape,
}

/// A board that answers. Equal boards give equal answers in the same order.
pub trait Measured {
    fn spots(&self, measure: Measure) -> Vec<Spot>;
    fn extent(&self) -> Extent;
    /// The pieces of copper on one layer that are closer than `within`, of one net and of two.
    fn close_pieces(&self, within: Nm) -> Vec<(Piece, Piece)>;
}
