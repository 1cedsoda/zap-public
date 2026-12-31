//! The fabrication model: every layer, hole and part of one board as flat, placed data in board
//! coordinates (nanometers, +y up). [`crate::gerber::collect`] builds it from a design and a board; the writers
//! ([`crate::gerber::rs274x`], [`crate::gerber::drill`], [`crate::gerber::job`], [`crate::gerber::pnp`], [`crate::gerber::bom`]) only read it. New
//! kinds of copper (tracks, zones, vias) enter as more objects of the same kinds, never as new writers.

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::layers::Side;

/// Where a copper layer sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CopperSide {
    Top,
    Inner,
    Bottom,
}

/// What a layer file images (the Gerber X2 `.FileFunction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayerFunction {
    /// Copper layer `position` (1 is the top) of `count`.
    Copper {
        position: usize,
        count: usize,
    },
    Soldermask(Side),
    Paste(Side),
    Legend(Side),
    /// The board outline and cutouts.
    Profile,
    /// The V-scores of a panel.
    Score,
}

impl LayerFunction {
    /// The value of `%TF.FileFunction`: `Copper,L1,Top`, `Soldermask,Bot`, `Profile,NP`.
    pub fn file_function(&self) -> String {
        match self {
            LayerFunction::Copper { position, count } => {
                let side = match copper_side(*position, *count) {
                    CopperSide::Top => "Top",
                    CopperSide::Inner => "Inr",
                    CopperSide::Bottom => "Bot",
                };
                format!("Copper,L{position},{side}")
            }
            LayerFunction::Soldermask(side) => format!("Soldermask,{}", side_code(*side)),
            LayerFunction::Paste(side) => format!("Paste,{}", side_code(*side)),
            LayerFunction::Legend(side) => format!("Legend,{}", side_code(*side)),
            LayerFunction::Profile => "Profile,NP".to_owned(),
            LayerFunction::Score => "Vcut".to_owned(),
        }
    }

    /// The value of `%TF.FilePolarity`: a solder mask file images the openings, so it is negative.
    pub fn polarity(&self) -> &'static str {
        match self {
            LayerFunction::Soldermask(_) => "Negative",
            _ => "Positive",
        }
    }

    /// The file name part in KiCad's convention, which fabricators recognise (`F_Cu`, `In1_Cu`, `B_Mask`,
    /// `Edge_Cuts`).
    pub fn file_suffix(&self) -> String {
        let f = |side: Side| if side.is_bottom() { "B" } else { "F" };
        match self {
            LayerFunction::Copper { position, count } => match copper_side(*position, *count) {
                CopperSide::Top => "F_Cu".to_owned(),
                CopperSide::Bottom => "B_Cu".to_owned(),
                CopperSide::Inner => format!("In{}_Cu", position - 1),
            },
            LayerFunction::Soldermask(side) => format!("{}_Mask", f(*side)),
            LayerFunction::Paste(side) => format!("{}_Paste", f(*side)),
            LayerFunction::Legend(side) => format!("{}_Silkscreen", f(*side)),
            LayerFunction::Profile => "Edge_Cuts".to_owned(),
            LayerFunction::Score => "V_Cuts".to_owned(),
        }
    }
}

/// The side of copper layer `position` (1-based) of `count`.
pub fn copper_side(position: usize, count: usize) -> CopperSide {
    if position <= 1 {
        CopperSide::Top
    } else if position >= count {
        CopperSide::Bottom
    } else {
        CopperSide::Inner
    }
}

fn side_code(side: Side) -> &'static str {
    if side.is_bottom() { "Bot" } else { "Top" }
}

/// What an object is for (the Gerber X2 `.AperFunction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AperFunction {
    /// A surface mount pad defined by its copper.
    SmdPad,
    /// A mark for the camera of a machine: a part of the copper, but nothing that is placed.
    Fiducial,
    /// A pad of a plated through hole of a component.
    ComponentPad,
    ViaPad,
    /// Tracks and copper areas that carry a net.
    Conductor,
    /// Copper that carries no current (logos, thieving).
    NonConductor,
    /// The board outline.
    Profile,
    /// A V-score, or the words at it.
    Score,
}

impl AperFunction {
    pub fn attribute(&self) -> &'static str {
        match self {
            AperFunction::SmdPad => "SMDPad,CuDef",
            AperFunction::Fiducial => "FiducialPad,Global",
            AperFunction::ComponentPad => "ComponentPad",
            AperFunction::ViaPad => "ViaPad",
            AperFunction::Conductor => "Conductor",
            AperFunction::NonConductor => "NonConductor",
            AperFunction::Profile => "Profile",
            AperFunction::Score => "Other,V-CUT",
        }
    }
}

/// A pad pin: the component reference, the pad number and the pin it carries.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PinRef {
    pub reference: String,
    pub pad: String,
    /// The pin's path inside its part (`anode`, `pin[Vbus]`); `None` for an unconnected pad.
    pub pin: Option<String>,
}

/// The Gerber X2 object attributes of one object.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectAttrs {
    /// `.N`: the net; `Some("")` marks a pad that belongs to no net (written `N/C`).
    pub net: Option<String>,
    /// `.P`
    pub pin: Option<PinRef>,
    /// `.C`: the component reference.
    pub component: Option<String>,
}

impl ObjectAttrs {
    pub fn is_empty(&self) -> bool {
        self.net.is_none() && self.pin.is_none() && self.component.is_none()
    }
}

/// A pad or via shape in its own frame; [`Flash::rotation`] turns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PadShape {
    Circle {
        diameter: Nm,
    },
    Rect {
        w: Nm,
        h: Nm,
    },
    /// A stadium; a circle when both sides are equal.
    Obround {
        w: Nm,
        h: Nm,
    },
    /// A rectangle with corners of radius `r`.
    RoundRect {
        w: Nm,
        h: Nm,
        r: Nm,
    },
}

/// A shape put at a point (Gerber `D03`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flash {
    pub at: Point2,
    pub shape: PadShape,
    /// Counterclockwise; shapes are symmetric, so a mirrored part only changes the angle.
    pub rotation: Angle,
    pub function: Option<AperFunction>,
    pub attrs: ObjectAttrs,
}

/// A line of round width through `points` (Gerber `D01` with a circular aperture).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub points: Vec<Point2>,
    pub closed: bool,
    pub width: Nm,
    pub function: Option<AperFunction>,
    pub attrs: ObjectAttrs,
}

/// A filled area with holes (Gerber `G36`/`G37`), as `zap_geom::poly` constructs copper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub outer: Vec<Point2>,
    pub holes: Vec<Vec<Point2>>,
    pub function: Option<AperFunction>,
    pub attrs: ObjectAttrs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Object {
    Flash(Flash),
    Stroke(Stroke),
    Region(Region),
}

/// One Gerber file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabLayer {
    /// The stackup layer's name (`L1`, `mask_top`); `profile` for the outline.
    pub name: String,
    pub function: LayerFunction,
    pub objects: Vec<Object>,
}

/// What a hole is for (the drill file's `.AperFunction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DrillFunction {
    ComponentDrill,
    ViaDrill,
    MechanicalDrill,
    /// The second drill of a via, which takes the end of its barrel away.
    BackDrill,
}

impl DrillFunction {
    pub fn attribute(&self) -> &'static str {
        match self {
            DrillFunction::ComponentDrill => "ComponentDrill",
            DrillFunction::ViaDrill => "ViaDrill",
            DrillFunction::MechanicalDrill => "MechanicalDrill",
            DrillFunction::BackDrill => "BackDrill",
        }
    }
}

/// A drilled hole, or a routed slot from `at` to `end`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hole {
    pub at: Point2,
    pub end: Option<Point2>,
    pub diameter: Nm,
    pub function: DrillFunction,
    /// How a via is closed, as its IPC-4761 type (`VII` is filled and capped); `None` where nothing is stated beyond the
    /// solder mask over it.
    pub protection: Option<&'static str>,
    pub attrs: ObjectAttrs,
}

/// How the holes of a file are made; each is a step of its own at the fab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DrillProcess {
    #[default]
    Mechanical,
    /// Microvias.
    Laser,
    /// Second drills, from the outer layer `from` or `to` to the layer that stays joined.
    Back,
}

/// The holes of one drill file: plated or not, between two copper layers (1-based positions).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrillSet {
    pub plated: bool,
    pub process: DrillProcess,
    pub from: usize,
    pub to: usize,
    pub copper_count: usize,
    pub holes: Vec<Hole>,
}

impl DrillSet {
    /// Through the whole board.
    pub fn is_through(&self) -> bool {
        self.from == 1 && self.to == self.copper_count
    }

    /// The value of `TF.FileFunction`: `Plated,1,2,PTH`, `NonPlated,1,2,NPTH`, `Plated,1,2,Blind`.
    pub fn file_function(&self) -> String {
        let plating = if self.plated { "Plated" } else { "NonPlated" };
        format!("{plating},{},{},{}", self.from, self.to, self.class())
    }

    /// Which part of the board the holes go through, as X2 names it.
    pub fn class(&self) -> &'static str {
        if self.is_through() || !(self.plated || self.process == DrillProcess::Back) {
            if self.plated { "PTH" } else { "NPTH" }
        } else if self.from == 1 || self.to == self.copper_count {
            "Blind"
        } else {
            "Buried"
        }
    }

    /// The file name part: `PTH`, `NPTH`, `PTH-1-2` for a layer pair, `Laser-1-2`, `Backdrill-3-6`.
    pub fn file_suffix(&self) -> String {
        let class = match self.process {
            DrillProcess::Mechanical if self.plated => "PTH",
            DrillProcess::Mechanical => "NPTH",
            DrillProcess::Laser => "Laser",
            DrillProcess::Back => "Backdrill",
        };
        if self.is_through() {
            class.to_owned()
        } else {
            format!("{class}-{}-{}", self.from, self.to)
        }
    }
}

/// A placed part, as the assembly line and the BOM see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedPart {
    /// The reference designator (`R5`), or the instance path when the export has no designators.
    pub reference: String,
    /// The instance path (`bar.r[0]`): the part's identity.
    pub path: String,
    /// The component (`Resistor`).
    pub part: String,
    pub value: String,
    /// The `package` parameter as written (`Chip(size: I0402)`), empty without one.
    pub package: String,
    /// The generated footprint's name (`R_0402_..`).
    pub footprint: String,
    /// The part origin in board coordinates.
    pub position: Point2,
    /// Counterclockwise seen from the top, applied after the part was turned over about its y axis on the bottom. Files
    /// count from another zero there: [`PlacedPart::ipc_rotation`].
    pub rotation: Angle,
    pub side: Side,
    /// The part's own CPL rotation offset in degrees (`cpl_rotation: Int`): how far the assembler's
    /// library footprint of this part is turned against ours. Replaces the family's entry of
    /// [`crate::gerber::jlcpcb::ROTATION_OFFSETS`].
    pub cpl_rotation: Option<i64>,
    /// Has at least one surface mount pad.
    pub smd: bool,
    /// Has at least one plated or non-plated hole.
    pub tht: bool,
    /// The pads that are pins, in the order of the footprint.
    pub pins: Vec<PlacedPin>,
    /// On the board, as an open ring.
    pub courtyard: Vec<Point2>,
    /// The courtyard in the part's own frame, seen from its side of the board.
    pub outline: Vec<Point2>,
    /// Above the board; zero where nobody knows.
    pub height: Nm,
}

impl PlacedPart {
    /// Counterclockwise as seen from the top on both sides, 0 to 360 degrees. Zero is that of IPC-7351, on the bottom turned
    /// over about the x axis: so Gerber X3 and KiCad count.
    pub fn ipc_rotation(&self) -> Angle {
        let turn = if self.side.is_bottom() { 180_000_000 } else { 0 };
        Angle(self.rotation.0 - turn).normalized()
    }

    /// The pin that marks how the part is turned: that called 1 or A1, else the first.
    pub fn first_pin(&self) -> Option<&PlacedPin> {
        let named = self.pins.iter().find(|p| matches!(p.pad.as_str(), "1" | "A1"));
        named.or(self.pins.first())
    }

    /// Whether both have the same pads at the same places of the part, and are as high.
    pub fn is_same_package(&self, other: &PlacedPart) -> bool {
        let pads = |part: &PlacedPart| -> Vec<(String, Point2, PadShape, Angle, bool, Vec<Point2>)> {
            let pins = part.pins.iter();
            pins.map(|p| {
                (
                    p.pad.clone(),
                    p.own,
                    p.shape,
                    p.rotation,
                    p.through,
                    p.land.clone(),
                )
            })
            .collect()
        };
        self.height == other.height && self.outline == other.outline && pads(self) == pads(other)
    }
}

/// A pad of a placed part that a pin of it is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedPin {
    pub pad: String,
    /// The pin's path inside its part; `None` for an unconnected pad.
    pub pin: Option<String>,
    /// Empty without one.
    pub net: String,
    pub at: Point2,
    /// The place in the part's own frame, seen from its side of the board; so are the others below.
    pub own: Point2,
    pub shape: PadShape,
    pub rotation: Angle,
    /// Goes through the board.
    pub through: bool,
    /// The outline of a pad that is none of the shapes, in place of shape and rotation; else empty.
    pub land: Vec<Point2>,
}

/// Everything the writers need for one board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabData {
    /// The project name; files are named after it.
    pub name: String,
    /// Copper, mask, paste and silk files in stackup order (top to bottom), then the profile.
    pub layers: Vec<FabLayer>,
    pub drills: Vec<DrillSet>,
    /// In path order.
    pub parts: Vec<PlacedPart>,
    /// The parts that have their pads on the board and are not fitted, in path order.
    pub unfitted: Vec<PlacedPart>,
    /// The references of the test points, also of those that are a pad of the board and no part.
    pub test_points: std::collections::BTreeSet<String>,
    /// The outline's bounding box `(min, max)`.
    pub extent: (Point2, Point2),
    pub thickness: Nm,
    pub copper_count: usize,
    pub stackup: zap_geom::layers::Stackup,
}
