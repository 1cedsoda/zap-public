//! Room made on a sheet for a block that is drawn open.

use serde::{Deserialize, Serialize};
use zap_base::num::{Nm, Point2};

/// A sheet cut along the edges of a block and pulled apart: what lies beyond an edge moves away from the block by
/// one distance, so that everything beyond it keeps its order and its alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    /// The block before it was opened: its lower left and upper right corners.
    pub min: Point2,
    pub max: Point2,
    /// How far what lies left of the block moves left, and so on; none is negative.
    pub left: Nm,
    pub right: Nm,
    pub down: Nm,
    pub up: Nm,
}

impl Cut {
    /// How far a box from `min` to `max` moves.
    pub fn shift(&self, min: Point2, max: Point2) -> (Nm, Nm) {
        let axis = |lo: Nm, hi: Nm, (from, to): (Nm, Nm), (before, after): (Nm, Nm)| match () {
            () if hi <= from => Nm(-before.0),
            () if lo >= to => after,
            () => Nm::ZERO,
        };
        (
            axis(min.x, max.x, (self.min.x, self.max.x), (self.left, self.right)),
            axis(min.y, max.y, (self.min.y, self.max.y), (self.down, self.up)),
        )
    }

    /// Where the view draws the point `at` of the sheet.
    pub fn apply(&self, at: Point2) -> Point2 {
        let (dx, dy) = self.shift(at, at);
        Point2::new(Nm(at.x.0 + dx.0), Nm(at.y.0 + dy.0))
    }

    /// The point of the sheet that the view draws at `at`; for one in the room made, the nearest edge of the block.
    pub fn undo(&self, at: Point2) -> Point2 {
        let axis = |v: Nm, (from, to): (Nm, Nm), (before, after): (Nm, Nm)| {
            if v <= from {
                Nm((v.0 + before.0).min(from.0))
            } else if v >= to {
                Nm((v.0 - after.0).max(to.0))
            } else {
                v
            }
        };
        Point2::new(
            axis(at.x, (self.min.x, self.max.x), (self.left, self.right)),
            axis(at.y, (self.min.y, self.max.y), (self.down, self.up)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(x: i64, y: i64) -> Point2 {
        Point2 { x: Nm(x), y: Nm(y) }
    }

    const CUT: Cut = Cut {
        min: at(0, 0),
        max: at(10, 20),
        left: Nm(5),
        right: Nm(0),
        down: Nm(7),
        up: Nm(3),
    };

    #[test]
    fn what_lies_beyond_an_edge_moves_and_comes_back() {
        for p in [at(-4, 5), at(0, 0), at(3, 30), at(12, -9), at(5, 5)] {
            assert_eq!(CUT.undo(CUT.apply(p)), p);
        }
        assert_eq!(CUT.apply(at(-4, 30)), at(-9, 33));
        assert_eq!(CUT.undo(at(-2, 22)), at(0, 20), "a point in the room made");
    }

    #[test]
    fn a_box_across_an_edge_stays() {
        assert_eq!(CUT.shift(at(-4, 21), at(3, 25)), (Nm(0), Nm(3)));
        assert_eq!(CUT.shift(at(-9, 2), at(-1, 25)), (Nm(-5), Nm(0)));
    }
}
