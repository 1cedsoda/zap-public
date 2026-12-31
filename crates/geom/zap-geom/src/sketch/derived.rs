//! Derived anchors (`intersect`, `project`, `nearest`, `offset`). Straight geometry is solved in exact
//! rational arithmetic and rounded once, half away from zero; tangencies between lines and circles and
//! between circles are detected exactly in integers. Only genuinely irrational results (a secant through a
//! circle, two crossing circles) go through `f64` and are rounded at the end.

use core::cmp::Ordering;

use zap_base::num::round::{isqrt_exact, round_f64_to_i64};
use zap_base::num::{Nm, Point2, Vec2};

use crate::sketch::anchor::AnchorFailure;
use crate::sketch::arith::{TURN, along, angle_of, norm_angle, pt, wide_delta};
use crate::sketch::entity::{Arc, Circle, Entity, Piece, Ray, Rect, RoundRect, Segment, Slot};
use crate::sketch::value::{Dir, Line};

#[cfg(test)]
mod tests;

type Res<T> = Result<T, AnchorFailure>;

const OVF: AnchorFailure = AnchorFailure::Overflow;

fn mul(a: i128, b: i128) -> Res<i128> {
    a.checked_mul(b).ok_or(OVF)
}

fn add(a: i128, b: i128) -> Res<i128> {
    a.checked_add(b).ok_or(OVF)
}

fn sub(a: i128, b: i128) -> Res<i128> {
    a.checked_sub(b).ok_or(OVF)
}

fn cross(a: (i128, i128), b: (i128, i128)) -> Res<i128> {
    sub(mul(a.0, b.1)?, mul(a.1, b.0)?)
}

fn dot(a: (i128, i128), b: (i128, i128)) -> Res<i128> {
    add(mul(a.0, b.0)?, mul(a.1, b.1)?)
}

fn dist2(a: Point2, b: Point2) -> Res<i128> {
    let w = wide_delta(a, b);
    dot(w, w)
}

fn round_point(x: f64, y: f64) -> Res<Point2> {
    Ok(pt(
        round_f64_to_i64(x).ok_or(OVF)?,
        round_f64_to_i64(y).ok_or(OVF)?,
    ))
}

fn along_exact(base: Point2, dir: (i128, i128), num: i128, den: i128) -> Res<Point2> {
    let (num, den) = if den < 0 {
        (num.checked_neg().ok_or(OVF)?, -den)
    } else {
        (num, den)
    };
    along(base, dir, num, den).ok_or(OVF)
}

/// Parameter range of a straight piece `p + t · d`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Range {
    All,
    Half,
    Unit,
}

impl Range {
    /// Whether `n / den` (with `den > 0`) is in the range.
    fn contains(self, n: i128, den: i128) -> bool {
        match self {
            Range::All => true,
            Range::Half => n >= 0,
            Range::Unit => n >= 0 && n <= den,
        }
    }

    /// The float version for a parameter `t` along the piece (`0` at its start, `1` at its end), with a
    /// slack of 1e-12 in that parameter so a crossing exactly at an end is kept; such a point rounds onto
    /// the end anyway.
    fn contains_f(self, t: f64) -> bool {
        const SLACK: f64 = 1e-12;
        match self {
            Range::All => true,
            Range::Half => t >= -SLACK,
            Range::Unit => (-SLACK..=1.0 + SLACK).contains(&t),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lin {
    p: Point2,
    d: (i128, i128),
    range: Range,
}

fn lin(piece: &Piece) -> Option<Lin> {
    match piece {
        Piece::Line(l) => Some(Lin {
            p: l.through,
            d: l.dir.wide(),
            range: Range::All,
        }),
        Piece::Ray(r) => Some(Lin {
            p: r.origin,
            d: r.dir.wide(),
            range: Range::Half,
        }),
        Piece::Seg(s) => Some(Lin {
            p: s.start,
            d: wide_delta(s.start, s.end),
            range: Range::Unit,
        }),
        Piece::Arc(_) => None,
    }
}

fn is_full(a: &Arc) -> bool {
    a.sweep.0 >= TURN
}

/// Whether the direction `angle` is on the arc, allowing one microdegree for the rounding of `angle`.
fn on_sweep(a: &Arc, angle: zap_base::num::Angle) -> bool {
    let d = norm_angle(i128::from(angle.0) - i128::from(a.start.0)).0;
    d <= a.sweep.0.saturating_add(1) || d >= TURN - 1
}

fn arc_has_f(a: &Arc, x: f64, y: f64) -> bool {
    is_full(a)
        || angle_of(x - a.center.x.0 as f64, y - a.center.y.0 as f64).is_some_and(|ang| on_sweep(a, ang))
}

fn arc_has(a: &Arc, p: Point2) -> bool {
    let (x, y) = wide_delta(a.center, p);
    is_full(a) || angle_of(x as f64, y as f64).is_some_and(|ang| on_sweep(a, ang))
}

fn lin_lin(a: &Lin, b: &Lin, out: &mut Vec<Point2>) -> Res<()> {
    let denom = cross(a.d, b.d)?;
    if denom == 0 {
        // Parallel; overlapping collinear pieces meet in a stretch, not a point.
        return Ok(());
    }
    let w = wide_delta(a.p, b.p);
    let (mut tn, mut un, mut den) = (cross(w, b.d)?, cross(w, a.d)?, denom);
    if den < 0 {
        tn = tn.checked_neg().ok_or(OVF)?;
        un = un.checked_neg().ok_or(OVF)?;
        den = -den;
    }
    if a.range.contains(tn, den) && b.range.contains(un, den) {
        out.push(along_exact(a.p, a.d, tn, den)?);
    }
    Ok(())
}

fn lin_arc(l: &Lin, arc: &Arc, out: &mut Vec<Point2>) -> Res<()> {
    let dd = dot(l.d, l.d)?;
    if dd == 0 {
        return Ok(());
    }
    let w = wide_delta(l.p, arc.center);
    let r = i128::from(arc.radius.0);
    let wd = dot(w, l.d)?;
    let cr = cross(l.d, w)?;
    // r²|d|² − (d × w)² is |d|² times (r² − distance²) from the center to the carrier.
    let disc = sub(mul(mul(r, r)?, dd)?, mul(cr, cr)?)?;
    match disc.cmp(&0) {
        Ordering::Less => {}
        Ordering::Equal => {
            if l.range.contains(wd, dd) {
                let p = along_exact(l.p, l.d, wd, dd)?;
                if arc_has(arc, p) {
                    out.push(p);
                }
            }
        }
        Ordering::Greater => {
            let s = zap_base::num::math::sqrt(disc as f64);
            let (px, py) = (l.p.x.0 as f64, l.p.y.0 as f64);
            let (dx, dy) = (l.d.0 as f64, l.d.1 as f64);
            for t in [(wd as f64 - s) / dd as f64, (wd as f64 + s) / dd as f64] {
                if !l.range.contains_f(t) {
                    continue;
                }
                let (x, y) = (px + dx * t, py + dy * t);
                if arc_has_f(arc, x, y) {
                    out.push(round_point(x, y)?);
                }
            }
        }
    }
    Ok(())
}

fn arc_arc(a: &Arc, b: &Arc, out: &mut Vec<Point2>) -> Res<()> {
    let w = wide_delta(a.center, b.center);
    let d2 = dot(w, w)?;
    if d2 == 0 {
        // Concentric: no point, or the whole circle.
        return Ok(());
    }
    let (r1, r2) = (i128::from(a.radius.0), i128::from(b.radius.0));
    let (sum, diff) = (add(r1, r2)?, sub(r1, r2)?);
    let (sum2, diff2) = (mul(sum, sum)?, mul(diff, diff)?);
    if d2 > sum2 || d2 < diff2 {
        return Ok(());
    }
    if d2 == sum2 || d2 == diff2 {
        // Tangent: the center distance is exactly `r1 ± r2`, so the point is rational.
        let den = if d2 == sum2 { sum } else { diff };
        let p = along_exact(a.center, w, r1, den)?;
        if arc_has(a, p) && arc_has(b, p) {
            out.push(p);
        }
        return Ok(());
    }
    let num = sub(add(d2, mul(r1, r1)?)?, mul(r2, r2)?)?;
    let d = zap_base::num::math::sqrt(d2 as f64);
    let base = num as f64 / (2.0 * d);
    let r1f = r1 as f64;
    let h = zap_base::num::math::sqrt((r1f * r1f - base * base).max(0.0));
    let (ux, uy) = (w.0 as f64 / d, w.1 as f64 / d);
    let (bx, by) = (a.center.x.0 as f64 + ux * base, a.center.y.0 as f64 + uy * base);
    for side in [-1.0, 1.0] {
        let (x, y) = (bx - uy * h * side, by + ux * h * side);
        if arc_has_f(a, x, y) && arc_has_f(b, x, y) {
            out.push(round_point(x, y)?);
        }
    }
    Ok(())
}

fn piece_pair(x: &Piece, y: &Piece, out: &mut Vec<Point2>) -> Res<()> {
    match (x, y) {
        (Piece::Arc(a), Piece::Arc(b)) => arc_arc(a, b, out),
        (Piece::Arc(a), other) | (other, Piece::Arc(a)) => match lin(other) {
            Some(l) => lin_arc(&l, a, out),
            None => Ok(()),
        },
        _ => match (lin(x), lin(y)) {
            (Some(a), Some(b)) => lin_lin(&a, &b, out),
            _ => Ok(()),
        },
    }
}

/// The points where the outlines of `a` and `b` meet, without duplicates, in an order that follows the
/// geometry, so `intersect(a, b)[i]` keeps naming the same point while the geometry moves:
///
/// - with a straight operand (line, ray, segment): along its direction;
/// - otherwise by the pieces of `a`, then of `b` (edges, corner arcs, in their fixed order), and for two
///   circles meeting twice the point right of the line from the center of `a` to the center of `b` first.
///
/// The order changes only when the geometry passes through a degenerate state (a tangency, a point
/// crossing a piece boundary, a straight operand reversing). Overlapping collinear pieces and coincident
/// circles contribute no points. A point entity intersects what it lies on exactly.
pub fn intersect(a: &Entity, b: &Entity) -> Result<Vec<Point2>, AnchorFailure> {
    let mut out = Vec::new();
    match (a, b) {
        (Entity::Point(p), other) | (other, Entity::Point(p)) => {
            if nearest(p.at, other)? == p.at {
                out.push(p.at);
            }
            return Ok(out);
        }
        _ => {}
    }
    let (pa, pb) = (a.pieces()?, b.pieces()?);
    for x in &pa {
        for y in &pb {
            piece_pair(x, y, &mut out)?;
        }
    }
    let straight = [a, b].into_iter().find_map(|e| match e {
        Entity::Line(_) | Entity::Ray(_) | Entity::Segment(_) => e.pieces().ok()?.first().and_then(lin),
        _ => None,
    });
    if let Some(l) = straight {
        let mut keyed = Vec::with_capacity(out.len());
        for p in out {
            keyed.push((dot(wide_delta(l.p, p), l.d)?, p));
        }
        // Stable: points at the same place along the operand keep their piece order.
        keyed.sort_by_key(|(t, _)| *t);
        out = keyed.into_iter().map(|(_, p)| p).collect();
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|p| seen.insert(*p));
    Ok(out)
}

/// The foot of `p` on the straight piece, clamped to its range when `clamp` is set.
fn foot(p: Point2, l: &Lin, clamp: bool) -> Res<Point2> {
    let dd = dot(l.d, l.d)?;
    if dd == 0 {
        return Err(AnchorFailure::Degenerate);
    }
    let t = dot(wide_delta(l.p, p), l.d)?;
    let t = match (clamp, l.range) {
        (false, _) | (true, Range::All) => t,
        (true, Range::Half) => t.max(0),
        (true, Range::Unit) => t.clamp(0, dd),
    };
    along_exact(l.p, l.d, t, dd)
}

/// The point of the circle around `c` nearest to `p`; exact when the distance from `c` to `p` is a whole
/// number of nanometers (always on axis-aligned offsets).
fn radial(c: Point2, r: Nm, p: Point2) -> Res<Point2> {
    let w = wide_delta(c, p);
    let w2 = dot(w, w)?;
    if w2 == 0 {
        return Err(AnchorFailure::Degenerate);
    }
    let r = i128::from(r.0);
    if let Some(len) = isqrt_exact(w2) {
        return along_exact(c, w, r, len);
    }
    let k = r as f64 / zap_base::num::math::sqrt(w2 as f64);
    round_point(c.x.0 as f64 + w.0 as f64 * k, c.y.0 as f64 + w.1 as f64 * k)
}

fn nearest_on_arc(p: Point2, a: &Arc) -> Res<Point2> {
    if p == a.center {
        return a.point_at_angle(a.start);
    }
    let q = radial(a.center, a.radius, p)?;
    if arc_has(a, q) {
        return Ok(q);
    }
    let (s, e) = (a.point_at_angle(a.start)?, a.point_at_angle(a.end_angle())?);
    Ok(if (dist2(p, e)?, e) < (dist2(p, s)?, s) {
        e
    } else {
        s
    })
}

/// The orthogonal projection of `p` onto the carrier of `onto`: the infinite line through a segment or
/// ray, the full circle of an arc. Exact for straight carriers until one final rounding.
pub fn project(p: Point2, onto: &Entity) -> Result<Point2, AnchorFailure> {
    match onto {
        Entity::Point(q) => Ok(q.at),
        Entity::Line(_) | Entity::Ray(_) | Entity::Segment(_) => {
            let pieces = onto.pieces()?;
            let l = pieces.first().and_then(lin).ok_or(AnchorFailure::Degenerate)?;
            foot(p, &l, false)
        }
        Entity::Circle(c) => radial(c.center, c.radius, p),
        Entity::Arc(a) => radial(a.center, a.radius, p),
        _ => Err(AnchorFailure::Unsupported),
    }
}

/// The point of the outline of `on` nearest to `p` (segments and arcs clamped to their ends). Ties go to
/// the smaller point by `(x, y)`.
pub fn nearest(p: Point2, on: &Entity) -> Result<Point2, AnchorFailure> {
    if let Entity::Point(q) = on {
        return Ok(q.at);
    }
    let mut best: Option<(i128, Point2)> = None;
    for piece in on.pieces()? {
        let q = match &piece {
            Piece::Arc(a) => nearest_on_arc(p, a)?,
            other => match lin(other) {
                Some(l) => {
                    if dot(l.d, l.d)? == 0 {
                        l.p
                    } else {
                        foot(p, &l, true)?
                    }
                }
                None => continue,
            },
        };
        let cand = (dist2(p, q)?, q);
        best = match best {
            Some(b) if b <= cand => Some(b),
            _ => Some(cand),
        };
    }
    best.map(|(_, q)| q).ok_or(AnchorFailure::Degenerate)
}

fn grown(size: Nm, by: i64) -> Res<Nm> {
    let v = size.0.checked_add(by).ok_or(OVF)?;
    if v > 0 {
        Ok(Nm(v))
    } else {
        Err(AnchorFailure::Degenerate)
    }
}

fn grown2(size: Nm, d: Nm) -> Res<Nm> {
    grown(size, d.0.checked_mul(2).ok_or(OVF)?)
}

fn sized(r: &Rect, d: Nm) -> Res<Rect> {
    Ok(Rect {
        width: grown2(r.width, d)?,
        height: grown2(r.height, d)?,
        ..*r
    })
}

/// The vector of length `d` along `n`; exact for axis directions, rounded otherwise.
fn shift(n: Dir, d: Nm) -> Res<Vec2> {
    let (x, y) = (n.dx(), n.dy());
    if x == 0 || y == 0 {
        // A reduced axis direction has its nonzero component equal to ±1.
        return Ok(Vec2 {
            x: Nm(x.checked_mul(d.0).ok_or(OVF)?),
            y: Nm(y.checked_mul(d.0).ok_or(OVF)?),
        });
    }
    let (ux, uy) = n.unit_f64();
    let df = d.0 as f64;
    Ok(Vec2 {
        x: Nm(round_f64_to_i64(ux * df).ok_or(OVF)?),
        y: Nm(round_f64_to_i64(uy * df).ok_or(OVF)?),
    })
}

fn moved(p: Point2, v: Vec2) -> Res<Point2> {
    p.checked_add(v).ok_or(OVF)
}

/// The curve at distance `d` from `e`: to the left of straight entities (along their direction's normal),
/// outward from closed ones (inward for negative `d`). A rectangle grown outward gets rounded corners of
/// radius `d`, as a true offset does; shrinking a rounded rectangle past its radius gives sharp corners.
/// Offsets that are not entities of the same family (ellipse, polygon, polyline, text) are unsupported.
pub fn offset(e: &Entity, d: Nm) -> Result<Entity, AnchorFailure> {
    Ok(match e {
        Entity::Point(p) => match d.0.cmp(&0) {
            Ordering::Greater => Entity::Circle(Circle {
                center: p.at,
                radius: d,
            }),
            Ordering::Equal => e.clone(),
            Ordering::Less => return Err(AnchorFailure::Degenerate),
        },
        Entity::Segment(s) => {
            let v = shift(s.dir().ok_or(AnchorFailure::Degenerate)?.normal(), d)?;
            Entity::Segment(Segment::new(moved(s.start, v)?, moved(s.end, v)?))
        }
        Entity::Line(l) => Entity::Line(Line {
            through: moved(l.through, shift(l.dir.normal(), d)?)?,
            dir: l.dir,
        }),
        Entity::Ray(r) => Entity::Ray(Ray {
            origin: moved(r.origin, shift(r.dir.normal(), d)?)?,
            dir: r.dir,
        }),
        Entity::Circle(c) => Entity::Circle(Circle {
            center: c.center,
            radius: grown(c.radius, d.0)?,
        }),
        Entity::Arc(a) => Entity::Arc(Arc {
            radius: grown(a.radius, d.0)?,
            ..*a
        }),
        Entity::Rect(r) => {
            let rect = sized(r, d)?;
            if d.0 > 0 {
                Entity::RoundRect(RoundRect { rect, radius: d })
            } else {
                Entity::Rect(rect)
            }
        }
        Entity::RoundRect(r) => {
            let rect = sized(&r.rect, d)?;
            let radius = r.radius.0.checked_add(d.0).ok_or(OVF)?;
            if radius > 0 {
                Entity::RoundRect(RoundRect {
                    rect,
                    radius: Nm(radius),
                })
            } else {
                Entity::Rect(rect)
            }
        }
        Entity::Slot(s) => Entity::Slot(Slot {
            length: grown2(s.length, d)?,
            width: grown2(s.width, d)?,
            ..*s
        }),
        Entity::Ellipse(_) | Entity::Polyline(_) | Entity::Polygon(_) | Entity::TextBox(_) => {
            return Err(AnchorFailure::Unsupported);
        }
    })
}
