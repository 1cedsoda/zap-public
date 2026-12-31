//! A uniform grid over bounding boxes, so the pairwise rules compare only things that are near each other
//! instead of every pair on the board.

use zap_base::num::{Nm, Point2};
use zap_geom::poly::Rect;

use super::work;

/// Boxes spanning more cells than this (a ground pour over the whole board) are kept in one list and
/// compared with everything, instead of filling thousands of cells.
const MAX_CELLS: i64 = 256;

#[derive(Debug)]
pub struct Grid {
    cell: i64,
    /// Every cell with each box in it, sorted.
    cells: Vec<((i64, i64), usize)>,
    big: Vec<usize>,
}

/// `r` grown by `margin` on every side.
pub fn grow(r: &Rect, margin: Nm) -> Rect {
    Rect {
        min: Point2::new(
            Nm(r.min.x.0.saturating_sub(margin.0)),
            Nm(r.min.y.0.saturating_sub(margin.0)),
        ),
        max: Point2::new(
            Nm(r.max.x.0.saturating_add(margin.0)),
            Nm(r.max.y.0.saturating_add(margin.0)),
        ),
    }
}

/// Whether two boxes overlap or touch.
pub fn touch(a: &Rect, b: &Rect) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

impl Grid {
    /// The grid over `boxes` (each grown by `margin`) with cells of `cell` nanometers.
    pub fn new(boxes: &[Rect], margin: Nm, cell: Nm) -> Grid {
        let mut grid = Grid {
            cell: cell.0.max(1),
            cells: Vec::new(),
            big: Vec::new(),
        };
        for (i, b) in boxes.iter().enumerate() {
            let ((x0, y0), (x1, y1)) = grid.range(&grow(b, margin));
            let count = (x1 - x0 + 1).saturating_mul(y1 - y0 + 1);
            if count > MAX_CELLS {
                grid.big.push(i);
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    grid.cells.push(((x, y), i));
                }
            }
        }
        grid.cells.sort_unstable();
        grid
    }

    fn range(&self, r: &Rect) -> ((i64, i64), (i64, i64)) {
        let c = |v: Nm| v.0.div_euclid(self.cell);
        ((c(r.min.x), c(r.min.y)), (c(r.max.x), c(r.max.y)))
    }

    /// Every pair `(i, j)`, `i < j`, whose boxes grown by `margin` touch, sorted.
    pub fn pairs(&self, boxes: &[Rect], margin: Nm) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let near = |i: usize, j: usize| touch(&grow(&boxes[i], margin), &boxes[j]);
        let mut compared = self.big.len() * boxes.len();
        for members in self.cells.chunk_by(|a, b| a.0 == b.0) {
            compared += members.len() * (members.len() - 1) / 2;
            for (k, &(_, i)) in members.iter().enumerate() {
                for &(_, j) in &members[k + 1..] {
                    if near(i, j) {
                        out.push((i.min(j), i.max(j)));
                    }
                }
            }
        }
        for &i in &self.big {
            for j in 0..boxes.len() {
                if i != j && near(i, j) {
                    out.push((i.min(j), i.max(j)));
                }
            }
        }
        work::pairs(compared);
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The indices whose boxes (grown by the grid's margin) may touch `r`, sorted.
    pub fn near(&self, r: &Rect) -> Vec<usize> {
        let ((x0, y0), (x1, y1)) = self.range(r);
        let mut out = self.big.clone();
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > MAX_CELLS * 16 {
            out.extend(self.cells.iter().map(|(_, i)| *i));
        } else {
            for x in x0..=x1 {
                let from = self.cells.partition_point(|(cell, _)| *cell < (x, y0));
                let column = self.cells[from..].iter();
                out.extend(column.take_while(|(cell, _)| *cell <= (x, y1)).map(|(_, i)| *i));
            }
        }
        work::pairs(out.len());
        out.sort_unstable();
        out.dedup();
        out
    }
}
