//! Boards of one device in each other's way (spec section 14.4): what is on one board against what is on another, and all
//! of it against what stands beside them, such as the enclosure. What is on one board is judged with that board.

use std::collections::BTreeSet;
use std::rc::Rc;

use zap_base::num::Nm;
use zap_geom::board::{Board, Footprints};
use zap_geom::cad::Pose;
use zap_geom::footprint::Body3d;
use zap_geom::mech::meet::{Extent, Shell, meet};
use zap_geom::stack::Folded;
use zap_model::{BoardLayout, Design, Path};

use super::super::elements;
use super::{judge_of, plates, slabs};

/// A board where it stands in the device.
#[derive(Clone, Copy, Debug)]
pub struct Standing<'a> {
    pub path: &'a Path,
    pub pose: Pose,
    pub design: &'a Design,
    pub board: &'a Board,
    pub layout: &'a BoardLayout,
    pub footprints: &'a Footprints,
    /// `None` for a board without a bend.
    pub folded: Option<&'a Folded>,
}

/// A body on none of the boards.
#[derive(Clone, Copy, Debug)]
pub struct Beside<'a> {
    pub path: &'a Path,
    pub pose: Pose,
    pub body: &'a Body3d,
    /// A plug on a cable. The others, an enclosure and its screws, are not compared with each other.
    pub is_plug: bool,
}

/// One of two things in each other's way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Thing {
    Part(Path),
    /// The board itself, by the path of its module.
    Board(Path),
}

struct Solid {
    thing: Thing,
    /// The number of its board, or of the plug after them; `None` for what is fixed beside the boards.
    of: Option<usize>,
    shell: Rc<Shell>,
    extent: Extent,
}

/// The pairs in each other's way, each once. The two halves of a mate, `mated`, are made to be in each other.
pub fn between_boards(
    boards: &[Standing<'_>],
    beside: &[Beside<'_>],
    mated: &[(Path, Path)],
) -> BTreeSet<(Thing, Thing)> {
    let mut solids: Vec<Solid> = Vec::new();
    let mut take = |thing: Thing, of: Option<usize>, shell: Shell| {
        if let Some(extent) = shell.extent() {
            let shell = Rc::new(shell);
            solids.push(Solid {
                thing,
                of,
                shell,
                extent,
            });
        }
    };
    for (of, b) in boards.iter().enumerate() {
        let judge = judge_of(b.design, b.board, b.layout, b.footprints);
        for thing in &judge.things {
            let pose = thing.pose(b.board, b.folded).then(&b.pose);
            take(
                Thing::Part(b.path.join(&thing.path)),
                Some(of),
                Shell::of(&thing.body, &pose),
            );
        }
        let e = elements::collect(b.design, b.board, b.footprints);
        let (m, at) = (b.pose.matrix(), b.pose.at.map(|v| v.0 as f64));
        let stand = |p: [f64; 3]| [0, 1, 2].map(|r| at[r] + m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2]);
        for slab in slabs(&plates(b.board, &e), b.folded) {
            let shell = Shell::plate(&slab.piece.area, slab.heights, |p| stand(slab.piece.point(p)));
            take(Thing::Board(b.path.clone()), Some(of), shell);
        }
    }
    for (index, b) in beside.iter().enumerate() {
        let of = b.is_plug.then_some(boards.len() + index);
        take(Thing::Part(b.path.clone()), of, Shell::of(b.body, &b.pose));
    }

    let is_mate = |a: &Thing, b: &Thing| match (a, b) {
        (Thing::Part(a), Thing::Part(b)) => mated.iter().any(|(p, s)| (p, s) == (a, b) || (p, s) == (b, a)),
        _ => false,
    };
    let is_apart = |a: &Extent, b: &Extent| (0..3).any(|k| a.max[k] < b.min[k] || b.max[k] < a.min[k]);
    let mut out = BTreeSet::new();
    for (i, a) in solids.iter().enumerate() {
        for b in &solids[i + 1..] {
            if a.of == b.of || is_apart(&a.extent, &b.extent) || is_mate(&a.thing, &b.thing) {
                continue;
            }
            let pair = (a.thing.clone(), b.thing.clone());
            if !out.contains(&pair) && meet(&a.shell, &b.shell, Nm::ZERO).is_some() {
                out.insert(pair);
            }
        }
    }
    out
}
