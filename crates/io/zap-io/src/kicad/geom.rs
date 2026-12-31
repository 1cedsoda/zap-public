//! Small geometry shared by the readers: arcs through three points as polylines.

use zap_base::num::math;

use crate::kicad::sch::Pt;

#[cfg(test)]
mod tests;

/// The points of the arc from `start` through `mid` to `end`, after `start` and ending exactly on `end`,
/// with no chord further than `tolerance` (nanometers) from the arc. Collinear points give `[end]`; where `start` is
/// `end` it is the full circle, with `mid` opposite.
pub fn arc(start: Pt, mid: Pt, end: Pt, tolerance: i64) -> Vec<Pt> {
    if start == end && start != mid {
        let center = Pt {
            x: i64::midpoint(start.x, mid.x),
            y: i64::midpoint(start.y, mid.y),
        };
        let mut around = circle(center, start, tolerance);
        around.push(end);
        around.remove(0);
        return around;
    }
    let (ax, ay) = (start.x as f64, start.y as f64);
    let (bx, by) = (mid.x as f64, mid.y as f64);
    let (cx, cy) = (end.x as f64, end.y as f64);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-9 {
        return vec![end];
    }
    let a2 = ax * ax + ay * ay;
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;
    let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
    let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;
    let r = math::hypot(ax - ux, ay - uy);
    let angle = |x: f64, y: f64| math::atan2(y - uy, x - ux);
    let tau = core::f64::consts::TAU;
    let (t0, tm, t1) = (angle(ax, ay), angle(bx, by), angle(cx, cy));
    let norm = |t: f64| ((t % tau) + tau) % tau;
    // Counterclockwise (in these coordinates) sweep from start to end; if mid is not on it, go the other way.
    let mut sweep = norm(t1 - t0);
    if norm(tm - t0) > sweep {
        sweep -= tau;
    }
    let tol = (tolerance.max(1) as f64).min(r);
    let step = 2.0 * math::acos(1.0 - tol / r);
    let n = if step > 0.0 {
        libm_ceil(sweep.abs() / step).max(1.0) as usize
    } else {
        1
    };
    let mut out = Vec::with_capacity(n);
    for i in 1..n {
        let t = t0 + sweep * (i as f64) / (n as f64);
        out.push(Pt {
            x: round(ux + r * math::cos(t)),
            y: round(uy + r * math::sin(t)),
        });
    }
    out.push(end);
    out
}

/// Lines that meet end to end as one, in the order of the first of each; the flag says that it closes. An end where more
/// than two meet joins the next in order.
pub fn chains(lines: Vec<Vec<Pt>>) -> Vec<(Vec<Pt>, bool)> {
    let mut left: std::collections::VecDeque<Vec<Pt>> = lines.into_iter().filter(|l| l.len() > 1).collect();
    let mut out = Vec::new();
    while let Some(mut chain) = left.pop_front() {
        while chain.first() != chain.last() {
            let (first, last) = (chain.first().copied(), chain.last().copied());
            let next = left.iter().position(|l| {
                [first, last]
                    .iter()
                    .any(|e| l.first() == e.as_ref() || l.last() == e.as_ref())
            });
            let Some(mut line) = next.and_then(|i| left.remove(i)) else {
                break;
            };
            if line.first() != last.as_ref() && line.last() != last.as_ref() {
                chain.reverse();
            }
            if line.first() != chain.last() {
                line.reverse();
            }
            chain.extend(line.into_iter().skip(1));
        }
        let is_closed = chain.len() > 3 && chain.first() == chain.last();
        if is_closed {
            chain.pop();
        }
        out.push((chain, is_closed));
    }
    out
}
/// A full circle around `center` through `on`, closed implicitly (the first point is `on`).
pub fn circle(center: Pt, on: Pt, tolerance: i64) -> Vec<Pt> {
    let opposite = Pt {
        x: 2 * center.x - on.x,
        y: 2 * center.y - on.y,
    };
    let quarter = Pt {
        x: center.x - (on.y - center.y),
        y: center.y + (on.x - center.x),
    };
    let mut pts = vec![on];
    pts.extend(arc(on, quarter, opposite, tolerance));
    let back = Pt {
        x: center.x + (on.y - center.y),
        y: center.y - (on.x - center.x),
    };
    pts.extend(arc(opposite, back, on, tolerance));
    pts.pop();
    pts
}

/// The points of the Bézier curve with these control points, with both ends.
pub fn bezier([a, b, c, d]: [Pt; 4]) -> Vec<Pt> {
    const STEPS: i128 = 16;
    let on = |t: i128| {
        let s = STEPS - t;
        let of = |a: i64, b: i64, c: i64, d: i64| {
            let sum = i128::from(a) * s * s * s
                + 3 * i128::from(b) * s * s * t
                + 3 * i128::from(c) * s * t * t
                + i128::from(d) * t * t * t;
            i64::try_from(sum / (STEPS * STEPS * STEPS)).unwrap_or(0)
        };
        Pt {
            x: of(a.x, b.x, c.x, d.x),
            y: of(a.y, b.y, c.y, d.y),
        }
    };
    (0..=STEPS).map(on).collect()
}
fn libm_ceil(v: f64) -> f64 {
    let t = v as i64 as f64;
    if t < v { t + 1.0 } else { t }
}

fn round(v: f64) -> i64 {
    zap_base::num::round::round_f64_to_i64(v).unwrap_or(0)
}
