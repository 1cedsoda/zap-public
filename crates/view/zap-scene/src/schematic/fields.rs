//! A place for every block of fields outside a box symbol (names and values of drawn symbols, names and
//! stated fields of traces): the first candidate spot that is clear of symbols and of the blocks placed
//! before; over a trace is allowed, and then the block sits on a subtle backdrop so the text stays
//! legible. With no clear spot the first candidate is taken, on a backdrop.

use std::collections::{BTreeMap, BTreeSet};

use zap_geom::schematic::Xy;

use crate::PickId;

type Rect = (Xy, Xy);

fn overlap(a: Rect, b: Rect) -> bool {
    a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1
}

/// A block of `size` centered on `c` with `pad` around it.
fn padded(c: Xy, size: Xy, pad: i64) -> Rect {
    (
        (c.0 - size.0 / 2 - pad, c.1 - size.1 / 2 - pad),
        (c.0 + size.0 / 2 + pad, c.1 + size.1 / 2 + pad),
    )
}
/// A segment as the rectangle it covers, `half` wide on each side.
fn seg_rect(a: Xy, b: Xy, half: i64) -> Rect {
    (
        (a.0.min(b.0) - half, a.1.min(b.1) - half),
        (a.0.max(b.0) + half, a.1.max(b.1) + half),
    )
}

/// Rectangles in buckets of a fixed size, so finding what overlaps a small rectangle looks at a few
/// buckets instead of everything placed (the sheet stays near-linear in its size).
#[derive(Debug)]
struct Index {
    cell: i64,
    rects: Vec<Rect>,
    buckets: BTreeMap<(i64, i64), Vec<usize>>,
}

impl Index {
    fn new(cell: i64) -> Index {
        Index {
            cell: cell.max(1),
            rects: Vec::new(),
            buckets: BTreeMap::new(),
        }
    }

    fn cells(&self, r: Rect) -> impl Iterator<Item = (i64, i64)> + use<> {
        let c = self.cell;
        let (x0, x1) = (r.0.0.div_euclid(c), r.1.0.div_euclid(c));
        let (y0, y1) = (r.0.1.div_euclid(c), r.1.1.div_euclid(c));
        (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
    }

    fn insert(&mut self, r: Rect) {
        let k = self.rects.len();
        self.rects.push(r);
        for cell in self.cells(r).collect::<Vec<_>>() {
            self.buckets.entry(cell).or_default().push(k);
        }
    }

    fn hits(&self, r: Rect) -> bool {
        self.cells(r).any(|cell| {
            self.buckets
                .get(&cell)
                .is_some_and(|list| list.iter().any(|&k| overlap(self.rects[k], r)))
        })
    }
    /// The rectangles that overlap `r`.
    fn hit(&self, r: Rect) -> BTreeSet<usize> {
        self.cells(r)
            .filter_map(|cell| self.buckets.get(&cell))
            .flatten()
            .copied()
            .filter(|&k| overlap(self.rects[k], r))
            .collect()
    }
}

/// What is already on the sheet when fields and labels look for a place: symbols, labels and placed
/// blocks (taken), and wires (allowed under a backdrop).
#[derive(Debug)]
pub(crate) struct Spots {
    taken: Index,
    wires: Index,
    /// What each of `wires` belongs to.
    owners: Vec<Option<PickId>>,
}

impl Spots {
    /// Buckets of `cell` (a few grid squares).
    pub fn new(cell: i64) -> Spots {
        Spots {
            taken: Index::new(cell),
            wires: Index::new(cell),
            owners: Vec::new(),
        }
    }

    pub fn take(&mut self, rect: Rect) {
        self.taken.insert(rect);
    }

    /// A line `half` wide to each side, a piece of what `owner` stands for.
    pub fn wire(&mut self, a: Xy, b: Xy, half: i64, owner: Option<PickId>) {
        self.wires.insert(seg_rect(a, b, half));
        self.owners.push(owner);
    }

    /// Marks `rect` as one more wire: allowed under a backdrop, avoided where there is a choice.
    pub fn mark(&mut self, rect: Rect) {
        self.wires.insert(rect);
        self.owners.push(None);
    }

    /// Nothing placed so far overlaps `rect`; wires do not count.
    pub fn clear(&self, rect: Rect) -> bool {
        !self.taken.hits(rect)
    }

    /// Whether a wire other than one of `owner` runs through `rect`, where the name of `owner` would stand on it.
    pub fn crossed(&self, rect: Rect, owner: Option<PickId>) -> bool {
        self.wires
            .hit(rect)
            .into_iter()
            .any(|k| self.owners[k].is_none() || self.owners[k] != owner)
    }
    /// The place in `candidates` of the first spot for a block of `size` that is clear of everything, wires too.
    pub fn first_clear(&self, size: Xy, candidates: impl IntoIterator<Item = Xy>, pad: i64) -> usize {
        let clear = |c: Xy| !self.taken.hits(padded(c, size, pad)) && !self.wires.hits(padded(c, size, pad));
        candidates.into_iter().position(clear).unwrap_or(usize::MAX)
    }
    /// The center for a block of `size` among `candidates` (centers), whether it needs a backdrop, and
    /// marks its spot taken. `pad` is kept clear around the block. Off every wire is best; else the
    /// clear spot over the fewest wires (the first of them), on a backdrop. With no clear spot, the one
    /// over the fewest placed things, then wires.
    pub fn choose(
        &mut self,
        size: Xy,
        candidates: impl IntoIterator<Item = Xy>,
        pad: i64,
    ) -> Option<(Xy, bool)> {
        let rect = |c: Xy| padded(c, size, pad);
        let mut pick: Option<((usize, usize), Xy)> = None;
        for c in candidates {
            let cost = (self.taken.hit(rect(c)).len(), self.wires.hit(rect(c)).len());
            if pick.is_none_or(|best| cost < best.0) {
                pick = Some((cost, c));
            }
            if cost == (0, 0) {
                break;
            }
        }
        let (cost, at) = pick?;
        self.taken.insert(rect(at));
        Some((at, cost != (0, 0)))
    }
}

/// The branches of a net's wiring: runs of segments from node to node, a node being a pin's connection
/// point, an end or a junction. A branch with a pin at only one end starts there. Segments must meet at
/// their ends (as after `maze::normalize`).
pub(crate) fn branches(segments: &[(Xy, Xy)], pins: &BTreeSet<Xy>) -> Vec<Vec<(Xy, Xy)>> {
    let mut at: BTreeMap<Xy, Vec<usize>> = BTreeMap::new();
    for (i, (a, b)) in segments.iter().enumerate() {
        at.entry(*a).or_default().push(i);
        at.entry(*b).or_default().push(i);
    }
    let node = |p: &Xy| pins.contains(p) || at.get(p).is_none_or(|l| l.len() != 2);
    let mut used = vec![false; segments.len()];
    let mut out = Vec::new();
    for (start, list) in at.iter().filter(|(p, _)| node(p)) {
        for &first in list {
            if used[first] {
                continue;
            }
            let (mut cur, mut idx) = (*start, first);
            let mut path = Vec::new();
            loop {
                used[idx] = true;
                let (a, b) = segments[idx];
                let next = if a == cur { b } else { a };
                path.push((cur, next));
                if node(&next) {
                    break;
                }
                let Some(&further) = at.get(&next).and_then(|l| l.iter().find(|&&j| !used[j])) else {
                    break;
                };
                cur = next;
                idx = further;
            }
            let ends_at_pin = path.last().is_some_and(|s| pins.contains(&s.1));
            if !pins.contains(start) && ends_at_pin {
                path.reverse();
                for s in &mut path {
                    *s = (s.1, s.0);
                }
            }
            out.push(path);
        }
    }
    out
}
/// Candidate centers for a block of `size` around the rectangle `around`, `gap` apart: above and below
/// first for a wide rectangle, right and left first for a tall one.
pub(crate) fn around(around: Rect, size: Xy, gap: i64) -> Vec<Xy> {
    let ((x0, y0), (x1, y1)) = around;
    let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
    let above = (cx, y1 + gap + size.1 / 2);
    let below = (cx, y0 - gap - size.1 / 2);
    let right = (x1 + gap + size.0 / 2, cy);
    let left = (x0 - gap - size.0 / 2, cy);
    if x1 - x0 >= y1 - y0 {
        vec![above, below, right, left]
    } else {
        vec![right, left, above, below]
    }
}

/// The spots of [`around`] first, then each slid along its side by one and two squares (`g`) either way, then the
/// four a square and two squares further out, then every half square up to [`FAR`] of them: a block whose next spots
/// are taken or covered by traces finds a clear one close by instead of lying on something.
pub(crate) fn around_near(rect: Rect, size: Xy, gap: i64, g: i64) -> impl Iterator<Item = Xy> {
    let ((x0, _), (x1, _)) = rect;
    let cx = (x0 + x1) / 2;
    // Above or below slide sideways; left or right slide up and down.
    let slid = move |c: Xy, by: i64| {
        if c.0 == cx {
            (c.0 + by, c.1)
        } else {
            (c.0, c.1 + by)
        }
    };
    let base = around(rect, size, gap);
    let near = base.clone();
    let beside = [g, 2 * g].into_iter().flat_map(move |step| {
        let base = base.clone();
        base.into_iter()
            .flat_map(move |c| [slid(c, -step), slid(c, step)])
    });
    let out = [g, 2 * g]
        .into_iter()
        .flat_map(move |by| around(rect, size, gap + by));
    let half = (g / 2).max(1);
    let further = (1..=2 * FAR).flat_map(move |far| {
        (0..=far.min(FAR)).flat_map(move |by| {
            let slide = (far - by) * half;
            let at = around(rect, size, gap + by * half);
            at.into_iter()
                .flat_map(move |c| [slid(c, -slide), slid(c, slide)])
        })
    });
    near.into_iter().chain(beside).chain(out).chain(further)
}

/// How many of the first spots of [`around_near`] are beside the symbol, not further out.
pub(crate) const NEAR: usize = 28;
/// How many half squares away from its symbol, and as many to the side of that, a block of fields may stand.
const FAR: i64 = 12;
#[cfg(test)]
mod tests;
