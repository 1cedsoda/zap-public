//! An area with holes as one closed line, since a KiCad polygon has no holes: a cut of no width leads from the outline
//! to each hole and back, as KiCad cuts its own zones.

use zap_base::num::{Nm, Point2};
use zap_geom::poly::Polygon;

/// The outline of `polygon` with its holes cut open.
pub(super) fn closed_line(polygon: &Polygon) -> Vec<Point2> {
    let mut line = polygon.outer().points().to_vec();
    let mut holes: Vec<Vec<Point2>> = polygon.holes().iter().map(|h| from_left(h.points())).collect();
    // The next thing to the left of a hole is the outline, or a hole that is part of the line already.
    holes.sort_by_key(|h| h.first().map(|p| (p.x, p.y)));
    for hole in holes {
        let Some(&start) = hole.first() else { continue };
        let Some((edge, hit)) = left_of(&line, start) else {
            continue;
        };
        let cut = std::iter::once(hit).chain(hole).chain([start, hit]);
        line.splice(edge + 1..edge + 1, cut);
    }
    line.dedup();
    line
}

/// The ring from its leftmost point on.
fn from_left(ring: &[Point2]) -> Vec<Point2> {
    let first = (0..ring.len())
        .min_by_key(|i| (ring[*i].x, ring[*i].y))
        .unwrap_or(0);
    let mut out = ring.to_vec();
    out.rotate_left(first);
    out
}

/// The edge of `line` that a ray from `from` to the left meets first, and where.
fn left_of(line: &[Point2], from: Point2) -> Option<(usize, Point2)> {
    let mut best: Option<(usize, Nm)> = None;
    for (i, a) in line.iter().enumerate() {
        let b = line[(i + 1) % line.len()];
        if a.y.min(b.y) > from.y || a.y.max(b.y) < from.y {
            continue;
        }
        let x = if a.y == b.y {
            a.x.max(b.x)
        } else {
            let [ax, ay, bx, by, y] = [a.x, a.y, b.x, b.y, from.y].map(|n| i128::from(n.0));
            match i64::try_from(ax + (bx - ax) * (y - ay) / (by - ay)) {
                Ok(x) => Nm(x),
                Err(_) => continue,
            }
        };
        if x <= from.x && best.is_none_or(|(_, b)| x > b) {
            best = Some((i, x));
        }
    }
    best.map(|(i, x)| (i, Point2::new(x, from.y)))
}
