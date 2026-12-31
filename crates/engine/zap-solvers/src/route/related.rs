//! What relations of tracks ask of a route beyond its clearances: [`Related`], part of a request, and [`Bars`], the same
//! as cells of the grid. Everything is about the centre line, as the relations are judged on it.

use zap_base::num::{Nm, Point2, Vec2};

use crate::route::geom::{asked_of, group_of, segs_cross};
use crate::route::memo::key_of;
use crate::route::raster::Raster;
use crate::route::search::DIRS;
use crate::route::{Problem, Request, Route, Shape};

/// What rounding may take from a distance.
const ROUNDING: i64 = 2;

/// One relation that a route keeps.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Limit {
    /// The relation in one line, for whoever reads why there is no route.
    pub said: String,
    pub keeps: Keeps,
}

/// Where a centre line may run. Layers do not count.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Keeps {
    /// At least `gap` from each shape.
    Off { shapes: Vec<Shape>, gap: Nm },
    /// Not across these segments. It may end on one.
    Uncrossed(Vec<(Point2, Point2)>),
    /// Inside or outside the contours (even-odd), at least `gap` from them.
    Region {
        rings: Vec<Vec<Point2>>,
        gap: Nm,
        outside: bool,
    },
}

/// A track that will run beside the route.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Beside {
    /// From centre line to centre line, positive to the left of the direction of the route.
    pub left: Nm,
    pub half_width: Nm,
    pub clearance: Nm,
    pub nets: Vec<String>,
}

/// A way to lead a route so that others can run beside all of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lead {
    /// The directions it leaves its start and arrives at its end in, a million long.
    pub leaves: Vec2,
    pub arrives: Vec2,
    pub beside: Vec<Beside>,
}

/// A line that a route runs on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Along {
    pub said: String,
    pub line: Vec<Point2>,
    /// The route may run elsewhere between its ends and the line.
    pub joined: bool,
    /// How far the line may be made longer.
    pub reach: Nm,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Related {
    pub limits: Vec<Limit>,
    /// Tracks that need room beside the route in its direction.
    pub beside: Vec<Beside>,
    /// In the order they are tried.
    pub leads: Vec<Lead>,
    pub along: Option<Along>,
}

impl Related {
    pub fn is_empty(&self) -> bool {
        *self == Related::default()
    }
}

/// The parity of the contours around `p`.
fn is_in(p: Point2, rings: &[Vec<Point2>]) -> bool {
    let around = rings.iter().filter(|r| crate::route::point_in_polygon(p, r));
    around.count() % 2 == 1
}

fn sides(ring: &[Point2]) -> impl Iterator<Item = Shape> + '_ {
    let next = ring.iter().cycle().skip(1);
    ring.iter().zip(next).map(|(a, b)| Shape::Segment {
        a: *a,
        b: *b,
        half_width: Nm::ZERO,
    })
}

impl Limit {
    /// Whether the route keeps it, measured and not on the grid.
    pub fn is_kept(&self, route: &Route) -> bool {
        let mut segments = route.pieces.iter().flat_map(|p| p.points.windows(2));
        let near = |shape: &Shape, w: &[Point2], gap: Nm| {
            shape.segment_within(w[0], w[1], Nm((gap.0 - ROUNDING).max(0)))
        };
        match &self.keeps {
            Keeps::Off { shapes, gap } => segments.all(|w| !shapes.iter().any(|s| near(s, w, *gap))),
            Keeps::Uncrossed(lines) => {
                segments.all(|w| !lines.iter().any(|(a, b)| segs_cross(w[0], w[1], *a, *b)))
            }
            Keeps::Region { rings, gap, outside } => segments.all(|w| {
                is_in(w[0], rings) != *outside
                    && !rings.iter().flat_map(|r| sides(r)).any(|s| near(&s, w, *gap))
            }),
        }
    }

    /// Marks the cells whose centre a route may not go through. Between two free cells it keeps the limit as well.
    fn bar(&self, raster: &Raster, barred: &mut [bool]) {
        let mut near = |shape: &Shape, gap: Nm| {
            let r = Nm(gap.0 + super::grid::margin(gap.0, raster.pitch));
            raster.each_cell_within(shape, r, |c| barred[c] = true);
        };
        match &self.keeps {
            Keeps::Off { shapes, gap } => shapes.iter().for_each(|s| near(s, *gap)),
            // A step is at most 1.42 pitches long: one of its ends is this near to what it crosses.
            Keeps::Uncrossed(lines) => {
                for (a, b) in lines {
                    let line = Shape::Segment {
                        a: *a,
                        b: *b,
                        half_width: Nm::ZERO,
                    };
                    raster.each_cell_within(&line, Nm(raster.pitch * 3 / 4), |c| barred[c] = true);
                }
            }
            Keeps::Region { rings, gap, outside } => {
                rings.iter().flat_map(|r| sides(r)).for_each(|s| near(&s, *gap));
                let mut within = vec![false; raster.cells()];
                for ring in rings {
                    for (cell, out) in within.iter_mut().zip(raster.outside(ring)) {
                        *cell ^= !out;
                    }
                }
                for (cell, within) in barred.iter_mut().zip(within) {
                    *cell |= within == *outside;
                }
            }
        }
    }
}

/// The room of a track beside a route: where it would be for each direction of a step, and the cells it may not be on.
struct Lane {
    taken: Vec<Vec<bool>>,
    steps: [(i64, i64); 8],
}

/// What [`Related`] says about the cells of a grid.
#[derive(Default)]
pub(crate) struct Bars {
    barred: Vec<bool>,
    lanes: Vec<Lane>,
    /// Of all of it, for the key of a search.
    pub key: u128,
}

impl Bars {
    pub fn of(raster: &Raster, problem: &Problem<'_>, r: &Request) -> Bars {
        let related = &r.related;
        if related.limits.is_empty() && related.beside.is_empty() {
            return Bars::default();
        }
        let mut barred = vec![false; raster.cells()];
        for limit in &related.limits {
            limit.bar(raster, &mut barred);
        }
        let lanes: Vec<Lane> = related
            .beside
            .iter()
            .map(|b| Lane::of(raster, problem, r, b))
            .collect();
        let taken: Vec<&Vec<Vec<bool>>> = lanes.iter().map(|l| &l.taken).collect();
        let steps: Vec<_> = lanes.iter().map(|l| l.steps).collect();
        let key = key_of(&(&barred, taken, steps));
        Bars { barred, lanes, key }
    }

    /// Whether a route with these ends may not be on `cell` of layer `l` while it runs in the direction `dir`.
    pub fn stops(&self, raster: &Raster, l: usize, cell: usize, dir: usize, ends: [usize; 2]) -> bool {
        if !ends.contains(&cell) && self.barred.get(cell).copied().unwrap_or(false) {
            return true;
        }
        if self.lanes.is_empty() || ends.iter().any(|e| raster.by_end(cell, *e)) {
            return false;
        }
        let (i, j) = raster.ij(cell);
        self.lanes.iter().any(|lane| {
            let (di, dj) = lane.steps[dir % 8];
            raster.cell(i + di, j + dj).is_none_or(|c| lane.taken[l][c])
        })
    }
}

impl Lane {
    fn of(raster: &Raster, problem: &Problem<'_>, r: &Request, b: &Beside) -> Lane {
        let around = |gap: Nm| {
            let r = b.half_width.0 + gap.0;
            // Where the track is beside a cell is rounded to a cell.
            Nm(r + super::grid::margin(r, raster.pitch) + raster.pitch)
        };
        let mut off = raster.outside(problem.edge.outline);
        for cutout in problem.edge.cutouts {
            for (off, out) in off.iter_mut().zip(raster.outside(cutout)) {
                *off |= !out;
            }
        }
        for (a, b) in problem.edge.sides() {
            let side = Shape::Segment {
                a,
                b,
                half_width: Nm::ZERO,
            };
            raster.each_cell_within(&side, around(problem.edge.clearance), |c| off[c] = true);
        }
        let mut taken = vec![off; raster.layers.len()];
        let group = group_of(problem.distances, &b.nets);
        for o in problem.obstacles.iter().filter(|o| o.stops_tracks()) {
            let own = |net: &String| b.nets.contains(net) || r.nets.contains(net);
            let Ok(l) = raster.layers.binary_search(&o.layer) else {
                continue;
            };
            if o.net.as_ref().is_some_and(own) {
                continue;
            }
            let asked = asked_of(problem.distances, group, o).widest();
            let gap = b.clearance.max(o.clearance).max(asked);
            raster.each_cell_within(&o.shape, around(gap), |c| taken[l][c] = true);
        }
        let steps = DIRS.map(|(dx, dy)| {
            let long = if dx * dy == 0 {
                1.0
            } else {
                std::f64::consts::SQRT_2
            };
            let cells = b.left.0 as f64 / raster.pitch as f64 / long;
            let on = |v: i64| zap_base::num::round::round_f64_to_i64(v as f64 * cells).unwrap_or(0);
            (on(-dy), on(dx))
        });
        Lane { taken, steps }
    }
}

/// The index of the direction from one cell to another on one line of the grid.
pub(crate) fn direction(step: (i64, i64)) -> usize {
    let step = (step.0.signum(), step.1.signum());
    DIRS.iter().position(|d| *d == step).unwrap_or(0)
}
