//! Copper the board carries beyond pads: tracks from the router, areas from the polygon kernel (
//! zones, constructed copper) and vias. The scene draws them, the ratsnest counts pads they join as
//! connected, and the fabrication export (`zap_io::gerber`) writes them like pads.

use zap_base::num::{Nm, Point2};
use zap_model::Path;
use zap_model::{Fill, Tent, ViaKind};

use super::Board;
use super::joins::Terminal;
use crate::stack::{Backdrill, Span, ViaStyle};

/// A layout statement by its position in the lists of [`zap_model::BoardLayout`]. No span: a board outlives edits
/// that only move text, and the statement is looked up in the layout of the day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CopperSource {
    Track(usize),
    Route(usize),
    Zone(usize),
    Artwork(usize),
    Generated(usize),
}

/// What put a piece of copper on the board: names a statement of the layout, or the tool that worked
/// for one.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LaidBy {
    /// Whoever made the board; no statement of the layout.
    #[default]
    Hand,
    /// A `track`, by its path and its index in the layout; the router fills in its automatic spans. `span` is the
    /// (first) span it lies on; none for a via that is a node.
    Track {
        path: Path,
        index: usize,
        span: Option<usize>,
    },
    /// A zone, by its index in the layout.
    Zone(usize),
    /// A shape the source draws, by its index in the layout.
    Artwork(usize),
    /// A teardrop, or a via of a fence or a stitching, by the index of its statement in the layout.
    Generated(usize),
    /// The router, joining the pins of a net that no track joins, with the index of the `route` that asks for it.
    /// `ends` are the two pads.
    Router {
        net: String,
        route: Option<usize>,
        ends: (Terminal, Terminal),
    },
    /// The router, taking a pin of a net to its pour on another layer or to the pad beside it.
    FanOut {
        net: String,
        route: Option<usize>,
        pin: Terminal,
    },
}

impl LaidBy {
    /// Whether it is made by rule after all other copper and gives way to it.
    pub fn is_generated(&self) -> bool {
        matches!(self, LaidBy::Generated(_))
    }
    /// The statement of the layout behind it.
    pub fn statement(&self) -> Option<CopperSource> {
        match self {
            LaidBy::Hand => None,
            LaidBy::Track { index, .. } => Some(CopperSource::Track(*index)),
            LaidBy::Zone(index) => Some(CopperSource::Zone(*index)),
            LaidBy::Artwork(index) => Some(CopperSource::Artwork(*index)),
            LaidBy::Generated(index) => Some(CopperSource::Generated(*index)),
            LaidBy::Router { route, .. } | LaidBy::FanOut { route, .. } => route.map(CopperSource::Route),
        }
    }
}

/// Copper the caller constructed on one stackup layer: tracks from the router and areas from the
/// polygon kernel (zones, constructed copper).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopperItem {
    /// The stackup index of a copper layer.
    pub layer: usize,
    /// The net name; `None` for copper without a net (a logo).
    pub net: Option<String>,
    pub geometry: CopperGeometry,
    pub by: LaidBy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopperGeometry {
    /// A track of round width along `points`.
    Track { points: Vec<Point2>, width: Nm },
    /// A filled area (polygons with holes).
    Area(crate::poly::Shape),
}

/// A plated via between two copper layers (stackup indices), with its pad on every copper layer between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Via {
    pub at: Point2,
    pub drill: Nm,
    pub diameter: Nm,
    pub from: usize,
    pub to: usize,
    pub net: Option<String>,
    pub by: LaidBy,
    pub make: ViaMake,
}

/// How a via is made beyond its drill and pad.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ViaMake {
    /// Drilled by laser.
    pub micro: bool,
    /// A stated kind that says how the span has to lie (`blind`, `buried`); the rules compare it with the span.
    pub stated: Option<ViaKind>,
    pub fill: Fill,
    pub tent: Tent,
    pub backdrill: Vec<Backdrill>,
}

impl Via {
    /// The via as the stackup model describes it, with its span in copper positions of the board; `None` where an end is
    /// no copper layer.
    /// Its kind is that of the region it stands in: through a tail of two layers it goes through.
    pub fn style(&self, board: &Board) -> Option<ViaStyle> {
        let stackup = &board.stackup;
        let span = Span::new(
            stackup.copper_position(self.from)?,
            stackup.copper_position(self.to)?,
        );
        let here = board.copper_at(self.at);
        let position = |layer| here.iter().position(|l| *l == layer);
        let kind_here = || match (position(self.from), position(self.to)) {
            (Some(top), Some(bottom)) => Span::new(top, bottom).via_kind(here.len()),
            _ => span.via_kind(stackup.copper_count()),
        };
        let kind = if self.make.micro {
            ViaKind::Micro
        } else {
            self.make.stated.unwrap_or_else(kind_here)
        };
        let mut style = ViaStyle::new(kind, span, self.drill, self.diameter);
        style.fill = self.make.fill;
        style.tent = self.make.tent;
        style.backdrill = self.make.backdrill.clone();
        Some(style)
    }
}
