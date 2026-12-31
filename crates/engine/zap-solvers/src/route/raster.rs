//! The board as cells: which cells a copper disc of a given radius may sit on (per layer, per net), and how
//! many other routes it would touch there. This is the router's spatial index: every obstacle is
//! rasterized once per radius class, so a search step is an array lookup, not a geometry test.
//!
//! A cell's *owner* in a class says what keeps a disc of the class's radius off it: nothing ([`FREE`]),
//! copper of no net, two nets or the board edge ([`HARD`]), the copper of one net (that net's id + 1), or
//! the copper of several nets ([`MULTI`], the nets in [`Class::multi`]). A request may use a cell whose
//! blocking copper is all on its own nets.

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};

use zap_geom::board::distances::{Distances, Group, Surface};
use zap_geom::board::zones::TOLERANCE;

use crate::route::geom::asked_of;
use crate::route::{END, Edge, Obstacle, Shape, ViaArea};

pub(crate) const FREE: u32 = 0;
pub(crate) const HARD: u32 = u32::MAX;
pub(crate) const MULTI: u32 = u32::MAX - 1;

/// What a disc's centre stays away from: `copper` from the copper of others, `edge` from the edge of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Radius {
    pub copper: i64,
    pub edge: i64,
    /// The clearance in `copper`: copper that asks for more is kept away from by that much more.
    pub clearance: i64,
    /// The nets of the route by what voltages ask of them.
    pub group: Group,
}

impl Radius {
    fn from(&self, clearance: Nm) -> Nm {
        Nm(self.copper + (clearance.0 - self.clearance).max(0))
    }
}
/// One radius: the copper disc of a track (half its width plus its clearance, plus a margin for the
/// steps between cell centres) or of a via (its radius plus the clearance).
pub(crate) struct Class {
    pub radius: Radius,
    /// `[layer][cell]`, see the module documentation.
    pub owner: Vec<Vec<u32>>,
    pub multi: BTreeMap<(usize, usize), Vec<u32>>,
    /// `[layer][cell]`: how many routed groups (other than the one being routed) a disc there would touch.
    pub occ: Vec<Vec<u16>>,
}

/// How far the centre of a via stays from what no via may touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ViaKeepout {
    pub pads: i64,
    pub areas: i64,
}

pub(crate) struct Raster {
    pub x0: i64,
    pub y0: i64,
    pub pitch: i64,
    pub nx: usize,
    pub ny: usize,
    /// The caller's layer ids, sorted; the router works with their indices.
    pub layers: Vec<usize>,
    pub classes: Vec<Class>,
    /// Cells where a via would touch a pad (of any net) or an area without vias.
    pub no_via: Vec<bool>,
    /// Which part of the board a cell is in, for the vias there: 0, or one more than the index among the areas with
    /// vias of their own.
    pub area: Vec<u8>,
    /// Disc offsets by squared radius in cells, cached.
    discs: BTreeMap<i64, Vec<(i32, i32)>>,
}

/// The grid frame over the outline's bounding box: the first cell centre on a multiple of the pitch and
/// the cell counts.
pub(crate) fn frame(outline: &[Point2], pitch: i64) -> Option<(i64, i64, u64, u64)> {
    let min_x = outline.iter().map(|p| p.x.0).min()?;
    let min_y = outline.iter().map(|p| p.y.0).min()?;
    let max_x = outline.iter().map(|p| p.x.0).max()?;
    let max_y = outline.iter().map(|p| p.y.0).max()?;
    let up = |v: i64| v.div_euclid(pitch) * pitch + if v.rem_euclid(pitch) == 0 { 0 } else { pitch };
    let (x0, y0) = (up(min_x), up(min_y));
    let nx = u64::try_from((max_x - x0).div_euclid(pitch) + 1).unwrap_or(0);
    let ny = u64::try_from((max_y - y0).div_euclid(pitch) + 1).unwrap_or(0);
    Some((x0, y0, nx, ny))
}

impl Raster {
    /// Rasterizes the edge and the obstacles on `layers` for every radius in `radii` (sorted, unique).
    /// `net_id` maps an obstacle's net to its id; `via_keepout` is how far a via's centre stays from pads and
    /// from areas without vias.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        edge: &Edge<'_>,
        obstacles: &[Obstacle],
        areas: &[&ViaArea],
        (x0, y0, nx, ny): (i64, i64, usize, usize),
        pitch: i64,
        layers: Vec<usize>,
        radii: &[Radius],
        net_id: &dyn Fn(&str) -> Option<u32>,
        via_keepout: Option<ViaKeepout>,
        distances: Option<&Distances>,
        mut memo: Option<&mut crate::route::Memo>,
    ) -> Raster {
        let cells = nx * ny;
        let nl = layers.len();
        let mut raster = Raster {
            x0,
            y0,
            pitch,
            nx,
            ny,
            layers,
            classes: radii
                .iter()
                .map(|r| Class {
                    radius: *r,
                    owner: vec![vec![FREE; cells]; nl],
                    multi: BTreeMap::new(),
                    occ: vec![vec![0; cells]; nl],
                })
                .collect(),
            no_via: vec![false; if via_keepout.is_some() { cells } else { 0 }],
            area: vec![0; cells],
            discs: BTreeMap::new(),
        };
        let mut outside = raster.outside(edge.outline);
        for cutout in edge.cutouts {
            for (out, beside) in outside.iter_mut().zip(raster.outside(cutout)) {
                *out |= !beside;
            }
        }
        let sides: Vec<Shape> = edge
            .sides()
            .map(|(a, b)| Shape::Segment {
                a,
                b,
                half_width: Nm::ZERO,
            })
            .collect();
        for (k, radius) in radii.iter().enumerate() {
            let mut hard = outside.clone();
            for side in &sides {
                raster.each_cell_within(side, Nm(radius.edge), |c| hard[c] = true);
            }
            for layer in &mut raster.classes[k].owner {
                for (o, h) in layer.iter_mut().zip(&hard) {
                    if *h {
                        *o = HARD;
                    }
                }
            }
        }
        for (area, number) in areas.iter().zip(1u8..) {
            for piece in area.pieces.iter() {
                let inside =
                    raster.cells_within(&Shape::Polygon(piece.clone()), Nm::ZERO, memo.as_deref_mut());
                for c in inside {
                    if raster.area[c] == 0 {
                        raster.area[c] = number;
                    }
                }
            }
        }
        for obstacle in obstacles {
            if obstacle.vias_only {
                if let Some(keep) = via_keepout {
                    let hits = raster.cells_within(&obstacle.shape, Nm(keep.areas), memo.as_deref_mut());
                    for c in hits {
                        raster.no_via[c] = true;
                    }
                }
                continue;
            }
            let Ok(l) = raster.layers.binary_search(&obstacle.layer) else {
                continue;
            };
            let net = obstacle.net.as_deref().and_then(net_id);
            for (k, radius) in radii.iter().enumerate() {
                let asked = asked_of(distances, radius.group, obstacle);
                let clearance = obstacle.clearance.max(asked.straight);
                let mut hits =
                    raster.cells_within(&obstacle.shape, radius.from(clearance), memo.as_deref_mut());
                if asked.surface > clearance && asked.surface.0 > radius.clearance {
                    let surface = distances.and_then(|d| d.surface(asked.groove));
                    hits.extend(raster.creeping(obstacle, radius.from(asked.surface), surface));
                }
                let class = &mut raster.classes[k];
                for c in hits {
                    mark(class, l, c, net);
                }
            }
            if let (Some(keep), true) = (via_keepout, obstacle.pad) {
                let hits = raster.cells_within(&obstacle.shape, Nm(keep.pads), memo.as_deref_mut());
                for c in hits {
                    raster.no_via[c] = true;
                }
            }
        }
        raster
    }

    pub fn cells(&self) -> usize {
        self.nx * self.ny
    }

    pub fn center(&self, cell: usize) -> Point2 {
        let (i, j) = self.ij(cell);
        Point2::new(Nm(self.x0 + i * self.pitch), Nm(self.y0 + j * self.pitch))
    }

    /// Whether two cells are no farther apart than a route may be too close to other copper at its ends.
    pub fn by_end(&self, cell: usize, end: usize) -> bool {
        let (a, b) = (self.center(cell), self.center(end));
        let (dx, dy) = (i128::from(a.x.0 - b.x.0), i128::from(a.y.0 - b.y.0));
        dx * dx + dy * dy <= i128::from(END.0) * i128::from(END.0)
    }
    pub fn ij(&self, cell: usize) -> (i64, i64) {
        (
            i64::try_from(cell % self.nx).unwrap_or(0),
            i64::try_from(cell / self.nx).unwrap_or(0),
        )
    }

    /// The cell at grid coordinates `(i, j)`, if on the grid.
    pub fn cell(&self, i: i64, j: i64) -> Option<usize> {
        let (i, j) = (usize::try_from(i).ok()?, usize::try_from(j).ok()?);
        (i < self.nx && j < self.ny).then_some(j * self.nx + i)
    }

    /// The cell nearest `p`, if it is on the grid.
    pub fn cell_of(&self, p: Point2) -> Option<usize> {
        let round = |v: i64, o: i64| (v - o + self.pitch / 2).div_euclid(self.pitch);
        self.cell(round(p.x.0, self.x0), round(p.y.0, self.y0))
    }

    /// The cells closer to the obstacle than `r` along the surface of the board: not those behind a slot.
    fn creeping(&self, obstacle: &Obstacle, r: Nm, surface: Option<&Surface>) -> Vec<usize> {
        let mut hits = Vec::new();
        self.each_cell_within(&obstacle.shape, r, |c| hits.push(c));
        let Some(surface) = surface else { return hits };
        let Some((lo, hi)) = obstacle.shape.bounds(r) else {
            return hits;
        };
        if surface.is_whole(lo, hi) {
            return hits;
        }
        let from = obstacle.shape.prepared();
        // A flattened arc lies inside the true one.
        let within = r.0 + TOLERANCE.0;
        let reach = surface.reach(&from, within);
        hits.retain(|c| reach.is_within(self.center(*c), within));
        hits
    }

    /// The cells of [`Raster::each_cell_within`], kept in `memo` by the shape, the radius and the frame.
    fn cells_within(&self, shape: &Shape, r: Nm, memo: Option<&mut crate::route::Memo>) -> Vec<usize> {
        let Some(memo) = memo else {
            let mut hits = Vec::new();
            self.each_cell_within(shape, r, |c| hits.push(c));
            return hits;
        };
        let key = crate::route::memo::key_of(&(shape, r.0, self.x0, self.y0, self.nx, self.ny, self.pitch));
        if let Some(hits) = memo.cells(key) {
            return hits.to_vec();
        }
        let mut hits = Vec::new();
        self.each_cell_within(shape, r, |c| hits.push(c));
        memo.put_cells(key, hits.clone());
        hits
    }

    /// Calls `f` with every cell whose centre is closer than `r` to `shape`.
    pub fn each_cell_within(&self, shape: &Shape, r: Nm, mut f: impl FnMut(usize)) {
        let Some((lo, hi)) = shape.bounds(r) else { return };
        let fl = |v: i64, o: i64| (v - o).div_euclid(self.pitch);
        let ce = |v: i64, o: i64| (v - o + self.pitch - 1).div_euclid(self.pitch);
        let nx = i64::try_from(self.nx).unwrap_or(i64::MAX);
        let ny = i64::try_from(self.ny).unwrap_or(i64::MAX);
        let (i0, i1) = (fl(lo.x.0, self.x0).max(0), ce(hi.x.0, self.x0).min(nx - 1));
        let (j0, j1) = (fl(lo.y.0, self.y0).max(0), ce(hi.y.0, self.y0).min(ny - 1));
        for j in j0..=j1 {
            for i in i0..=i1 {
                let Some(c) = self.cell(i, j) else { continue };
                if shape.within(self.center(c), r) {
                    f(c);
                }
            }
        }
    }

    /// Cells outside the outline: per row, the cells left of an even number of edge crossings (the even-odd
    /// rule of `point_in_polygon`, crossings rounded to whole nanometres; cells that close to the edge are
    /// blocked by the edge distance anyway).
    pub fn outside(&self, outline: &[Point2]) -> Vec<bool> {
        let n = outline.len();
        let mut out = vec![false; self.cells()];
        for j in 0..self.ny {
            let y = i128::from(self.center(j * self.nx).y.0);
            let mut xs: Vec<i128> = Vec::new();
            for k in 0..n {
                let (a, b) = (outline[k], outline[(k + 1) % n]);
                let (ay, by) = (i128::from(a.y.0), i128::from(b.y.0));
                if (ay > y) != (by > y) {
                    let (ax, bx) = (i128::from(a.x.0), i128::from(b.x.0));
                    xs.push(ax + (bx - ax) * (y - ay) / (by - ay));
                }
            }
            xs.sort_unstable();
            let mut crossed = 0;
            for i in 0..self.nx {
                let x = i128::from(self.center(j * self.nx + i).x.0);
                while crossed < xs.len() && xs[crossed] <= x {
                    crossed += 1;
                }
                if crossed % 2 == 0 {
                    out[j * self.nx + i] = true;
                }
            }
        }
        out
    }

    /// Whether a request of the (sorted) `nets` may put its disc of class `k` on `cell` of layer `l`.
    pub fn passable(&self, k: usize, l: usize, cell: usize, nets: &[u32]) -> bool {
        let class = &self.classes[k];
        match class.owner[l][cell] {
            FREE => true,
            HARD => false,
            MULTI => class
                .multi
                .get(&(l, cell))
                .is_some_and(|m| m.iter().all(|n| nets.binary_search(n).is_ok())),
            o => nets.binary_search(&(o - 1)).is_ok(),
        }
    }

    /// The offsets `(di, dj)` of the cells closer than `radius` to a cell centre.
    pub fn disc(&mut self, radius: i64) -> &[(i32, i32)] {
        let pitch = self.pitch;
        self.discs.entry(radius).or_insert_with(|| {
            let r2 = i128::from(radius) * i128::from(radius);
            let p2 = i128::from(pitch) * i128::from(pitch);
            let reach = i32::try_from(radius / pitch + 1).unwrap_or(i32::MAX / 4);
            let mut out = Vec::new();
            for dj in -reach..=reach {
                for di in -reach..=reach {
                    let d2 = (i128::from(di) * i128::from(di) + i128::from(dj) * i128::from(dj)) * p2;
                    if d2 < r2 {
                        out.push((di, dj));
                    }
                }
            }
            out
        })
    }
}

fn mark(class: &mut Class, l: usize, c: usize, net: Option<u32>) {
    let o = &mut class.owner[l][c];
    let Some(n) = net else {
        *o = HARD;
        return;
    };
    match *o {
        FREE => *o = n + 1,
        HARD => {}
        MULTI => {
            let m = class.multi.entry((l, c)).or_default();
            if let Err(at) = m.binary_search(&n) {
                m.insert(at, n);
            }
        }
        x if x == n + 1 => {}
        x => {
            *o = MULTI;
            let mut m = vec![x - 1, n];
            m.sort_unstable();
            class.multi.insert((l, c), m);
        }
    }
}
