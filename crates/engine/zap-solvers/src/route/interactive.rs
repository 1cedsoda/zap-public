//! Routing by hand (`docs/21-pro.typ`, "Interactive routing"): what a drag of the pointer does to a line
//! being drawn and to the copper around it. The modes are [`Mode`]; bundles and pairs run as one
//! ([`Bundle`]); [`World::commit`] smooths what a drag changed.
//!
//! The engine is a function: [`World::drag`] takes the board at the start of the drag and the pointer, and
//! returns an [`Outcome`], plain data that the caller shows and, on release, writes to the source. Nothing
//! is carried from one pointer position to the next, so neighbours spring back exactly when the pointer
//! returns, and the same input always gives the same answer.
//!
//! Geometry is integer. New lines run in the eight directions and every accepted line is checked against
//! the true distance to all copper (compared squared, in `i128`); octagons only guide the search. Arcs are
//! kept as arcs while they lie outside the changed stretch and count as chords that err on the safe side
//! by at most a micrometre.
//!
//! Distances come from the caller through [`Rules`]. Copper poured from a zone is not an obstacle: leave it
//! out of [`Parts`], it is poured again around the result.

mod board;
mod bundle;
mod contour;
mod drive;
mod exact;
mod gloss;
mod path;
mod shove;
pub mod tune;
mod view;
mod walk;
mod world;

pub use board::{BoardNets, from_board, via_offers};
pub use world::{Parts, World};

use zap_base::num::{Nm, Point2};

#[cfg(test)]
mod tests;

/// A net as a number the caller chooses; copper of `None` keeps away from everything.
pub type Net = Option<u32>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Track,
    Via,
    Pad,
    /// Constructed copper that is no track (a shape, a logo).
    Area,
    /// An area that takes no copper.
    Keepout,
    /// An area that takes no vias; everything else goes through it. No rule is asked about it.
    NoVias,
    /// The board outline and cutouts: nothing is pushed across it.
    Edge,
    /// A hole without copper.
    Hole,
}

/// One piece of copper, as the rules see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Copper {
    pub kind: Kind,
    pub net: Net,
    /// The caller's key of the track, via or solid.
    pub key: u64,
    /// The box around the piece, for rules that hold in a region. A long line is asked about in pieces,
    /// so a rule goes by where the two boxes meet, not by how far one of them reaches.
    pub min: Point2,
    pub max: Point2,
}

/// The rule engine's side of the router: the one place distances come from (net classes, pair gaps, regions).
pub trait Rules {
    /// The gap between two pieces of copper of different nets on `layer`. The first is the one being drawn
    /// or pushed.
    fn clearance(&self, a: &Copper, b: &Copper, layer: usize) -> Nm;

    /// No answer of [`Rules::clearance`] or [`Rules::hole_to_hole`] is larger; how far the router looks.
    fn max_clearance(&self) -> Nm;

    /// The gap between the walls of the holes of `a` and `b`, on any nets, the same one included.
    fn hole_to_hole(&self, _a: &Copper, _b: &Copper) -> Nm {
        Nm::ZERO
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Arc {
    pub center: Point2,
    pub clockwise: bool,
}

/// A point of a line; with `arc`, the way to the next point is that arc instead of a straight line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Vertex {
    pub at: Point2,
    pub arc: Option<Arc>,
}

impl From<Point2> for Vertex {
    fn from(at: Point2) -> Vertex {
        Vertex { at, arc: None }
    }
}

/// A run of a track on one layer with one width between two points that stay where they are: pads,
/// junctions, vias, nodes held by a relation. The caller cuts tracks at such nodes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The caller's key; several lines may share it (the runs of one track).
    pub key: u64,
    pub net: Net,
    pub layer: usize,
    pub width: Nm,
    pub path: Vec<Vertex>,
    /// Never pushed.
    pub fixed: bool,
}

/// Which line of a [`World`]: the caller's key and the number among the lines with it, in the order they
/// were given and, where a line was cut at a junction, along it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineId {
    pub key: u64,
    pub part: u32,
}

/// A via's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViaId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Via {
    /// The caller's key, unique among the vias.
    pub key: u64,
    pub net: Net,
    pub at: Point2,
    pub diameter: Nm,
    pub drill: Nm,
    /// The copper layers it joins, with all between them.
    pub from: usize,
    pub to: usize,
    pub fixed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolidShape {
    /// A straight stroke with round ends; a disc when `a == b`.
    Segment { a: Point2, b: Point2, width: Nm },
    /// A filled simple polygon.
    Polygon(Vec<Point2>),
}

/// A drilled hole or slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hole {
    pub a: Point2,
    pub b: Point2,
    pub width: Nm,
}

/// Something that never moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solid {
    pub key: u64,
    pub kind: Kind,
    pub net: Net,
    pub layers: Vec<usize>,
    pub shape: SolidShape,
    pub hole: Option<Hole>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Go around everything.
    #[default]
    Walkaround,
    /// Push lines and vias aside; what cannot be pushed is gone around.
    Shove,
    /// Follow the contour of the copper next to the pointer at the least distance.
    Hug,
    /// Ignore other copper and report what is hit.
    Highlight,
}

/// Which leg of a bend comes first when both ways are equally good.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Posture {
    #[default]
    Diagonal,
    Straight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub mode: Mode,
    pub posture: Posture,
    /// How much longer a pushed line may get by one push: a ceiling. A push looks no farther than a few
    /// millimetres beyond the end of what is in the way.
    pub max_detour: Nm,
    /// How many neighbours a push may pass through: the third line of a pushed bus is at depth 3.
    pub max_depth: u32,
    /// How many lines and vias one drag may push.
    pub max_pushed: usize,
    /// How far from the pointer [`Mode::Hug`] looks for a contour.
    pub reach: Nm,
    /// How many points the searches of one drag may expand: the bound on its time, counted and not
    /// measured, so that the answer does not depend on the machine. A push that runs out falls back; the
    /// line that goes around everything has a smaller allowance of its own.
    pub effort: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            mode: Mode::default(),
            posture: Posture::default(),
            max_detour: Nm(10_000_000),
            max_depth: 32,
            max_pushed: 64,
            reach: Nm(2_000_000),
            effort: 5_000,
        }
    }
}

/// The via a new line ends with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViaSpec {
    pub key: u64,
    pub diameter: Nm,
    pub drill: Nm,
    pub from: usize,
    pub to: usize,
}

/// A line being drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub key: u64,
    pub net: Net,
    pub layer: usize,
    pub width: Nm,
    pub from: Point2,
    pub via: Option<ViaSpec>,
}

/// One line of a [`Bundle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub key: u64,
    pub net: Net,
    pub width: Nm,
    pub from: Point2,
    /// Where the line ends; without it the bundle ends at the pointer, still coupled.
    pub to: Option<Point2>,
}

/// Lines drawn together at fixed gaps: a bus, or a differential pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub layer: usize,
    /// In the order they lie next to each other.
    pub members: Vec<Member>,
    /// The gap between each member and the next; the last one repeats when there are too few.
    pub gaps: Vec<Nm>,
    /// The longest stretch at each end a member may run out of its place in the bundle.
    pub max_uncoupled: Option<Nm>,
}

/// What the pointer drags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Route(Head),
    Bundle(Bundle),
    /// Corner `vertex` of a line.
    Corner {
        line: LineId,
        vertex: usize,
    },
    /// The straight piece of a line from corner `vertex` to the next, kept parallel where that is possible.
    Segment {
        line: LineId,
        vertex: usize,
    },
    Via(ViaId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// The new copper ends at the pointer.
    Reached,
    /// The pointer is on ground the copper may not take, or behind something it cannot pass: it ends as
    /// near as it gets.
    Short,
    /// Nothing legal was found; the outcome changes nothing.
    Blocked,
}

/// Two pieces of copper that are too close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The index in [`Outcome::heads`], or `None` for the new or dragged via and dragged lines.
    pub head: Option<usize>,
    pub with: Copper,
    pub layer: usize,
    /// The gap the rules ask for.
    pub need: Nm,
}

/// What a drag would change. Lines and vias that are not named stay as they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub status: Status,
    /// The new lines: one for a route, one per member of a bundle, none for the drag of a line or via.
    pub heads: Vec<Line>,
    pub via: Option<Via>,
    pub lines: Vec<(LineId, Vec<Vertex>)>,
    pub moved_vias: Vec<(ViaId, Point2)>,
    /// Only in [`Mode::Highlight`]; every other mode returns copper without conflicts of its own making.
    pub conflicts: Vec<Conflict>,
    /// In [`Mode::Shove`]: no push worked, the line goes around everything instead.
    pub fell_back: bool,
    /// Per member of a bundle, how far it runs out of its place, both ends together.
    pub uncoupled: Vec<Nm>,
    /// The line follows a contour or its bundle, or somebody put it where it is: smoothing keeps its course. Without a
    /// new line this is about the lines that moved.
    pub keep_course: bool,
}

impl Outcome {
    fn new(status: Status) -> Outcome {
        Outcome {
            status,
            heads: Vec::new(),
            via: None,
            lines: Vec::new(),
            moved_vias: Vec::new(),
            conflicts: Vec::new(),
            fell_back: false,
            uncoupled: Vec::new(),
            keep_course: false,
        }
    }
}
