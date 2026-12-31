//! Where the board ends, and what lies beyond.

use std::collections::BTreeMap;

use zap_base::num::Nm;
use zap_geom::board::Board;
use zap_geom::board::apart::Prepared;
use zap_geom::board::copper::CopperSource;
use zap_geom::board::measure::{Owner, Spot};
use zap_geom::board::zones::TOLERANCE;
use zap_geom::poly::{Rect, Shape};
use zap_model::Path;

use super::elements::Elements;
use super::index::grow;
use super::measure::{item, spot, union_box};

/// What a finding about the outline names: a part with all its pads, a statement with all its copper.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Thing {
    Part(Path),
    Statement(CopperSource),
    /// Copper no statement asked for.
    Alone(Owner),
}

#[derive(Debug, Default)]
struct Lies {
    /// Some of it is on the board.
    on: bool,
    /// The box of what is not.
    out: Option<Rect>,
    /// The first piece of it: who owns it, its net and layer.
    first: Option<(Owner, Option<String>, Option<usize>)>,
}

/// The outline of a board and what is on which side of it.
#[derive(Debug)]
pub struct Edge {
    pub area: Shape,
    /// Everything beyond the outline, as far as there is copper: how far copper stays from the edge is how far it stays
    /// from this.
    pub beyond: Option<Prepared>,
    things: BTreeMap<Thing, Lies>,
}

fn thing(board: &Board, owner: &Owner) -> Thing {
    if let Some(part) = owner.part() {
        return Thing::Part(part.clone());
    }
    match item(board, owner, None).source {
        Some(source) => Thing::Statement(source),
        None => Thing::Alone(owner.clone()),
    }
}

impl Elements {
    pub(super) fn edge(&self, board: &Board) -> Option<&Edge> {
        self.edge.get_or_init(|| Edge::of(self, board)).as_ref()
    }
}

impl Edge {
    fn of(e: &Elements, board: &Board) -> Option<Edge> {
        let mut rings = vec![board.outline.outer.clone()];
        rings.extend(board.outline.holes.iter().cloned());
        let area = Shape::from_contours(&rings).ok()?;
        let pieces = e
            .copper
            .iter()
            .map(|c| c.bbox)
            .chain(e.holes.iter().map(|h| h.bbox));
        let far = pieces.chain(area.bbox()).reduce(|a, b| union_box(&a, &b));
        let beyond = far
            .map(|r| grow(&r, Nm(1_000_000)))
            .and_then(|r| Shape::rect(r.min, r.max).ok())
            .map(|all| Prepared::new(&all.difference(&area)));
        let mut things: BTreeMap<Thing, Lies> = BTreeMap::new();
        for c in &e.copper {
            let lies = things.entry(thing(board, &c.owner)).or_default();
            let first = || (c.owner.clone(), c.net.clone(), c.layers.first().copied());
            lies.first.get_or_insert_with(first);
            if beyond.as_ref().is_some_and(|b| c.edges().apart(b, Nm(1))) {
                lies.on = true;
                continue;
            }
            let rest = c.shape.difference(&area);
            lies.on |= rest.area() < c.shape.area();
            // Along a round edge flattened copper lies over the flattened outline by less than this.
            if rest.shrink(TOLERANCE, TOLERANCE).is_ok_and(|s| !s.is_empty()) {
                lies.add(rest.bbox());
            }
        }
        // A hole may cut the edge on purpose; one that is not on the board at all is outside.
        for h in &e.holes {
            let lies = things.entry(thing(board, &h.owner)).or_default();
            lies.first
                .get_or_insert_with(|| (h.owner.clone(), h.net.clone(), None));
            if h.shape.difference(&area).area() < h.shape.area() {
                lies.on = true;
            } else {
                lies.add(Some(h.bbox));
            }
        }
        Some(Edge { area, beyond, things })
    }

    /// Whether what `owner` belongs to is named by [`Edge::outside`].
    pub fn is_outside(&self, board: &Board, owner: &Owner) -> bool {
        self.things
            .get(&thing(board, owner))
            .is_some_and(|l| l.out.is_some())
    }

    /// The answer to [`zap_geom::board::measure::Measure::OutsideBoard`].
    pub fn outside(&self, board: &Board) -> Vec<Spot> {
        let on_board = |(thing, lies): &(&Thing, &Lies)| matches!(thing, Thing::Part(_)) && lies.on;
        let parts = self.things.iter().filter(on_board).count();
        let named = |(thing, lies): (&Thing, &Lies)| {
            let at = lies.out?;
            let (owner, net, layer) = lies.first.as_ref()?;
            let (owner, net, layer) = match thing {
                Thing::Part(part) => (Owner::Part { part: part.clone() }, None, None),
                _ => (owner.clone(), net.as_ref(), *layer),
            };
            Some(Spot {
                overlap: lies.on,
                count: parts,
                ..spot(
                    vec![item(board, &owner, net)],
                    Some(at),
                    layer,
                    Nm::ZERO,
                    Nm::ZERO,
                )
            })
        };
        self.things.iter().filter_map(named).collect()
    }
}

impl Lies {
    fn add(&mut self, at: Option<Rect>) {
        self.out = match (self.out, at) {
            (Some(a), Some(b)) => Some(union_box(&a, &b)),
            (a, b) => a.or(b),
        };
    }
}
