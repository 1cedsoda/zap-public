//! Fewer points for the same line.

use zap_geom::drawing::{Path, Step, Xy};

/// The square of the distance of `p` from the line between `a` and `b`, ends included.
fn off2(p: Xy, a: Xy, b: Xy) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (px, py) = (p.0 - a.0, p.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        ((px * dx + py * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (x, y) = (px - t * dx, py - t * dy);
    x * x + y * y
}

/// Some of the points, the first and the last among them (Douglas and Peucker). Each of those left out is at most `most`
/// from the line that stands for it.
pub(super) fn simplified(points: &[Xy], most: f64) -> Vec<Xy> {
    let Some(last) = points.len().checked_sub(1) else {
        return Vec::new();
    };
    let mut kept = vec![false; points.len()];
    (kept[0], kept[last]) = (true, true);
    let mut open = vec![(0, last)];
    while let Some((from, to)) = open.pop() {
        let mut worst = (most * most, None);
        for i in from + 1..to {
            let d = off2(points[i], points[from], points[to]);
            if d > worst.0 {
                worst = (d, Some(i));
            }
        }
        if let (_, Some(i)) = worst {
            kept[i] = true;
            open.push((from, i));
            open.push((i, to));
        }
    }
    let kept = points.iter().zip(kept).filter(|(_, kept)| *kept);
    kept.map(|(p, _)| *p).collect()
}

/// As [`simplified`] for a ring, whose last point is not the first again. One that would lose half of its area, a line as
/// fine as `most`, is kept closer.
pub(super) fn simplified_ring(points: &[Xy], most: f64) -> Vec<Xy> {
    let Some(&first) = points.first() else {
        return Vec::new();
    };
    let mut far = (0.0, 0);
    for (i, p) in points.iter().enumerate() {
        let d = off2(*p, first, first);
        if d > far.0 {
            far = (d, i);
        }
    }
    let mut back = points[far.1..].to_vec();
    back.push(first);
    let whole = area(points).abs();
    let mut most = most;
    for _ in 0..6 {
        let mut ring = simplified(&points[..=far.1], most);
        ring.pop();
        ring.extend(simplified(&back, most));
        ring.pop();
        let left = area(&ring).abs();
        if ring.len() > 2 && left > whole * 0.5 && left < whole * 1.5 {
            return ring;
        }
        most /= 2.0;
    }
    points.to_vec()
}

/// Positive where the ring runs counter-clockwise and y is up.
fn area(ring: &[Xy]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    let twice = ring.iter().zip(next).map(|(a, b)| a.0 * b.1 - a.1 * b.0);
    twice.sum::<f64>() / 2.0
}

pub(super) fn path(points: &[Xy], closed: bool) -> Option<Path> {
    let (start, rest) = points.split_first()?;
    Some(Path {
        start: *start,
        steps: rest.iter().map(|p| Step::Line(*p)).collect(),
        closed,
    })
}
