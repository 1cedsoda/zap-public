//! Sketch entities (`docs/07-layout.typ`, "Sketch geometry"). Every entity is stored by its defining
//! parameters in the sketch's frame. Compound shapes (rectangle, rounded rectangle, slot, text box) are
//! stored by center, size and an exact rotation, so a rotated shape keeps its exact size and only the
//! anchors computed from it are rounded.

use zap_base::num::{Angle, Nm, Point2, Vec2};

use zap_base::num::round::round_f64_to_i64;

use crate::sketch::anchor::{AnchorFailure, Compass};
use crate::sketch::arith::{QUARTER, TURN, div_round, norm_angle, place, place_f, pt, sin_cos, wide_delta};
use crate::sketch::frame::Frame;
use crate::sketch::value::{Dir, Line};

#[cfg(test)]
mod tests;

/// A free point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    pub at: Point2,
}

/// A straight segment from `start` to `end`; its direction is `start → end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Segment {
    pub start: Point2,
    pub end: Point2,
}

impl Segment {
    pub fn new(start: Point2, end: Point2) -> Segment {
        Segment { start, end }
    }

    /// `None` for a zero-length segment.
    pub fn dir(&self) -> Option<Dir> {
        Dir::between(self.start, self.end)
    }

    pub fn reversed(&self) -> Segment {
        Segment {
            start: self.end,
            end: self.start,
        }
    }

    /// The exact squared length; `None` only for coordinates near the `i64` limits.
    pub fn length_sq(&self) -> Option<i128> {
        let (x, y) = wide_delta(self.start, self.end);
        x.checked_mul(x)?.checked_add(y.checked_mul(y)?)
    }
}

/// A half-infinite line from `origin` in direction `dir`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ray {
    pub origin: Point2,
    pub dir: Dir,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Circle {
    pub center: Point2,
    pub radius: Nm,
}

/// A circular arc, counterclockwise from the direction `start` (from +x) through `sweep`, with
/// `0 < sweep <= 360°`. Angles are exact, so the arc's end and middle directions are exact too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Arc {
    pub center: Point2,
    pub radius: Nm,
    pub start: Angle,
    pub sweep: Angle,
}

impl Arc {
    /// The full circle as an arc starting at 0°.
    pub fn full(center: Point2, radius: Nm) -> Arc {
        Arc {
            center,
            radius,
            start: Angle::ZERO,
            sweep: Angle::FULL_TURN,
        }
    }

    pub fn end_angle(&self) -> Angle {
        norm_angle(i128::from(self.start.0) + i128::from(self.sweep.0))
    }

    /// The direction halfway through the sweep; rounded to a microdegree if the sweep is odd.
    pub fn mid_angle(&self) -> Option<Angle> {
        self.angle_at(1, 2)
    }

    /// The direction at the fraction `num / den` of the sweep.
    pub(crate) fn angle_at(&self, num: i128, den: i128) -> Option<Angle> {
        let part = div_round(i128::from(self.sweep.0).checked_mul(num)?, den)?;
        Some(norm_angle(i128::from(self.start.0) + i128::from(part)))
    }

    /// Whether the direction `a` lies within the sweep (ends included).
    pub fn contains_angle(&self, a: Angle) -> bool {
        norm_angle(i128::from(a.0) - i128::from(self.start.0)).0 <= self.sweep.0
    }

    pub fn point_at_angle(&self, a: Angle) -> Result<Point2, AnchorFailure> {
        on_circle(self.center, self.radius, a)
    }
}

/// An ellipse with semi-axes `rx` along its own x axis and `ry` along its y axis; the x axis points at
/// `rotation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ellipse {
    pub center: Point2,
    pub rx: Nm,
    pub ry: Nm,
    pub rotation: Angle,
}

impl Ellipse {
    /// The point at parameter angle `t`: `center + R(rotation) · (rx cos t, ry sin t)`. Exact when both `t`
    /// and the rotation are multiples of 90°.
    pub fn point_at(&self, t: Angle) -> Result<Point2, AnchorFailure> {
        let (rx, ry) = (i128::from(self.rx.0), i128::from(self.ry.0));
        let p = match t.quarter_turns() {
            Some(q) => {
                let (lx, ly) = match q % 4 {
                    0 => (rx, 0),
                    1 => (0, ry),
                    2 => (-rx, 0),
                    _ => (0, -ry),
                };
                place(self.center, self.rotation, lx, ly, 1)
            }
            None => {
                let (s, c) = sin_cos(t);
                place_f(
                    self.center,
                    self.rotation,
                    self.rx.0 as f64 * c,
                    self.ry.0 as f64 * s,
                )
            }
        };
        p.ok_or(AnchorFailure::Overflow)
    }

    /// Half width and half height of the bounding box; rounded up when the rotation is not a multiple of 90°.
    pub fn half_extents(&self) -> Result<(i64, i64), AnchorFailure> {
        match self.rotation.quarter_turns() {
            Some(q) if q % 2 == 0 => Ok((self.rx.0, self.ry.0)),
            Some(_) => Ok((self.ry.0, self.rx.0)),
            None => {
                let (s, c) = sin_cos(self.rotation);
                let (rx, ry) = (self.rx.0 as f64, self.ry.0 as f64);
                let hx = zap_base::num::math::sqrt((rx * c) * (rx * c) + (ry * s) * (ry * s));
                let hy = zap_base::num::math::sqrt((rx * s) * (rx * s) + (ry * c) * (ry * c));
                let hx = round_f64_to_i64(hx.ceil()).ok_or(AnchorFailure::Overflow)?;
                let hy = round_f64_to_i64(hy.ceil()).ok_or(AnchorFailure::Overflow)?;
                Ok((hx, hy))
            }
        }
    }
}

/// An open chain of segments through `points`; `vertex[i]` is `points[i]`, `edge[i]` runs from
/// `points[i]` to `points[i + 1]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Polyline {
    pub points: Vec<Point2>,
}

impl Polyline {
    pub fn edge(&self, i: usize) -> Result<Segment, AnchorFailure> {
        let len = self.points.len().saturating_sub(1);
        match (self.points.get(i), self.points.get(i.saturating_add(1))) {
            (Some(a), Some(b)) => Ok(Segment::new(*a, *b)),
            _ => Err(AnchorFailure::IndexOutOfRange { index: i, len }),
        }
    }
}

/// A polygon with holes. Rings are closed implicitly: `edge[i]` runs from `corner[i]` to
/// `corner[(i + 1) % n]`. The orientation of a ring is kept as given (a mirroring frame reverses it);
/// the centroid and area treat holes as removed whatever their orientation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Polygon {
    pub outer: Vec<Point2>,
    pub holes: Vec<Vec<Point2>>,
}

impl Polygon {
    pub fn new(outer: Vec<Point2>) -> Polygon {
        Polygon {
            outer,
            holes: Vec::new(),
        }
    }

    /// The outer ring for `None`, hole `h` for `Some(h)`.
    pub fn ring(&self, hole: Option<usize>) -> Result<&[Point2], AnchorFailure> {
        match hole {
            None => Ok(&self.outer),
            Some(h) => self
                .holes
                .get(h)
                .map(Vec::as_slice)
                .ok_or(AnchorFailure::IndexOutOfRange {
                    index: h,
                    len: self.holes.len(),
                }),
        }
    }

    pub fn corner(&self, hole: Option<usize>, i: usize) -> Result<Point2, AnchorFailure> {
        let ring = self.ring(hole)?;
        ring.get(i).copied().ok_or(AnchorFailure::IndexOutOfRange {
            index: i,
            len: ring.len(),
        })
    }

    pub fn edge(&self, hole: Option<usize>, i: usize) -> Result<Segment, AnchorFailure> {
        let ring = self.ring(hole)?;
        ring_edge(ring, i)
    }

    /// The area centroid (holes removed), rounded half away from zero; exact rational arithmetic until
    /// the final division. The moments are taken about the first vertex, so the range does not depend on
    /// how far the polygon is from the origin.
    pub fn centroid(&self) -> Result<Point2, AnchorFailure> {
        let ovf = AnchorFailure::Overflow;
        let o = *self.outer.first().ok_or(AnchorFailure::Degenerate)?;
        let (mut a, mut mx, mut my) = ring_moments(&self.outer, o).ok_or(ovf.clone())?;
        for hole in &self.holes {
            let (ha, hx, hy) = ring_moments(hole, o).ok_or(ovf.clone())?;
            a = a.checked_sub(ha).ok_or(ovf.clone())?;
            mx = mx.checked_sub(hx).ok_or(ovf.clone())?;
            my = my.checked_sub(hy).ok_or(ovf.clone())?;
        }
        if a <= 0 {
            return Err(AnchorFailure::Degenerate);
        }
        // Twice the area is `a`, and the centroid is `o + M / (6 A) = o + M / (3 a)`. Rounding the sum on
        // the absolute coordinate keeps the rounding of a centroid computed about the origin.
        let den = a.checked_mul(3).ok_or(ovf.clone())?;
        let abs = |base: i64, m: i128| {
            i128::from(base)
                .checked_mul(den)?
                .checked_add(m)
                .and_then(|n| div_round(n, den))
        };
        let x = abs(o.x.0, mx).ok_or(ovf.clone())?;
        let y = abs(o.y.0, my).ok_or(ovf)?;
        Ok(pt(x, y))
    }
}

fn ring_edge(ring: &[Point2], i: usize) -> Result<Segment, AnchorFailure> {
    let n = ring.len();
    match (ring.get(i), ring.get(i.saturating_add(1) % n.max(1))) {
        (Some(a), Some(b)) if n >= 2 => Ok(Segment::new(*a, *b)),
        _ => Err(AnchorFailure::IndexOutOfRange { index: i, len: n }),
    }
}

/// Twice the area and the first moments (times 6) of a closed ring about `o`, made positive whatever its
/// orientation.
fn ring_moments(ring: &[Point2], o: Point2) -> Option<(i128, i128, i128)> {
    let (mut a, mut mx, mut my) = (0i128, 0i128, 0i128);
    for (p, q) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let (px, py) = wide_delta(o, *p);
        let (qx, qy) = wide_delta(o, *q);
        let c = px.checked_mul(qy)?.checked_sub(qx.checked_mul(py)?)?;
        a = a.checked_add(c)?;
        mx = mx.checked_add(px.checked_add(qx)?.checked_mul(c)?)?;
        my = my.checked_add(py.checked_add(qy)?.checked_mul(c)?)?;
    }
    if a < 0 {
        Some((-a, -mx, -my))
    } else {
        Some((a, mx, my))
    }
}

/// Signs of the corners in the rectangle's own frame, counterclockwise from the lower left:
/// `corner[0] = sw`, `corner[1] = se`, `corner[2] = ne`, `corner[3] = nw`.
const CORNER_SIGNS: [(i128, i128); 4] = [(-1, -1), (1, -1), (1, 1), (-1, 1)];

/// A rectangle by center, size and rotation of its own x axis. Corners and edges run counterclockwise
/// from the lower left in the rectangle's own frame (see [`CornerSel`](crate::sketch::CornerSel)).
///
/// A rectangle placed through a mirroring [`Frame`] is `mirrored`: its own y axis is clockwise from its x
/// axis, so `corner.ne` stays the image of the original `corner.ne` and `edge.top` the image of
/// `edge.top`. Then corners and edges run clockwise in the parent: the interior is left of every edge
/// exactly when the rectangle is not mirrored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    pub center: Point2,
    pub width: Nm,
    pub height: Nm,
    pub rotation: Angle,
    /// The rectangle's own frame is left-handed (see the type's documentation).
    pub mirrored: bool,
}

impl Rect {
    pub fn new(center: Point2, width: Nm, height: Nm) -> Rect {
        Rect {
            center,
            width,
            height,
            rotation: Angle::ZERO,
            mirrored: false,
        }
    }

    /// A point given in doubled local coordinates, so half sizes stay exact; the local y axis is flipped
    /// for a mirrored rectangle.
    fn local(&self, x2: i128, y2: i128) -> Result<Point2, AnchorFailure> {
        let y2 = if self.mirrored { -y2 } else { y2 };
        place(self.center, self.rotation, x2, y2, 2).ok_or(AnchorFailure::Overflow)
    }

    pub fn corner(&self, i: usize) -> Result<Point2, AnchorFailure> {
        let (sx, sy) = *CORNER_SIGNS
            .get(i)
            .ok_or(AnchorFailure::IndexOutOfRange { index: i, len: 4 })?;
        self.local(sx * i128::from(self.width.0), sy * i128::from(self.height.0))
    }

    /// The point at `v` in the rectangle's own frame (`AnchorRole::Local`).
    pub fn local_point(&self, v: Vec2) -> Result<Point2, AnchorFailure> {
        self.local(2 * i128::from(v.x.0), 2 * i128::from(v.y.0))
    }
    pub fn corners(&self) -> Result<[Point2; 4], AnchorFailure> {
        Ok([self.corner(0)?, self.corner(1)?, self.corner(2)?, self.corner(3)?])
    }

    /// `edge[0]` bottom, `edge[1]` right, `edge[2]` top, `edge[3]` left, each counterclockwise in the
    /// rectangle's own frame.
    pub fn edge(&self, i: usize) -> Result<Segment, AnchorFailure> {
        if i >= 4 {
            return Err(AnchorFailure::IndexOutOfRange { index: i, len: 4 });
        }
        Ok(Segment::new(self.corner(i)?, self.corner((i + 1) % 4)?))
    }

    /// The direction of the rectangle's own x axis.
    pub fn axis(&self) -> Dir {
        Dir::from_angle(self.rotation)
    }

    /// The direction of the rectangle's own y axis: a quarter turn counterclockwise from [`Rect::axis`],
    /// clockwise when mirrored.
    pub fn axis_y(&self) -> Dir {
        let n = self.axis().normal();
        if self.mirrored { n.reversed() } else { n }
    }

    pub fn transformed(&self, f: &Frame) -> Option<Rect> {
        Some(Rect {
            center: f.apply_point(self.center)?,
            rotation: f.apply_angle(self.rotation),
            mirrored: self.mirrored != f.mirror,
            ..*self
        })
    }
}

/// A rectangle with all four corners rounded by `radius`. Its corners (`corner.ne`, …) are the corners of
/// the enclosing sharp rectangle; its edges are the straight parts between the roundings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RoundRect {
    pub rect: Rect,
    pub radius: Nm,
}

impl RoundRect {
    /// Doubled half sizes of the rectangle through the centers of the corner arcs.
    fn inner(&self) -> (i128, i128) {
        let r2 = 2 * i128::from(self.radius.0);
        (
            i128::from(self.rect.width.0) - r2,
            i128::from(self.rect.height.0) - r2,
        )
    }

    /// The straight part of `edge[i]` (same numbering as [`Rect::edge`]).
    pub fn straight_edge(&self, i: usize) -> Result<Segment, AnchorFailure> {
        let (iw, ih) = self.inner();
        let (w, h) = (i128::from(self.rect.width.0), i128::from(self.rect.height.0));
        let ((ax, ay), (bx, by)) = match i {
            0 => ((-iw, -h), (iw, -h)),
            1 => ((w, -ih), (w, ih)),
            2 => ((iw, h), (-iw, h)),
            3 => ((-w, ih), (-w, -ih)),
            _ => return Err(AnchorFailure::IndexOutOfRange { index: i, len: 4 }),
        };
        Ok(Segment::new(self.rect.local(ax, ay)?, self.rect.local(bx, by)?))
    }

    /// The rounding at `corner[i]`, a quarter arc counterclockwise.
    pub fn corner_arc(&self, i: usize) -> Result<Arc, AnchorFailure> {
        let (sx, sy) = *CORNER_SIGNS
            .get(i)
            .ok_or(AnchorFailure::IndexOutOfRange { index: i, len: 4 })?;
        let (iw, ih) = self.inner();
        let center = self.rect.local(sx * iw, sy * ih)?;
        // sw starts pointing west (180°), se south, ne east, nw north, each relative to the rotation. In a
        // mirrored frame local angle `α` is world angle `rotation − α`, so the quarter from `α` to `α + 90°`
        // runs counterclockwise from `rotation − α − 90°`.
        let local_start = [2, 3, 0, 1].get(i).copied().unwrap_or(0) * QUARTER;
        let rotation = i128::from(self.rect.rotation.0);
        let start = if self.rect.mirrored {
            norm_angle(rotation - i128::from(local_start) - i128::from(QUARTER))
        } else {
            norm_angle(rotation + i128::from(local_start))
        };
        Ok(Arc {
            center,
            radius: self.radius,
            start,
            sweep: Angle::RIGHT,
        })
    }
}

/// A slot (obround): two half circles of diameter `width` joined by straight sides. `length` is the
/// overall length along the slot's own x axis, so the end arcs are centered at `±(length − width) / 2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    pub center: Point2,
    pub length: Nm,
    pub width: Nm,
    pub rotation: Angle,
}

impl Slot {
    fn frame_rect(&self) -> Rect {
        Rect {
            center: self.center,
            width: self.length,
            height: self.width,
            rotation: self.rotation,
            mirrored: false,
        }
    }

    /// Doubled distance from the center to an end arc's center.
    fn reach(&self) -> i128 {
        i128::from(self.length.0) - i128::from(self.width.0)
    }

    /// The end radius `width / 2`, rounded half away from zero for an odd width.
    pub fn radius(&self) -> Result<Nm, AnchorFailure> {
        div_round(i128::from(self.width.0), 2)
            .map(Nm)
            .ok_or(AnchorFailure::Overflow)
    }

    /// The center of the start (`end = false`, local −x) or end (local +x) arc.
    pub fn arc_center(&self, end: bool) -> Result<Point2, AnchorFailure> {
        let k = self.reach();
        self.frame_rect().local(if end { k } else { -k }, 0)
    }

    /// `edge[0]` the bottom side (local −y), `edge[1]` the top side, both counterclockwise.
    pub fn side(&self, i: usize) -> Result<Segment, AnchorFailure> {
        let (k, w) = (self.reach(), i128::from(self.width.0));
        let ((ax, ay), (bx, by)) = match i {
            0 => ((-k, -w), (k, -w)),
            1 => ((k, w), (-k, w)),
            _ => return Err(AnchorFailure::IndexOutOfRange { index: i, len: 2 }),
        };
        let r = self.frame_rect();
        Ok(Segment::new(r.local(ax, ay)?, r.local(bx, by)?))
    }

    /// The start (`end = false`) or end half circle, counterclockwise.
    pub fn end_arc(&self, end: bool) -> Result<Arc, AnchorFailure> {
        let local_start = if end { 3 * QUARTER } else { QUARTER };
        let start = norm_angle(i128::from(self.rotation.0) + i128::from(local_start));
        Ok(Arc {
            center: self.arc_center(end)?,
            radius: self.radius()?,
            start,
            sweep: Angle(2 * QUARTER),
        })
    }

    pub fn axis(&self) -> Dir {
        Dir::from_angle(self.rotation)
    }
}

/// A text box: the rectangle the text is laid out in, with the text itself. Geometry and anchors are the
/// rectangle's; layout of the glyphs is not the sketch's business.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextBox {
    pub rect: Rect,
    pub text: String,
}

/// Every sketch entity.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Entity {
    Point(Point),
    Segment(Segment),
    /// An infinite line.
    Line(Line),
    Ray(Ray),
    Circle(Circle),
    Arc(Arc),
    Ellipse(Ellipse),
    Polyline(Polyline),
    Polygon(Polygon),
    Rect(Rect),
    RoundRect(RoundRect),
    Slot(Slot),
    TextBox(TextBox),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntityKind {
    Point,
    Segment,
    Line,
    Ray,
    Circle,
    Arc,
    Ellipse,
    Polyline,
    Polygon,
    Rect,
    RoundRect,
    Slot,
    TextBox,
}

impl EntityKind {
    pub fn name(self) -> &'static str {
        match self {
            EntityKind::Point => "point",
            EntityKind::Segment => "segment",
            EntityKind::Line => "line",
            EntityKind::Ray => "ray",
            EntityKind::Circle => "circle",
            EntityKind::Arc => "arc",
            EntityKind::Ellipse => "ellipse",
            EntityKind::Polyline => "polyline",
            EntityKind::Polygon => "polygon",
            EntityKind::Rect => "rectangle",
            EntityKind::RoundRect => "rounded rectangle",
            EntityKind::Slot => "slot",
            EntityKind::TextBox => "text box",
        }
    }
}

/// One primitive piece of an entity's outline, as used by the derived anchors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    Line(Line),
    Ray(Ray),
    Seg(Segment),
    Arc(Arc),
}

impl Entity {
    pub fn kind(&self) -> EntityKind {
        match self {
            Entity::Point(_) => EntityKind::Point,
            Entity::Segment(_) => EntityKind::Segment,
            Entity::Line(_) => EntityKind::Line,
            Entity::Ray(_) => EntityKind::Ray,
            Entity::Circle(_) => EntityKind::Circle,
            Entity::Arc(_) => EntityKind::Arc,
            Entity::Ellipse(_) => EntityKind::Ellipse,
            Entity::Polyline(_) => EntityKind::Polyline,
            Entity::Polygon(_) => EntityKind::Polygon,
            Entity::Rect(_) => EntityKind::Rect,
            Entity::RoundRect(_) => EntityKind::RoundRect,
            Entity::Slot(_) => EntityKind::Slot,
            Entity::TextBox(_) => EntityKind::TextBox,
        }
    }

    /// Geometric degrees of freedom of the entity alone (a line has two, not the three of its
    /// point-and-direction parameters). The text of a text box is not a degree of freedom.
    pub fn dof(&self) -> u32 {
        let points = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).saturating_mul(2);
        match self {
            Entity::Point(_) | Entity::Line(_) => 2,
            Entity::Ray(_) | Entity::Circle(_) => 3,
            Entity::Segment(_) => 4,
            Entity::Arc(_) | Entity::Ellipse(_) | Entity::Rect(_) | Entity::Slot(_) | Entity::TextBox(_) => 5,
            Entity::RoundRect(_) => 6,
            Entity::Polyline(l) => points(l.points.len()),
            Entity::Polygon(g) => points(g.outer.len() + g.holes.iter().map(Vec::len).sum::<usize>()),
        }
    }

    /// The freedoms that are sizes and angles rather than coordinates: what `rigid` removes (radius;
    /// width, height and rotation; a line's or ray's direction; an arc's sweep).
    pub fn shape_dof(&self) -> u32 {
        match self {
            Entity::Point(_) | Entity::Segment(_) | Entity::Polyline(_) | Entity::Polygon(_) => 0,
            Entity::Line(_) | Entity::Ray(_) | Entity::Circle(_) => 1,
            Entity::Arc(_) | Entity::Ellipse(_) | Entity::Rect(_) | Entity::Slot(_) | Entity::TextBox(_) => 3,
            Entity::RoundRect(_) => 4,
        }
    }
    /// What is wrong with the entity's parameters, as user-facing sentences; empty when it is well formed.
    pub fn problems(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        match self {
            Entity::Point(_) | Entity::Line(_) | Entity::Ray(_) => {}
            Entity::Segment(s) => {
                if s.start == s.end {
                    out.push("the segment has zero length");
                }
            }
            Entity::Circle(c) => {
                if c.radius.0 <= 0 {
                    out.push("the radius must be positive");
                }
            }
            Entity::Arc(a) => {
                if a.radius.0 <= 0 {
                    out.push("the radius must be positive");
                }
                if a.sweep.0 <= 0 || a.sweep.0 > TURN {
                    out.push("the sweep must be above 0° and at most 360°");
                }
            }
            Entity::Ellipse(e) => {
                if e.rx.0 <= 0 || e.ry.0 <= 0 {
                    out.push("both semi-axes must be positive");
                }
            }
            Entity::Polyline(l) => {
                if l.points.len() < 2 {
                    out.push("a polyline needs at least two points");
                }
            }
            Entity::Polygon(g) => {
                if g.outer.len() < 3 {
                    out.push("a polygon needs at least three corners");
                }
                if g.holes.iter().any(|h| h.len() < 3) {
                    out.push("a hole needs at least three corners");
                }
            }
            Entity::Rect(r) | Entity::TextBox(TextBox { rect: r, .. }) => rect_problems(r, &mut out),
            Entity::RoundRect(r) => {
                rect_problems(&r.rect, &mut out);
                if r.radius.0 < 0 {
                    out.push("the corner radius must not be negative");
                }
                let shorter = i128::from(r.rect.width.0.min(r.rect.height.0));
                if 2 * i128::from(r.radius.0) > shorter {
                    out.push("the corner radius exceeds half the shorter side");
                }
            }
            Entity::Slot(s) => {
                if s.width.0 <= 0 {
                    out.push("the width must be positive");
                }
                if s.length.0 < s.width.0 {
                    out.push("the length must be at least the width");
                }
            }
        }
        out
    }

    /// The axis-aligned bounding box in the sketch's frame.
    pub fn bbox(&self) -> Result<BBox, AnchorFailure> {
        match self {
            Entity::Point(p) => Ok(BBox::point(p.at)),
            Entity::Segment(s) => BBox::of_points([s.start, s.end]),
            Entity::Line(_) | Entity::Ray(_) => Err(AnchorFailure::Unbounded),
            Entity::Circle(c) => BBox::point(c.center).grow(c.radius.0),
            Entity::Arc(a) => arc_bbox(a),
            Entity::Ellipse(e) => {
                let (hx, hy) = e.half_extents()?;
                BBox::point(e.center).grow_xy(hx, hy)
            }
            Entity::Polyline(l) => BBox::of_points(l.points.iter().copied()),
            Entity::Polygon(g) => BBox::of_points(g.outer.iter().copied()),
            Entity::Rect(r) | Entity::TextBox(TextBox { rect: r, .. }) => BBox::of_points(r.corners()?),
            Entity::RoundRect(r) => {
                let mut centers = Vec::with_capacity(4);
                for i in 0..4 {
                    centers.push(r.corner_arc(i)?.center);
                }
                BBox::of_points(centers)?.grow(r.radius.0)
            }
            Entity::Slot(s) => {
                BBox::of_points([s.arc_center(false)?, s.arc_center(true)?])?.grow(s.radius()?.0)
            }
        }
    }

    /// The entity in the parent frame. Sizes and angles stay exact; positions are rounded only for
    /// rotations that are not a multiple of 90°. A mirroring frame reverses the orientation of rings and
    /// keeps arcs counterclockwise by starting them at the image of their old end.
    pub fn transformed(&self, f: &Frame) -> Option<Entity> {
        let p = |q: Point2| f.apply_point(q);
        Some(match self {
            Entity::Point(x) => Entity::Point(Point { at: p(x.at)? }),
            Entity::Segment(s) => Entity::Segment(Segment::new(p(s.start)?, p(s.end)?)),
            Entity::Line(l) => Entity::Line(f.apply_line(*l)?),
            Entity::Ray(r) => Entity::Ray(Ray {
                origin: p(r.origin)?,
                dir: f.apply_dir(r.dir),
            }),
            Entity::Circle(c) => Entity::Circle(Circle {
                center: p(c.center)?,
                radius: c.radius,
            }),
            Entity::Arc(a) => {
                let start = if f.mirror {
                    f.apply_angle(a.end_angle())
                } else {
                    f.apply_angle(a.start)
                };
                Entity::Arc(Arc {
                    center: p(a.center)?,
                    start,
                    ..*a
                })
            }
            Entity::Ellipse(e) => Entity::Ellipse(Ellipse {
                center: p(e.center)?,
                rotation: f.apply_angle(e.rotation),
                ..*e
            }),
            Entity::Polyline(l) => Entity::Polyline(Polyline {
                points: map_points(&l.points, f)?,
            }),
            Entity::Polygon(g) => Entity::Polygon(Polygon {
                outer: map_points(&g.outer, f)?,
                holes: g
                    .holes
                    .iter()
                    .map(|h| map_points(h, f))
                    .collect::<Option<Vec<_>>>()?,
            }),
            Entity::Rect(r) => Entity::Rect(r.transformed(f)?),
            Entity::RoundRect(r) => Entity::RoundRect(RoundRect {
                rect: r.rect.transformed(f)?,
                radius: r.radius,
            }),
            Entity::Slot(s) => Entity::Slot(Slot {
                center: p(s.center)?,
                rotation: f.apply_angle(s.rotation),
                ..*s
            }),
            Entity::TextBox(t) => Entity::TextBox(TextBox {
                rect: t.rect.transformed(f)?,
                text: t.text.clone(),
            }),
        })
    }

    /// The outline as primitive pieces (a point has none). Zero-length pieces of degenerate shapes are left
    /// out.
    pub(crate) fn pieces(&self) -> Result<Vec<Piece>, AnchorFailure> {
        let mut out = Vec::new();
        match self {
            Entity::Point(_) => {}
            Entity::Segment(s) => out.push(Piece::Seg(*s)),
            Entity::Line(l) => out.push(Piece::Line(*l)),
            Entity::Ray(r) => out.push(Piece::Ray(*r)),
            Entity::Circle(c) => out.push(Piece::Arc(Arc::full(c.center, c.radius))),
            Entity::Arc(a) => out.push(Piece::Arc(*a)),
            Entity::Ellipse(_) => return Err(AnchorFailure::Unsupported),
            Entity::Polyline(l) => {
                for i in 0..l.points.len().saturating_sub(1) {
                    push_seg(&mut out, l.edge(i)?);
                }
            }
            Entity::Polygon(g) => {
                for ring in core::iter::once(&g.outer).chain(g.holes.iter()) {
                    for i in 0..ring.len() {
                        push_seg(&mut out, ring_edge(ring, i)?);
                    }
                }
            }
            Entity::Rect(r) | Entity::TextBox(TextBox { rect: r, .. }) => {
                for i in 0..4 {
                    push_seg(&mut out, r.edge(i)?);
                }
            }
            Entity::RoundRect(r) => {
                for i in 0..4 {
                    push_seg(&mut out, r.straight_edge(i)?);
                    if r.radius.0 > 0 {
                        out.push(Piece::Arc(r.corner_arc(i)?));
                    }
                }
            }
            Entity::Slot(s) => {
                push_seg(&mut out, s.side(0)?);
                out.push(Piece::Arc(s.end_arc(true)?));
                push_seg(&mut out, s.side(1)?);
                out.push(Piece::Arc(s.end_arc(false)?));
            }
        }
        Ok(out)
    }
}

fn push_seg(out: &mut Vec<Piece>, s: Segment) {
    if s.start != s.end {
        out.push(Piece::Seg(s));
    }
}

fn rect_problems(r: &Rect, out: &mut Vec<&'static str>) {
    if r.width.0 <= 0 || r.height.0 <= 0 {
        out.push("width and height must be positive");
    }
}

fn map_points(points: &[Point2], f: &Frame) -> Option<Vec<Point2>> {
    points.iter().map(|p| f.apply_point(*p)).collect()
}

fn arc_bbox(a: &Arc) -> Result<BBox, AnchorFailure> {
    let mut points = vec![a.point_at_angle(a.start)?, a.point_at_angle(a.end_angle())?];
    for q in 0..4 {
        let dir = Angle(q * QUARTER);
        if a.contains_angle(dir) {
            points.push(a.point_at_angle(dir)?);
        }
    }
    BBox::of_points(points)
}

/// The point at direction `a` on the circle around `center`; exact for multiples of 90°.
pub(crate) fn on_circle(center: Point2, radius: Nm, a: Angle) -> Result<Point2, AnchorFailure> {
    place(center, a.normalized(), i128::from(radius.0), 0, 1).ok_or(AnchorFailure::Overflow)
}

/// An axis-aligned bounding box, `min <= max` componentwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BBox {
    pub min: Point2,
    pub max: Point2,
}

impl BBox {
    pub fn point(p: Point2) -> BBox {
        BBox { min: p, max: p }
    }

    /// The box around all points; `Degenerate` for none.
    pub fn of_points(points: impl IntoIterator<Item = Point2>) -> Result<BBox, AnchorFailure> {
        let mut it = points.into_iter();
        let first = it.next().ok_or(AnchorFailure::Degenerate)?;
        Ok(it.fold(BBox::point(first), |b, p| b.union(BBox::point(p))))
    }

    pub fn union(self, other: BBox) -> BBox {
        BBox {
            min: pt(self.min.x.0.min(other.min.x.0), self.min.y.0.min(other.min.y.0)),
            max: pt(self.max.x.0.max(other.max.x.0), self.max.y.0.max(other.max.y.0)),
        }
    }

    /// Grown by `d` on every side.
    pub fn grow(self, d: i64) -> Result<BBox, AnchorFailure> {
        self.grow_xy(d, d)
    }

    pub fn grow_xy(self, dx: i64, dy: i64) -> Result<BBox, AnchorFailure> {
        let ovf = AnchorFailure::Overflow;
        let min = pt(
            self.min.x.0.checked_sub(dx).ok_or(ovf.clone())?,
            self.min.y.0.checked_sub(dy).ok_or(ovf.clone())?,
        );
        let max = pt(
            self.max.x.0.checked_add(dx).ok_or(ovf.clone())?,
            self.max.y.0.checked_add(dy).ok_or(ovf)?,
        );
        Ok(BBox { min, max })
    }

    pub fn width(&self) -> Nm {
        Nm(self.max.x.0.saturating_sub(self.min.x.0))
    }

    pub fn height(&self) -> Nm {
        Nm(self.max.y.0.saturating_sub(self.min.y.0))
    }

    /// The center, rounded as `Point2::midpoint` rounds.
    pub fn center(&self) -> Point2 {
        self.min.midpoint(self.max)
    }

    /// The point of the box in compass direction `c` (`bbox.ne`, …): corners, or edge midpoints.
    pub fn at(&self, c: Compass) -> Point2 {
        let m = self.center();
        let (x, y) = match c {
            Compass::N => (m.x, self.max.y),
            Compass::Ne => (self.max.x, self.max.y),
            Compass::E => (self.max.x, m.y),
            Compass::Se => (self.max.x, self.min.y),
            Compass::S => (m.x, self.min.y),
            Compass::Sw => (self.min.x, self.min.y),
            Compass::W => (self.min.x, m.y),
            Compass::Nw => (self.min.x, self.max.y),
        };
        Point2 { x, y }
    }
}
