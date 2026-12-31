//! The board: outline, stackup and placements (`docs/07-layout.typ`, "Board, stackup, panel").

use crate::layers::Stackup;
use crate::sketch::{Polygon, Rect};
use crate::stack::BoardStack;
use zap_base::num::{Nm, Point2};
use zap_model::Path;

use crate::board::copper::{CopperItem, Via};
use crate::board::{Placement, Placements};

/// A board as the view needs it. The outline is a sketch polygon in board coordinates (nanometers); its
/// holes are kept for later packages and are not cut out of the slab yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub outline: Polygon,
    /// The layers of the board: those of its first region.
    pub stackup: Stackup,
    /// The regions with their stackups and the bends. The first one's is [`Board::stackup`]; without any the board
    /// has that one everywhere.
    pub regions: BoardStack,
    pub placements: Placements,
    /// Tracks and areas (zones, constructed copper), in the order they were built.
    pub copper: Vec<CopperItem>,
    pub vias: Vec<Via>,
    /// The course of tuned and of bent tracks without lobes and with sharp corners, by index in `copper`.
    pub untuned: std::collections::BTreeMap<usize, Vec<Point2>>,
    /// The V-scores of a panel, from one end to the other.
    pub scores: Vec<[Point2; 2]>,
    /// Stated shapes on other layers than copper ([`crate::board::artwork`]).
    pub markings: Vec<crate::board::Marking>,
    /// Reference designators on the silkscreen ([`crate::board::place_legends`]); empty until placed.
    pub legends: Vec<crate::board::Legend>,
    /// What the voltages between nets ask of copper; none where they ask for nothing. Set with the placements of the parts,
    /// whose holes a path along the surface goes around.
    pub distances: Option<std::sync::Arc<crate::board::distances::Distances>>,
    /// Where the silkscreen of a part is not printed for the solder mask openings of others, by the part, for those that
    /// have any ([`crate::board::trim_silk`]); empty until a board is laid out.
    pub silk_gaps: std::collections::BTreeMap<Path, Vec<crate::poly::Shape>>,
}

impl Board {
    pub fn new(outline: Polygon, stackup: Stackup) -> Board {
        Board {
            outline,
            stackup,
            regions: BoardStack::default(),
            placements: Placements::new(),
            copper: Vec::new(),
            vias: Vec::new(),
            untuned: std::collections::BTreeMap::new(),
            scores: Vec::new(),
            markings: Vec::new(),
            legends: Vec::new(),
            distances: None,
            silk_gaps: std::collections::BTreeMap::new(),
        }
    }

    /// A `width` by `height` rectangle with its lower left corner at the origin.
    pub fn rectangle(width: Nm, height: Nm, stackup: Stackup) -> Board {
        let outline = Polygon::new(vec![
            Point2::ORIGIN,
            Point2::new(width, Nm::ZERO),
            Point2::new(width, height),
            Point2::new(Nm::ZERO, height),
        ]);
        Board::new(outline, stackup)
    }

    /// The outline from a sketch rectangle (any rotation); `None` if a corner overflows.
    pub fn from_rect(rect: &Rect, stackup: Stackup) -> Option<Board> {
        let corners = rect.corners().ok()?;
        Some(Board::new(Polygon::new(corners.to_vec()), stackup))
    }

    /// Sets the placement of an instance, returning the previous one.
    pub fn place(&mut self, path: Path, placement: Placement) -> Option<Placement> {
        self.placements.place(path, placement)
    }
}
