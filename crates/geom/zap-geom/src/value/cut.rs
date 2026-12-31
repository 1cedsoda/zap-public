//! What is left of a curve outside of areas.

use zap_base::num::Point2;

use super::outline::{Piece, delta, gap};
use super::{Curve, GeomError, Region, snap};

/// A line of the curve, and the parts of it that stay.
struct Edge {
    from: Point2,
    to: Point2,
}

impl Edge {
    /// How far along the edge a point lies, as a multiple of its length squared.
    fn along(&self, p: Point2) -> i128 {
        let (d, v) = (delta(self.from, self.to), delta(self.from, p));
        d.0 * v.0 + d.1 * v.1
    }

    /// Where a line of an outline meets this one. Between lines along the axes the point is exact.
    fn meets(&self, line: &Piece, out: &mut Vec<Point2>) -> Result<(), GeomError> {
        let (d, e) = (delta(self.from, self.to), delta(line.from, line.to));
        let v = delta(self.from, line.from);
        let cross = d.0 * e.1 - d.1 * e.0;
        if cross == 0 {
            if v.0 * d.1 == v.1 * d.0 {
                out.extend([line.from, line.to].into_iter().filter(|p| self.holds(*p)));
            }
            return Ok(());
        }
        let (t, u) = (v.0 * e.1 - v.1 * e.0, v.0 * d.1 - v.1 * d.0);
        let inside = |part: i128| {
            if cross > 0 {
                0 <= part && part <= cross
            } else {
                cross <= part && part <= 0
            }
        };
        if !inside(t) || !inside(u) {
            return Ok(());
        }
        let part = t as f64 / cross as f64;
        let at = snap(
            self.from.x.0 as f64 + d.0 as f64 * part,
            self.from.y.0 as f64 + d.1 as f64 * part,
        )?;
        let fixed = |across: bool, a, along: bool, b, near| {
            if across {
                a
            } else if along {
                b
            } else {
                near
            }
        };
        out.push(Point2::new(
            fixed(e.0 == 0, line.from.x, d.0 == 0, self.from.x, at.x),
            fixed(e.1 == 0, line.from.y, d.1 == 0, self.from.y, at.y),
        ));
        Ok(())
    }

    fn holds(&self, p: Point2) -> bool {
        let at = self.along(p);
        0 <= at && at <= self.along(self.to)
    }
}

impl Curve {
    /// The parts of the curve outside of the areas, in its order, each at least `least` nanometres long. A part may run
    /// along the edge of an area. Where the curve is cut its arcs are chords.
    pub fn cut(&self, away: &[&Region], least: f64) -> Result<Vec<Curve>, GeomError> {
        let outlines = away.iter().map(|area| {
            let rings = area.outlines().iter().map(|o| Curve::polyline(&o.flatten()?));
            rings.collect::<Result<Vec<_>, GeomError>>()
        });
        let outlines = outlines.collect::<Result<Vec<_>, _>>()?;
        let lines: Vec<Piece> = outlines.iter().flatten().flat_map(Curve::pieces).collect();
        let points = self.flatten()?;
        let mut runs: Vec<Vec<Point2>> = Vec::new();
        let mut whole = true;
        let mut open = false;
        for pair in points.windows(2) {
            let edge = Edge {
                from: pair[0],
                to: pair[1],
            };
            let mut stops = vec![edge.from, edge.to];
            for line in &lines {
                edge.meets(line, &mut stops)?;
            }
            stops.sort_by_key(|p| edge.along(*p));
            stops.dedup();
            for part in stops.windows(2) {
                let (a, b) = (part[0], part[1]);
                if away.iter().any(|area| area.holds_inside(a.midpoint(b))) {
                    (whole, open) = (false, false);
                    continue;
                }
                match runs.last_mut().filter(|_| open) {
                    Some(run) => run.push(b),
                    None => runs.push(vec![a, b]),
                }
                open = true;
            }
        }
        if whole {
            let long = self.pieces().map(|p| p.length()).sum::<f64>() >= least;
            return Ok(if long { vec![self.clone()] } else { Vec::new() });
        }
        // What runs through the start of a closed curve is one part.
        if self.is_closed() && open && runs.len() > 1 && runs[0].first() == points.first() {
            let first = runs.remove(0);
            if let Some(last) = runs.last_mut() {
                last.extend(first.into_iter().skip(1));
            }
        }
        let long = |run: &Vec<Point2>| run.windows(2).map(|w| gap(w[0], w[1])).sum::<f64>() >= least;
        runs.iter()
            .filter(|run| long(run))
            .map(|run| Ok(Curve::polyline(&straightened(run))?.with(self.slack(), self.is_construction())))
            .collect()
    }
}

/// Without the points in the middle of a line.
fn straightened(run: &[Point2]) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::with_capacity(run.len());
    for p in run {
        if let [.., a, b] = out.as_slice()
            && Point2::orientation(*a, *b, *p).is_eq()
            && (Edge { from: *a, to: *p }).holds(*b)
        {
            out.pop();
        }
        out.push(*p);
    }
    out
}
