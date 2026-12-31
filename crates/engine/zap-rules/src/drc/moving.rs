//! The rules about copper while it is being moved: they get the same answers as from the whole board, but only about what
//! changed and what is near it. What needs a whole net (open nets, loose ends) or has nothing to do with copper is not
//! answered: it speaks when the change is done.

use zap_base::num::Nm;
use zap_geom::board::apart::Prepared;
use zap_geom::board::current::{Currents, NetDrop, NetFlow};
use zap_geom::board::measure::{Extent, Item, Measure, Measured, Owner, Piece, Spot};
use zap_geom::board::signal::{Course, Lines, Run, SignalMeasure, Signals, Stretch};
use zap_geom::board::{Board, Footprints};
use zap_geom::poly::{Rect, Shape};
use zap_model::{Design, Path, ZoneLayer};

use super::apart::{Ground, too_close};
use super::elements::{self, Elements};
use super::index::{grow, touch};
use super::measure::{answer, close_pieces_of, extent};

/// How far around the changed copper anything is looked at: more than any distance a fab asks for.
const REACH: Nm = Nm(2_000_000);

/// The pads of a board, taken apart once for many questions.
#[derive(Debug)]
pub struct Pads(Elements);

impl Pads {
    pub fn of(design: &Design, board: &Board, footprints: &Footprints) -> Pads {
        let mut bare = Board::new(board.outline.clone(), board.stackup.clone());
        bare.placements = board.placements.clone();
        bare.regions = board.regions.clone();
        Pads(elements::collect(design, &bare, footprints))
    }
}

/// Copper being moved, with what is near it.
pub struct Moving<'a> {
    board: &'a Board,
    elements: Elements,
    /// How many of the tracks and of the vias of `board` changed: the first ones.
    changed: (usize, usize),
}

impl std::fmt::Debug for Moving<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Moving")
            .field("changed", &self.changed)
            .finish_non_exhaustive()
    }
}

impl<'a> Moving<'a> {
    /// `board` has the changed copper first and may leave out what is farther from it than [`Moving::reach`].
    pub fn new(pads: &Pads, board: &'a Board, changed: (usize, usize)) -> Moving<'a> {
        let mut elements = Elements::default();
        elements::laid(board, &board.stackup.copper(), &mut elements);
        let reach = Moving::reach(board);
        let areas: Vec<Rect> = elements
            .copper
            .iter()
            .filter(|c| is_changed(&c.owner, changed))
            .map(|c| grow(&c.bbox, reach))
            .collect();
        let near = |r: &Rect| areas.iter().any(|a| touch(a, r));
        elements
            .copper
            .extend(pads.0.copper.iter().filter(|c| near(&c.bbox)).cloned());
        elements
            .holes
            .extend(pads.0.holes.iter().filter(|h| near(&h.bbox)).cloned());
        Moving {
            board,
            elements,
            changed,
        }
    }

    /// More than any distance `board` asks for.
    pub fn reach(board: &Board) -> Nm {
        let apart = board.distances.as_ref().map_or(Nm::ZERO, |d| d.widest());
        REACH.max(apart)
    }

    fn too_close(&self) -> Vec<Spot> {
        let Some(distances) = &self.board.distances else {
            return Vec::new();
        };
        let outline = &self.board.outline;
        let whole = Shape::polygon(&outline.outer).unwrap_or_else(|_| Shape::empty());
        let cut: Vec<Shape> = outline
            .holes
            .iter()
            .filter_map(|h| Shape::polygon(h).ok())
            .collect();
        let body = Prepared::new(&whole.difference(&Shape::union_all(&cut)));
        let ground = Ground {
            body: &body,
            outline: &whole,
        };
        too_close(&self.elements, self.board, distances, &ground)
    }

    fn concerns(&self, items: &[Item]) -> bool {
        items.iter().any(|i| is_changed(&i.owner, self.changed))
    }
}

fn is_changed(owner: &Owner, (tracks, vias): (usize, usize)) -> bool {
    match owner {
        Owner::Copper { index, .. } => *index < tracks,
        Owner::Via { index } => *index < vias,
        _ => false,
    }
}

impl Measured for Moving<'_> {
    fn spots(&self, measure: Measure) -> Vec<Spot> {
        let mut out = match measure {
            Measure::CopperGaps { .. }
            | Measure::NarrowCopper { .. }
            | Measure::SmallHoles { .. }
            | Measure::ThinRings { .. }
            | Measure::RinglessVias
            | Measure::OneLayerVias
            | Measure::HoleGaps { .. }
            | Measure::HoleCopper { .. }
            | Measure::EdgeGaps { .. }
            | Measure::OutsideBoard => answer(&self.elements, self.board, measure),
            Measure::TooClose => self.too_close(),
            _ => Vec::new(),
        };
        out.retain(|s| self.concerns(&s.items));
        out
    }

    fn extent(&self) -> Extent {
        extent(self.board)
    }

    fn close_pieces(&self, within: Nm) -> Vec<(Piece, Piece)> {
        let mut out = close_pieces_of(&self.elements, self.board, within);
        let of = |p: &Piece| is_changed(&p.item.owner, self.changed);
        out.retain(|(a, b)| of(a) || of(b));
        out
    }
}

impl Currents for Moving<'_> {
    fn flow(&self, of: &NetFlow) -> std::sync::Arc<NetDrop> {
        std::sync::Arc::new(NetDrop {
            net: of.net.clone(),
            ..NetDrop::default()
        })
    }
}
/// Signals and planes need whole nets, which the board of a move does not hold.
impl Signals for Moving<'_> {
    fn run(&self, _: &Course, _: &Lines) -> Run {
        Run::default()
    }

    fn stretches(&self, _: &str, _: &Lines) -> Vec<Stretch> {
        Vec::new()
    }

    fn signal_spots(&self, _: &SignalMeasure, _: &Lines) -> Vec<Spot> {
        Vec::new()
    }

    fn cover(&self, _: &Path, _: &str, _: &ZoneLayer) -> Option<f64> {
        None
    }
}
