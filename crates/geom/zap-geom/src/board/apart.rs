//! Exact separation of copper shapes: whether two shapes keep at least a given distance, decided on their
//! edges with integer arithmetic. It answers the common case of the clearance and connectivity tests (two
//! pieces of copper far enough apart) without the polygon booleans those tests need when copper does come
//! close; a `false` answer only means "measure it properly".

use crate::board::content::key_of;
use crate::board::near::{Area, Near, area_of, point};

use crate::poly::{Contour, Shape};
use std::ops::Range;
use zap_base::num::{Nm, Point2};

#[cfg(test)]
mod tests;

/// The cell size of the segment index of a large shape.
const CELL: i64 = 1_000_000;
/// Shapes with more edges than this get a segment index.
const INDEXED: usize = 48;

/// Shapes with more rings than this look for those around a point in a grid.
const MANY_RINGS: usize = 16;
/// How far a spot of [`Prepared::share_a_spot`] is from every edge.
const DEEP: i64 = 4;
/// How far from a corner or a crossing such a spot is looked for.
const ASIDE: f64 = 50.0;

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: Point2,
    b: Point2,
    min: (i64, i64),
    max: (i64, i64),
}

/// A shape's edges and rings, ready for many separation tests. The joins of a net hold one for each of its pieces of
/// copper at once, among them planes with a million corners, so the corners are the shape's own and an edge is only
/// where it starts.
#[derive(Clone, Debug)]
pub struct Prepared {
    /// Of all polygons, each with its box.
    rings: Vec<(Area, Contour)>,
    /// Per polygon its `rings`: the outer one, then its holes.
    polys: Vec<Range<usize>>,
    /// How many edges the rings have.
    edges: usize,
    bbox: Option<((i64, i64), (i64, i64))>,
    /// For shapes with many edges.
    grid: Option<SegGrid>,
    /// The boxes of `rings`, where they are many.
    around: Option<Near>,
}

/// The edges by the cells they may run through.
#[derive(Clone, Debug)]
struct SegGrid {
    origin: (i64, i64),
    /// Cells along x and y.
    size: (i64, i64),
    /// Where the edges of each cell end in `edges`; they start where those of the cell before end.
    ends: Vec<u32>,
    /// The ring and the corner each edge starts at.
    edges: Vec<(u32, u32)>,
}

impl SegGrid {
    /// `None` for a shape too large to number its cells or edges.
    fn of(rings: &[(Area, Contour)], (lo, hi): ((i64, i64), (i64, i64))) -> Option<SegGrid> {
        let size = ((hi.0 - lo.0) / CELL + 1, (hi.1 - lo.1) / CELL + 1);
        let cells = usize::try_from(size.0.checked_mul(size.1)?).ok()?;
        let mut grid = SegGrid {
            origin: lo,
            size,
            ends: vec![0; cells],
            edges: Vec::new(),
        };
        for (_, ring) in rings {
            for s in edges_of(ring.points()) {
                for cell in grid.cells(s.min, s.max) {
                    grid.ends[cell] = grid.ends[cell].checked_add(1)?;
                }
            }
        }
        // From how many edges each cell has to where they start; filling a cell then moves that to where they end.
        let mut total = 0u32;
        for end in &mut grid.ends {
            let count = std::mem::replace(end, total);
            total = total.checked_add(count)?;
        }
        grid.edges = vec![(0, 0); total as usize];
        for (r, (_, ring)) in rings.iter().enumerate() {
            for (k, s) in edges_of(ring.points()).enumerate() {
                let edge = (u32::try_from(r).ok()?, u32::try_from(k).ok()?);
                for cell in grid.cells(s.min, s.max) {
                    let at = &mut grid.ends[cell];
                    grid.edges[*at as usize] = edge;
                    *at += 1;
                }
            }
        }
        Some(grid)
    }

    /// The cells the box `(min, max)` touches; those at the rim for what lies outside.
    fn cells(&self, min: (i64, i64), max: (i64, i64)) -> impl Iterator<Item = usize> + use<> {
        let ((x0, y0), (nx, ny)) = (self.origin, self.size);
        let along = |v: i64, from: i64, n: i64| ((v - from) / CELL).clamp(0, n - 1);
        let (i0, i1) = (along(min.0, x0, nx), along(max.0, x0, nx));
        let (j0, j1) = (along(min.1, y0, ny), along(max.1, y0, ny));
        (j0..=j1).flat_map(move |j| (i0..=i1).map(move |i| (j * nx + i) as usize))
    }

    fn edges_in(&self, cell: usize) -> &[(u32, u32)] {
        let start = if cell == 0 { 0 } else { self.ends[cell - 1] };
        &self.edges[start as usize..self.ends[cell] as usize]
    }
}

/// The edge of the ring that starts at its corner `k`.
fn edge_at(ring: &[Point2], k: usize) -> Seg {
    seg(ring[k], ring[if k + 1 == ring.len() { 0 } else { k + 1 }])
}

fn edges_of(ring: &[Point2]) -> impl Iterator<Item = Seg> {
    (0..ring.len()).map(|k| edge_at(ring, k))
}

fn seg(a: Point2, b: Point2) -> Seg {
    Seg {
        a,
        b,
        min: (a.x.0.min(b.x.0), a.y.0.min(b.y.0)),
        max: (a.x.0.max(b.x.0), a.y.0.max(b.y.0)),
    }
}

/// `p` moved by [`ASIDE`] along the sum of the directions `u` and `v`.
fn aside(p: (f64, f64), u: (f64, f64), v: (f64, f64)) -> Point2 {
    let unit = |(x, y): (f64, f64)| {
        let len = (x * x + y * y).sqrt();
        if len > 0.0 { (x / len, y / len) } else { (0.0, 0.0) }
    };
    let (u, v) = (unit(u), unit(v));
    let to = unit((u.0 + v.0, u.1 + v.1));
    Point2::new(
        Nm((p.0 + to.0 * ASIDE).round() as i64),
        Nm((p.1 + to.1 * ASIDE).round() as i64),
    )
}

fn minus(a: Point2, b: Point2) -> (f64, f64) {
    ((a.x.0 - b.x.0) as f64, (a.y.0 - b.y.0) as f64)
}

fn sub(a: Point2, b: Point2) -> (i128, i128) {
    (
        i128::from(a.x.0) - i128::from(b.x.0),
        i128::from(a.y.0) - i128::from(b.y.0),
    )
}

/// `p` is closer than `r` (`r2 = r²`) to the segment `a b`, exact.
fn point_near(p: Point2, a: Point2, b: Point2, r2: i128) -> bool {
    let (abx, aby) = sub(b, a);
    let (apx, apy) = sub(p, a);
    let len = abx * abx + aby * aby;
    let ap2 = apx * apx + apy * apy;
    if len == 0 {
        return ap2 < r2;
    }
    let t = apx * abx + apy * aby;
    if t <= 0 {
        return ap2 < r2;
    }
    if t >= len {
        let (bpx, bpy) = sub(p, b);
        return bpx * bpx + bpy * bpy < r2;
    }
    // Squared distance (ap2 * len - t²) / len < r2, without the division.
    ap2 * len - t * t < r2 * len
}

fn orient(o: Point2, p: Point2, q: Point2) -> i128 {
    let (px, py) = sub(p, o);
    let (qx, qy) = sub(q, o);
    (px * qy - py * qx).signum()
}

/// The segments come closer than `r` (or cross).
fn segs_near(s: &Seg, t: &Seg, r2: i128) -> bool {
    let (d1, d2, d3, d4) = (
        orient(t.a, t.b, s.a),
        orient(t.a, t.b, s.b),
        orient(s.a, s.b, t.a),
        orient(s.a, s.b, t.b),
    );
    if d1 * d2 < 0 && d3 * d4 < 0 {
        return true;
    }
    point_near(s.a, t.a, t.b, r2)
        || point_near(s.b, t.a, t.b, r2)
        || point_near(t.a, s.a, s.b, r2)
        || point_near(t.b, s.a, s.b, r2)
}

/// `p` is inside the ring (even-odd; a point on the boundary may count either way).
pub(crate) fn in_ring(p: Point2, ring: &[Point2]) -> bool {
    let n = ring.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        if (a.y.0 > p.y.0) != (b.y.0 > p.y.0) {
            // x of the edge at p.y, compared exactly: p.x < a.x + (p.y - a.y) (b.x - a.x) / (b.y - a.y).
            let lhs = (i128::from(p.x.0) - i128::from(a.x.0)) * (i128::from(b.y.0) - i128::from(a.y.0));
            let rhs = (i128::from(p.y.0) - i128::from(a.y.0)) * (i128::from(b.x.0) - i128::from(a.x.0));
            let below = b.y.0 > a.y.0;
            if (below && lhs < rhs) || (!below && lhs > rhs) {
                inside = !inside;
            }
        }
    }
    inside
}

impl Prepared {
    pub fn new(shape: &Shape) -> Prepared {
        let mut rings = Vec::new();
        let mut polys = Vec::new();
        for polygon in shape.polygons() {
            let first = rings.len();
            for contour in std::iter::once(polygon.outer()).chain(polygon.holes()) {
                rings.push((area_of(contour.points()), contour.clone()));
            }
            polys.push(first..rings.len());
        }
        let edges = rings.iter().map(|(_, ring)| ring.points().len()).sum();
        let bbox = rings
            .iter()
            .filter(|(_, ring)| !ring.points().is_empty())
            .map(|(area, _)| ((area.0, area.1), (area.2, area.3)))
            .reduce(|(lo, hi), (min, max)| {
                (
                    (lo.0.min(min.0), lo.1.min(min.1)),
                    (hi.0.max(max.0), hi.1.max(max.1)),
                )
            });
        let grid = bbox
            .filter(|_| edges > INDEXED)
            .and_then(|bbox| SegGrid::of(&rings, bbox));
        let around = (rings.len() > MANY_RINGS).then(|| Near::of(rings.iter().map(|(area, _)| *area)));
        Prepared {
            rings,
            polys,
            edges,
            bbox,
            grid,
            around,
        }
    }

    /// The segments whose box comes within `r` of the box `(min, max)`; `f` returns `true` to stop.
    fn near_box(&self, min: (i64, i64), max: (i64, i64), r: i64, f: &mut dyn FnMut(&Seg) -> bool) -> bool {
        let (min, max) = ((min.0 - r, min.1 - r), (max.0 + r, max.1 + r));
        let hit = |s: &Seg| s.max.0 >= min.0 && s.min.0 <= max.0 && s.max.1 >= min.1 && s.min.1 <= max.1;
        match &self.grid {
            None => self
                .rings
                .iter()
                .flat_map(|(_, ring)| edges_of(ring.points()))
                .any(|s| hit(&s) && f(&s)),
            // A segment in several cells is tested once per cell: harmless, the answer is the same.
            Some(grid) => grid.cells(min, max).any(|cell| {
                grid.edges_in(cell).iter().any(|&(ring, k)| {
                    let s = edge_at(self.rings[ring as usize].1.points(), k as usize);
                    hit(&s) && f(&s)
                })
            }),
        }
    }

    /// The outer ring of each polygon.
    fn outers(&self) -> impl Iterator<Item = &[Point2]> {
        self.polys.iter().map(|rings| self.rings[rings.start].1.points())
    }

    /// `p` lies in the shape's copper (inside an outer ring and none of its holes).
    fn covers(&self, p: Point2) -> bool {
        let within = |(area, ring): &(Area, Contour)| {
            (area.0..=area.2).contains(&p.x.0)
                && (area.1..=area.3).contains(&p.y.0)
                && in_ring(p, ring.points())
        };
        let Some(around) = &self.around else {
            return self.polys.iter().any(|rings| {
                let rings = &self.rings[rings.clone()];
                rings.first().is_some_and(within) && !rings[1..].iter().any(within)
            });
        };
        let mut near = around.all(point(p));
        near.retain(|i| within(&self.rings[*i]));
        // An outer ring that has no hole of its own polygon right behind it among those around `p`.
        near.iter().enumerate().any(|(k, i)| {
            let polygon = self.polys.partition_point(|rings| rings.end <= *i);
            let rings = &self.polys[polygon];
            rings.start == *i && near.get(k + 1).is_none_or(|next| *next >= rings.end)
        })
    }

    /// The key of all that a shape within `area` can meet of this one: the edges in the box and whether the
    /// copper is at `at`, a point in it. `None` for a small shape, whose own key says as much.
    pub(crate) fn key_near(&self, area: Area, at: Point2) -> Option<u128> {
        self.grid.as_ref()?;
        let mut edges = Vec::new();
        self.near_box((area.0, area.1), (area.2, area.3), 0, &mut |s| {
            edges.push((s.a, s.b));
            false
        });
        // An edge through several cells comes several times.
        edges.sort_unstable();
        edges.dedup();
        Some(key_of(&(edges, self.covers(at))))
    }

    /// Every point of one shape is at least `gap` from every point of the other (they neither overlap nor
    /// come closer). Exact for the shapes' polygons; an empty shape is apart from everything.
    pub fn apart(&self, other: &Prepared, gap: Nm) -> bool {
        let (Some((alo, ahi)), Some((blo, bhi))) = (self.bbox, other.bbox) else {
            return true;
        };
        let g = gap.0.max(0);
        if alo.0 - bhi.0 >= g || blo.0 - ahi.0 >= g || alo.1 - bhi.1 >= g || blo.1 - ahi.1 >= g {
            return true;
        }
        let r2 = i128::from(g) * i128::from(g);
        let (small, big) = if self.edges <= other.edges {
            (self, other)
        } else {
            (other, self)
        };
        let (lo, hi) = big.bbox.unwrap_or((blo, bhi));
        let near = small.near_box(lo, hi, g, &mut |s| {
            big.near_box(s.min, s.max, g, &mut |t| segs_near(s, t, r2))
        });
        if near {
            return false;
        }
        // No edges come close: each polygon lies wholly inside or outside the other shape's copper.
        let inside =
            |a: &Prepared, b: &Prepared| a.outers().filter_map(|outer| outer.first()).any(|p| b.covers(*p));
        !(inside(self, other) || inside(other, self))
    }
}

impl Prepared {
    /// Some edge of one shape crosses an edge of the other properly (each through the other's interior),
    /// so the shapes' interiors overlap. `false` decides nothing.
    pub fn crosses(&self, other: &Prepared) -> bool {
        let (small, big) = if self.edges <= other.edges {
            (self, other)
        } else {
            (other, self)
        };
        let Some((lo, hi)) = big.bbox else { return false };
        small.near_box(lo, hi, 0, &mut |s| {
            big.near_box(s.min, s.max, 0, &mut |t| {
                let (d1, d2) = (orient(t.a, t.b, s.a), orient(t.a, t.b, s.b));
                let (d3, d4) = (orient(s.a, s.b, t.a), orient(s.a, s.b, t.b));
                d1 * d2 < 0 && d3 * d4 < 0
            })
        })
    }
}

impl Prepared {
    /// `p` is in the copper, [`DEEP`] away from every edge.
    fn has_deep(&self, p: Point2) -> bool {
        let at = (p.x.0, p.y.0);
        let r2 = i128::from(DEEP) * i128::from(DEEP);
        !self.near_box(at, at, DEEP, &mut |s| point_near(p, s.a, s.b, r2)) && self.covers(p)
    }

    /// There is a spot in the copper of both, some nanometers away from every edge: the shapes overlap, and still do when
    /// either is made anew with corners rounded to whole nanometers. `false` decides nothing: only spots beside corners and
    /// crossings are looked at.
    pub fn share_a_spot(&self, other: &Prepared) -> bool {
        let (small, big) = if self.edges <= other.edges {
            (self, other)
        } else {
            (other, self)
        };
        let Some((lo, hi)) = big.bbox else { return false };
        let shared = |p: Point2| small.has_deep(p) && big.has_deep(p);
        let beside_crossing = |s: &Seg, t: &Seg| {
            let (of_s, of_t, between) = (minus(s.b, s.a), minus(t.b, t.a), minus(t.a, s.a));
            let turn = of_s.0 * of_t.1 - of_s.1 * of_t.0;
            if turn == 0.0 {
                return false;
            }
            let along = (between.0 * of_t.1 - between.1 * of_t.0) / turn;
            if !(0.0..=1.0).contains(&along) {
                return false;
            }
            let at = (s.a.x.0 as f64 + along * of_s.0, s.a.y.0 as f64 + along * of_s.1);
            let back = |(x, y): (f64, f64)| (-x, -y);
            [
                (of_s, of_t),
                (of_s, back(of_t)),
                (back(of_s), of_t),
                (back(of_s), back(of_t)),
            ]
            .into_iter()
            .any(|(u, v)| shared(aside(at, u, v)))
        };
        let beside_corner = |of: &Prepared| {
            of.rings.iter().any(|(_, ring)| {
                let ring = ring.points();
                let n = ring.len();
                (0..n).any(|i| {
                    let (before, p, after) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
                    let at = (p.x.0 as f64, p.y.0 as f64);
                    shared(aside(at, minus(before, p), minus(after, p)))
                        || shared(aside(at, minus(p, before), minus(p, after)))
                })
            })
        };
        small.near_box(lo, hi, 0, &mut |s| {
            big.near_box(s.min, s.max, 0, &mut |t| beside_crossing(s, t))
        }) || beside_corner(small)
            || (big.grid.is_none() && beside_corner(big))
    }
    /// Some corner of this shape lies in the copper of `other`, away from its edges, so the shapes overlap. `false`
    /// decides nothing.
    fn reaches_into(&self, other: &Prepared) -> bool {
        let deep = |p: &Point2| {
            let at = (p.x.0, p.y.0);
            !other.near_box(at, at, 2, &mut |s| point_near(*p, s.a, s.b, 4)) && other.covers(*p)
        };
        self.outers().flatten().any(deep)
    }

    /// Whether the shapes' copper overlaps or touches, decided exactly where their edges keep 2 nm apart (no), cross
    /// properly or where one reaches into the other (yes); `None` leaves it to the polygon booleans.
    pub fn touching(&self, other: &Prepared) -> Option<bool> {
        if self.apart(other, Nm(2)) {
            return Some(false);
        }
        let (small, big) = if self.edges <= other.edges {
            (self, other)
        } else {
            (other, self)
        };
        (small.crosses(big) || small.reaches_into(big)).then_some(true)
    }
}

/// The point of the segment `s` nearest to `p`, rounded to the nanometre.
fn nearest_on(p: Point2, s: &Seg) -> Point2 {
    let (abx, aby) = sub(s.b, s.a);
    let (apx, apy) = sub(p, s.a);
    let len = abx * abx + aby * aby;
    if len == 0 {
        return s.a;
    }
    let t = (apx * abx + apy * aby).clamp(0, len);
    let at = |v: Nm, d: i128| Nm(v.0 + i64::try_from((2 * d * t + len).div_euclid(2 * len)).unwrap_or(0));
    Point2::new(at(s.a.x, abx), at(s.a.y, aby))
}

impl Prepared {
    /// The segment `a b`, which has no area.
    pub fn line(a: Point2, b: Point2) -> Prepared {
        let ring = Contour::open(&[a, b]);
        let area = area_of(ring.points());
        Prepared {
            rings: vec![(area, ring)],
            polys: Vec::new(),
            edges: 2,
            bbox: Some(((area.0, area.1), (area.2, area.3))),
            grid: None,
            around: None,
        }
    }
}
/// How far two points are from each other, rounded down.
pub fn length_between(a: Point2, b: Point2) -> i64 {
    let (dx, dy) = sub(a, b);
    let square = (dx * dx + dy * dy).unsigned_abs();
    i64::try_from(square.isqrt()).unwrap_or(i64::MAX)
}

impl Prepared {
    /// The point of the copper nearest to `p`, if it is closer than `within`.
    pub fn nearest(&self, p: Point2, within: i64) -> Option<Point2> {
        if self.covers(p) {
            return Some(p);
        }
        let at = (p.x.0, p.y.0);
        let mut best = (within, None);
        self.near_box(at, at, within, &mut |s| {
            let q = nearest_on(p, s);
            let d = length_between(p, q);
            if d < best.0 {
                best = (d, Some(q));
            }
            false
        });
        best.1
    }

    /// The two points where the shapes come closest, if that is closer than `within`; twice the same where they meet.
    pub fn closest(&self, other: &Prepared, within: i64) -> Option<(Point2, Point2)> {
        let turned = self.edges > other.edges;
        let (small, big) = if turned { (other, self) } else { (self, other) };
        let (lo, hi) = big.bbox?;
        let mut best: (i64, Option<(Point2, Point2)>) = (within, None);
        small.near_box(lo, hi, within, &mut |s| {
            let reach = best.0;
            big.near_box(s.min, s.max, reach, &mut |t| {
                if segs_near(s, t, 1) {
                    let on = [(s.a, t), (s.b, t)]
                        .into_iter()
                        .find(|(p, t)| nearest_on(*p, t) == *p);
                    let at = on.map_or_else(|| crossing(s, t), |(p, _)| p);
                    best = (0, Some((at, at)));
                    return true;
                }
                let ends = [
                    (s.a, nearest_on(s.a, t)),
                    (s.b, nearest_on(s.b, t)),
                    (nearest_on(t.a, s), t.a),
                    (nearest_on(t.b, s), t.b),
                ];
                for (p, q) in ends {
                    let d = length_between(p, q);
                    if d < best.0 {
                        best = (d, Some((p, q)));
                    }
                }
                false
            })
        });
        if best.0 > 0 {
            // One may lie wholly inside the other.
            let first = |a: &Prepared, b: &Prepared| {
                let mut starts = a.outers().filter_map(|outer| outer.first().copied());
                starts.find(|p| b.covers(*p))
            };
            if let Some(p) = first(small, big).or_else(|| first(big, small)) {
                return Some((p, p));
            }
        }
        best.1.map(|(p, q)| if turned { (q, p) } else { (p, q) })
    }

    /// Whether the segment `a b` goes through an edge of the shape, which touching one is not.
    fn is_cut_by(&self, a: Point2, b: Point2) -> bool {
        let s = seg(a, b);
        self.near_box(s.min, s.max, 0, &mut |t| {
            let (d1, d2) = (orient(t.a, t.b, s.a), orient(t.a, t.b, s.b));
            let (d3, d4) = (orient(s.a, s.b, t.a), orient(s.a, s.b, t.b));
            d1 * d2 < 0 && d3 * d4 < 0
        })
    }

    /// Whether the straight way from `a` to `b` stays on the shape. Along an edge it does.
    pub fn joins(&self, a: Point2, b: Point2) -> bool {
        if self.is_cut_by(a, b) {
            return false;
        }
        let middle = Point2::new(Nm(a.x.0 + (b.x.0 - a.x.0) / 2), Nm(a.y.0 + (b.y.0 - a.y.0) / 2));
        let at = (middle.x.0, middle.y.0);
        self.near_box(at, at, 2, &mut |s| point_near(middle, s.a, s.b, 4)) || self.covers(middle)
    }

    /// Calls `f` with the edges closer than `within` to the box around `a` and `b`.
    pub fn edges_near(&self, a: Point2, b: Point2, within: i64, f: &mut dyn FnMut(Point2, Point2)) {
        let s = seg(a, b);
        self.near_box(s.min, s.max, within, &mut |t| {
            f(t.a, t.b);
            false
        });
    }
}

/// Where two segments that cross do, to the nanometre.
fn crossing(s: &Seg, t: &Seg) -> Point2 {
    let ((sx, sy), (tx, ty), (dx, dy)) = (sub(s.b, s.a), sub(t.b, t.a), sub(t.a, s.a));
    let turn = sx * ty - sy * tx;
    if turn == 0 {
        return s.a;
    }
    let along = dx * ty - dy * tx;
    let at = |v: Nm, d: i128| Nm(v.0 + i64::try_from(d * along / turn).unwrap_or(0));
    Point2::new(at(s.a.x, sx), at(s.a.y, sy))
}
/// [`Prepared::touching`] of two shapes prepared once.
pub fn touching(a: &Shape, b: &Shape) -> Option<bool> {
    Prepared::new(a).touching(&Prepared::new(b))
}
/// [`Prepared::apart`] of two shapes prepared once.
pub fn apart(a: &Shape, b: &Shape, gap: Nm) -> bool {
    Prepared::new(a).apart(&Prepared::new(b), gap)
}
