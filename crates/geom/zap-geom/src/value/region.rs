//! Areas: closed outlines of lines and arcs, and the operations of the polygon kernel on them.

use zap_base::abi::{self, Segment};
use zap_base::num::round::{div_round_half_away_i64, round_f64_to_i64};
use zap_base::num::{Bound, Nm, Point2, Rational, Vec2, math};

use super::outline::{self, Moments, Piece, delta, gap};
use super::{Curve, GeomError, Motion, about, checked, snap, tolerance};
use crate::poly::{BoolOp, Join, Rect, Shape};

/// An area, possibly empty. Outer outlines turn counter-clockwise and holes clockwise, so the area is on the left of
/// every edge; no two outlines cross.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Region {
    outlines: Vec<Curve>,
    slack: Nm,
    construction: bool,
}

impl Region {
    /// `half_w` and `half_h` to each side of the center. A radius rounds the corners.
    pub fn rect(at: Point2, half_w: Nm, half_h: Nm, radius: Nm) -> Result<Region, GeomError> {
        if half_w.0 < 1 || half_h.0 < 1 {
            return Err(GeomError::not_positive());
        }
        if radius.0 < 0 || radius > half_w.min(half_h) {
            return Err(GeomError::radius_too_large());
        }
        let p = |x: i64, y: i64| -> Result<Point2, GeomError> {
            let x = at.x.0.checked_add(x).ok_or_else(GeomError::out_of_range)?;
            let y = at.y.0.checked_add(y).ok_or_else(GeomError::out_of_range)?;
            checked(Point2::new(Nm(x), Nm(y)))
        };
        let (w, h, r) = (half_w.0, half_h.0, radius.0);
        let line = |x, y| p(x, y).map(|end| Segment::Line { end });
        let mut segments = Vec::new();
        for (sx, sy) in [(1, -1), (1, 1), (-1, 1), (-1, -1)] {
            // Along the edge before the corner to its rounding, then around it.
            let (before, after) = if sx * sy < 0 {
                ((sx * (w - r), sy * h), (sx * w, sy * (h - r)))
            } else {
                ((sx * w, sy * (h - r)), (sx * (w - r), sy * h))
            };
            segments.push(line(before.0, before.1)?);
            if r > 0 {
                segments.push(Segment::Arc {
                    end: p(after.0, after.1)?,
                    center: p(sx * (w - r), sy * (h - r))?,
                    ccw: true,
                });
            }
        }
        let start = p(-(w - r), -h)?;
        Ok(Region::one(Curve::new(start, &segments, true)?))
    }

    /// The rectangle between two opposite corners, the least first.
    pub fn between(min: Point2, max: Point2) -> Result<Region, GeomError> {
        if min.x >= max.x || min.y >= max.y {
            return Err(GeomError::not_positive());
        }
        let corners = [
            min,
            Point2::new(max.x, min.y),
            max,
            Point2::new(min.x, max.y),
            min,
        ];
        Ok(Region::one(Curve::polyline(&corners)?))
    }

    /// The smallest rectangle around all areas, grown by `margin` on every side.
    pub fn bounds(areas: &[&Region], margin: Nm) -> Result<Region, GeomError> {
        let mut found: Option<Rect> = None;
        for area in areas.iter().filter(|a| !a.is_empty()) {
            let b = area.bbox()?;
            let f = found.get_or_insert(b);
            f.min = Point2::new(f.min.x.min(b.min.x), f.min.y.min(b.min.y));
            f.max = Point2::new(f.max.x.max(b.max.x), f.max.y.max(b.max.y));
        }
        let found = found.ok_or_else(GeomError::no_area)?;
        let corner = |p: Point2, by: Nm| {
            p.checked_add(Vec2::new(by, by))
                .ok_or_else(GeomError::out_of_range)
        };
        Region::between(corner(found.min, Nm(-margin.0))?, corner(found.max, margin)?)
    }

    pub fn circle(center: Point2, radius: Nm) -> Result<Region, GeomError> {
        if radius.0 < 1 {
            return Err(GeomError::not_positive());
        }
        let from = center.x.checked_sub(radius).ok_or_else(GeomError::out_of_range)?;
        let from = Point2::new(from, center.y);
        Ok(Region::one(Curve::arc(from, from, center)?))
    }

    /// The area inside the lines through the points; what they enclose twice counts once.
    pub fn polygon(points: &[Point2]) -> Result<Region, GeomError> {
        if points.len() < 3 {
            return Err(GeomError::too_few_points());
        }
        let shape = Shape::polygon(points)?;
        if shape.is_empty() {
            return Err(GeomError::no_area());
        }
        Region::from_shape(&shape, Nm::ZERO)
    }

    /// What is at most `half` away from the line between two points.
    pub fn slot(from: Point2, to: Point2, half: Nm) -> Result<Region, GeomError> {
        if half.0 < 1 {
            return Err(GeomError::not_positive());
        }
        if from == to {
            return Region::circle(from, half);
        }
        let v = to
            .checked_sub(from)
            .ok_or_else(GeomError::out_of_range)?
            .rotate_quarter(1);
        let scale = half.0 as f64 / gap(from, to);
        let left = snap(v.x.0 as f64 * scale, v.y.0 as f64 * scale)?;
        let side = |p: Point2, sign: i64| {
            checked(Point2::new(
                Nm(p.x.0 + sign * left.x.0),
                Nm(p.y.0 + sign * left.y.0),
            ))
        };
        let round = |end, center| Segment::Arc {
            end,
            center,
            ccw: true,
        };
        let segments = [
            Segment::Line { end: side(to, -1)? },
            round(side(to, 1)?, to),
            Segment::Line { end: side(from, 1)? },
            round(side(from, -1)?, from),
        ];
        Ok(Region::one(Curve::new(side(from, -1)?, &segments, true)?))
    }

    /// What a curve encloses; an open one is closed by a line.
    pub fn closed(curve: &Curve) -> Result<Region, GeomError> {
        let mut segments = curve.segments().to_vec();
        if curve.end() != curve.start() {
            segments.push(Segment::Line { end: curve.start() });
        }
        let ring = Curve::new(curve.start(), &segments, true)?.with(curve.slack(), curve.is_construction());
        let shape = Shape::polygon(&ring.flatten()?)?;
        let construction = curve.is_construction();
        let mut region = Region::assemble(vec![ring], &shape)?;
        region.construction = construction;
        Ok(region)
    }

    /// The area between outlines: one inside another is a hole.
    pub fn from_outlines(outlines: Vec<Curve>) -> Result<Region, GeomError> {
        let rings = outlines
            .iter()
            .map(|c| {
                if c.is_closed() {
                    c.flatten()
                } else {
                    Err(GeomError::not_closed())
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        if rings.is_empty() {
            return Ok(Region::default());
        }
        let shape = Shape::from_contours(&rings)?;
        Region::assemble(outlines, &shape)
    }

    /// Keeps the outlines where `shape`, the area of their chords, has the same rings, else takes its rings.
    fn assemble(outlines: Vec<Curve>, shape: &Shape) -> Result<Region, GeomError> {
        if shape.is_empty() {
            return Err(GeomError::no_area());
        }
        let slack = outlines.iter().map(Curve::slack).max().unwrap_or(Nm::ZERO);
        let curved = outlines.iter().flat_map(Curve::pieces).any(|p| p.arc.is_some());
        if !curved {
            return Region::from_shape(shape, slack);
        }
        let mut given = Vec::with_capacity(outlines.len());
        for outline in &outlines {
            let area = Point2::ring_area2(&outline.flatten()?).ok_or_else(GeomError::out_of_range)?;
            given.push((area, outline));
        }
        let mut kept = Vec::with_capacity(given.len());
        for ring in shape.rings() {
            let area = ring.double_area();
            let Some(at) = given.iter().position(|(a, _)| a.abs() == area.abs()) else {
                break;
            };
            let (a, outline) = given.swap_remove(at);
            kept.push(if (a < 0) == (area < 0) {
                canonical(outline)
            } else {
                canonical(&outline.reversed())
            });
        }
        if given.is_empty() && kept.len() == shape.rings().count() {
            return Ok(Region {
                outlines: kept,
                slack,
                construction: false,
            });
        }
        // They cross or touch: what the chords enclose.
        let radius = outlines.iter().flat_map(Curve::pieces).filter_map(|p| p.arc());
        let widest = radius.map(|a| a.radii.0).fold(0.0, f64::max);
        Region::from_shape(shape, slack.max(tolerance(widest)))
    }

    /// The polygons of the kernel, whose edges lie within `slack` of those they stand for.
    pub fn from_shape(shape: &Shape, slack: Nm) -> Result<Region, GeomError> {
        let outlines = shape.rings().map(|ring| {
            let mut points = ring.points().to_vec();
            points.extend(ring.points().first());
            let mut curve = Curve::polyline(&points)?;
            if !curve.is_closed() {
                curve = Curve::new(curve.start(), curve.segments(), true)?;
            }
            Ok(curve)
        });
        Ok(Region {
            outlines: outlines.collect::<Result<_, GeomError>>()?,
            slack,
            construction: false,
        })
    }

    fn one(outline: Curve) -> Region {
        Region {
            outlines: vec![canonical(&outline)],
            ..Region::default()
        }
    }

    /// Outer outlines, each followed by its holes.
    pub fn outlines(&self) -> &[Curve] {
        &self.outlines
    }

    pub fn is_empty(&self) -> bool {
        self.outlines.is_empty()
    }

    /// How far the edges may lie from the true ones: 0 as long as no arc became chords.
    pub fn slack(&self) -> Nm {
        self.slack
    }

    pub fn is_construction(&self) -> bool {
        self.construction
    }

    pub fn as_construction(mut self) -> Region {
        self.construction = true;
        self
    }

    pub(super) fn pieces(&self) -> impl Iterator<Item = Piece> + '_ {
        self.outlines.iter().flat_map(Curve::pieces)
    }

    fn widest(&self) -> Option<f64> {
        self.pieces()
            .filter_map(|p| p.arc())
            .map(|a| a.radii.0)
            .reduce(f64::max)
    }

    /// The area for the polygon kernel: arcs as chords.
    pub fn shape(&self) -> Result<Shape, GeomError> {
        let rings = self.outlines.iter().map(Curve::flatten);
        Ok(Shape::from_contours(&rings.collect::<Result<Vec<_>, _>>()?)?)
    }

    /// How far the edges of [`Region::shape`] may lie from the true ones.
    fn shape_slack(&self) -> Nm {
        self.slack.max(self.widest().map_or(Nm::ZERO, tolerance))
    }

    /// The outline of an area with exactly one.
    pub fn boundary(&self) -> Result<Curve, GeomError> {
        match self.outlines.as_slice() {
            [one] => Ok(one.clone().with(self.slack, self.construction)),
            _ => Err(GeomError::many_outlines()),
        }
    }

    // ---- set operations --------------------------------------------------------------------------------------------

    pub fn boolean(&self, other: &Region, op: BoolOp) -> Result<Region, GeomError> {
        let shape = self.shape()?.boolean(&other.shape()?, op);
        Region::made_of(&shape, &[self, other])
    }

    pub fn union(areas: &[&Region]) -> Result<Region, GeomError> {
        if let [one] = areas {
            return Ok((*one).clone());
        }
        let shapes = areas.iter().map(|a| a.shape()).collect::<Result<Vec<_>, _>>()?;
        Region::made_of(&Shape::union_all(&shapes), areas)
    }

    fn made_of(shape: &Shape, from: &[&Region]) -> Result<Region, GeomError> {
        let mut slack = from.iter().map(|r| r.shape_slack()).max().unwrap_or(Nm::ZERO);
        // Edges that are not parallel to an axis cross between the nanometres.
        if from.iter().any(|r| r.is_oblique()) {
            slack = slack.max(Nm(1));
        }
        let mut out = Region::from_shape(shape, slack)?;
        out.construction = from.iter().any(|r| r.construction);
        Ok(out)
    }

    fn is_oblique(&self) -> bool {
        self.pieces()
            .any(|p| p.arc.is_some() || (p.from.x != p.to.x && p.from.y != p.to.y))
    }

    // ---- offsets -----------------------------------------------------------------------------------------------------

    /// Grown by `by` with round corners, shrunk if negative.
    pub fn offset(&self, by: Nm) -> Result<Region, GeomError> {
        if by.0 == 0 {
            return Ok(self.clone());
        }
        let shape = self.shape()?;
        let fine = tolerance(by.0 as f64);
        let mut slack = self.shape_slack();
        // Corners that open up become arcs: outer ones of a growing area, inner ones of a shrinking area.
        let opens = shape.rings().any(|ring| {
            let points = ring.points();
            (0..points.len()).any(|i| {
                let turn = Point2::orientation(
                    points[i],
                    points[(i + 1) % points.len()],
                    points[(i + 2) % points.len()],
                );
                if by.0 > 0 { turn.is_gt() } else { turn.is_lt() }
            })
        });
        if opens {
            slack = slack.max(fine);
        }
        if self.is_oblique() {
            slack = Nm(slack.0 + 1);
        }
        let mut out = Region::from_shape(&shape.offset(by, Join::Round, fine)?, slack)?;
        out.construction = self.construction;
        Ok(out)
    }

    /// The band of `width` inside the edge.
    pub fn outline(&self, width: Nm) -> Result<Region, GeomError> {
        if width.0 < 1 {
            return Err(GeomError::not_positive());
        }
        self.boolean(&self.offset(Nm(-width.0))?, BoolOp::Difference)
    }

    /// Rounds the corners that point outward. Between straight edges that are long enough the roundings are arcs; else
    /// it is what a disk of the radius covers inside the area, as chords.
    pub fn fillet(&self, radius: Nm) -> Result<Region, GeomError> {
        if radius.0 < 0 {
            return Err(GeomError::radius_too_large());
        }
        if radius.0 == 0 {
            return Ok(self.clone());
        }
        let rounded = self.outlines.iter().map(|o| rounded(o, radius));
        if let Some(outlines) = rounded.collect::<Option<Vec<_>>>() {
            return Ok(Region {
                outlines,
                ..self.clone()
            });
        }
        self.offset(Nm(-radius.0))?.offset(radius)
    }

    pub fn map(&self, motion: &Motion) -> Result<Region, GeomError> {
        let outlines = self.outlines.iter().map(|outline| {
            let moved = outline.map(motion)?;
            Ok(canonical(&if motion.flips() { moved.reversed() } else { moved }))
        });
        let mut slack = self.slack;
        if !motion.is_exact() {
            slack = Nm(slack.0 + 1);
        }
        Ok(Region {
            outlines: outlines.collect::<Result<_, GeomError>>()?,
            slack,
            construction: self.construction,
        })
    }

    // ---- measures ------------------------------------------------------------------------------------------------------

    fn moments(&self) -> Result<(Point2, Moments), GeomError> {
        let origin = self.outlines.first().ok_or_else(GeomError::no_area)?.start();
        let mut moments = Moments::default();
        for piece in self.pieces() {
            moments.add(&piece, origin).ok_or_else(GeomError::out_of_range)?;
        }
        Ok((origin, moments))
    }

    /// In square nanometres.
    pub fn area(&self) -> Result<Bound, GeomError> {
        if self.is_empty() {
            return Ok(Bound::ZERO);
        }
        let (_, moments) = self.moments()?;
        if self.slack == Nm::ZERO
            && !moments.has_arcs
            && let Some(area) = Rational::new(moments.polygon.0, 2)
        {
            return Ok(Bound::Exact(area));
        }
        let edges: f64 = self.pieces().map(|p| p.length()).sum();
        let loose = self.slack.0 as f64 + if moments.has_arcs { 2.0 } else { 0.0 };
        let area = moments.area();
        Ok(about(area, edges * loose + area.abs() * 1e-12))
    }

    pub fn centroid(&self) -> Result<Point2, GeomError> {
        let (o, m) = self.moments()?;
        let (double, mx, my) = m.polygon;
        if !m.has_arcs {
            // `o + (m / 6) / (double / 2)`
            let den = double.checked_mul(3).ok_or_else(GeomError::out_of_range)?;
            let at = |o: Nm, m: i128| {
                let sum = i128::from(o.0).checked_mul(den)?.checked_add(m)?;
                div_round_half_away_i64(sum, den).map(Nm)
            };
            let (x, y) = (at(o.x, mx), at(o.y, my));
            return checked(Point2::new(
                x.ok_or_else(GeomError::out_of_range)?,
                y.ok_or_else(GeomError::out_of_range)?,
            ));
        }
        let area = m.area();
        let at = |o: Nm, m: i128, arcs: f64| o.0 as f64 + (m as f64 / 6.0 + arcs) / area;
        snap(at(o.x, mx, m.arcs.1), at(o.y, my, m.arcs.2))
    }

    /// The smallest box around it.
    pub fn bbox(&self) -> Result<Rect, GeomError> {
        let mut found: Option<Rect> = None;
        for piece in self.pieces() {
            for p in piece.extremes()? {
                let b = found.get_or_insert(Rect { min: p, max: p });
                b.min = Point2::new(b.min.x.min(p.x), b.min.y.min(p.y));
                b.max = Point2::new(b.max.x.max(p.x), b.max.y.max(p.y));
            }
        }
        found.ok_or_else(GeomError::no_area)
    }

    /// The centre, the half sides and the corner radius, where the area is a rectangle of whole nanometres to each side.
    pub fn rounded_rect(&self) -> Option<(Point2, (Nm, Nm), Nm)> {
        let [outline] = self.outlines.as_slice() else {
            return None;
        };
        let b = self.bbox().ok()?;
        let (w, h) = (b.max.x.0 - b.min.x.0, b.max.y.0 - b.min.y.0);
        if w % 2 != 0 || h % 2 != 0 || outline.segments().len() > 8 {
            return None;
        }
        let center = b.min.midpoint(b.max);
        let radius = outline.segments().iter().find_map(|s| match s {
            // Of a round corner one end lies beside its centre along an axis.
            Segment::Arc { end, center, .. } => {
                Some(Nm((end.x.0 - center.x.0).abs().max((end.y.0 - center.y.0).abs())))
            }
            Segment::Line { .. } => None,
        });
        let sides = (Nm(w / 2), Nm(h / 2));
        let radius = radius.unwrap_or(Nm::ZERO);
        let same = |area: Result<Region, GeomError>| area.is_ok_and(|area| area.outlines == self.outlines);
        let is = same(Region::rect(center, sides.0, sides.1, radius))
            || sides == (radius, radius) && same(Region::circle(center, radius));
        is.then_some((center, sides, radius))
    }

    /// The center and the radius, where the area is a disc.
    pub fn as_circle(&self) -> Option<(Point2, Nm)> {
        let [outline] = self.outlines.as_slice() else {
            return None;
        };
        let Some(Segment::Arc { center, .. }) = outline.segments().first() else {
            return None;
        };
        // An outline that is closed by arcs around one center is the whole circle.
        let around = |s: &Segment| matches!(s, Segment::Arc { center: c, .. } if c == center);
        if !outline.segments().iter().all(around) {
            return None;
        }
        let end = outline.start();
        let (x, y) = ((end.x.0 - center.x.0) as f64, (end.y.0 - center.y.0) as f64);
        let radius = round_f64_to_i64(math::hypot(x, y))?;
        Some((*center, Nm(radius)))
    }
    /// Inside and not on the edge.
    pub(super) fn holds_inside(&self, p: Point2) -> bool {
        self.contains(p) && !self.pieces().any(|piece| on_piece(&piece, p))
    }

    /// Inside or on the edge; on an arc, within a nanometre of it.
    pub fn contains(&self, p: Point2) -> bool {
        let mut crossings = 0;
        for piece in self.pieces() {
            if on_piece(&piece, p) {
                return true;
            }
            crossings += piece.crossings(p);
        }
        crossings % 2 == 1
    }
}

fn on_piece(piece: &Piece, p: Point2) -> bool {
    let Some(arc) = piece.arc() else {
        let between = |a: Nm, b: Nm, v: Nm| a.min(b) <= v && v <= a.max(b);
        return Point2::orientation(piece.from, piece.to, p).is_eq()
            && between(piece.from.x, piece.to.x, p.x)
            && between(piece.from.y, piece.to.y, p.y);
    };
    let (x, y) = delta(arc.center, p);
    let (x, y) = (x as f64, y as f64);
    (math::hypot(x, y) - arc.radii.0).abs() <= 1.0 && arc.covers(math::atan2(y, x))
}

/// The same outline from its least corner on, so that equal areas are equal values.
fn canonical(outline: &Curve) -> Curve {
    let mut pieces: Vec<Piece> = outline.pieces().collect();
    let least = pieces.iter().enumerate().min_by_key(|(_, p)| p.from);
    let at = least.map_or(0, |(i, _)| i);
    pieces.rotate_left(at);
    let segments: Vec<Segment> = pieces.iter().map(Piece::segment).collect();
    let start = pieces.first().map_or(outline.start(), |p| p.from);
    // A rotation of a valid closed curve is one.
    Curve::new(start, &segments, true)
        .map(|c| c.with(outline.slack(), outline.is_construction()))
        .unwrap_or_else(|_| outline.clone())
}

/// The outline with arcs at its left turns; `None` with other arcs in it or where an edge is too short.
fn rounded(outline: &Curve, radius: Nm) -> Option<Curve> {
    let pieces: Vec<Piece> = outline.pieces().collect();
    let n = pieces.len();
    if pieces.iter().any(|p| p.arc.is_some()) {
        return None;
    }
    let r = radius.0 as f64;
    let unit = |p: &Piece| {
        let (x, y) = delta(p.from, p.to);
        let length = gap(p.from, p.to);
        (x as f64 / length, y as f64 / length)
    };
    // How much the corner at the end of each edge takes of both its edges.
    let cuts: Vec<f64> = (0..n)
        .map(|i| {
            let (u, v) = (unit(&pieces[i]), unit(&pieces[(i + 1) % n]));
            let turn = math::atan2(u.0 * v.1 - u.1 * v.0, u.0 * v.0 + u.1 * v.1);
            if turn > 0.0 {
                r * math::tan(turn / 2.0)
            } else {
                0.0
            }
        })
        .collect();
    let mut segments = Vec::with_capacity(2 * n);
    for i in 0..n {
        let edge = &pieces[i];
        let (before, after) = (cuts[(i + n - 1) % n], cuts[i]);
        if before + after > gap(edge.from, edge.to) + 0.5 {
            return None;
        }
        if after <= 0.0 {
            segments.push(Segment::Line { end: edge.to });
            continue;
        }
        let (u, v) = (unit(edge), unit(&pieces[(i + 1) % n]));
        let corner = (edge.to.x.0 as f64, edge.to.y.0 as f64);
        let from = (corner.0 - u.0 * after, corner.1 - u.1 * after);
        segments.push(Segment::Line {
            end: snap(from.0, from.1).ok()?,
        });
        segments.push(Segment::Arc {
            end: snap(corner.0 + v.0 * after, corner.1 + v.1 * after).ok()?,
            center: snap(from.0 - u.1 * r, from.1 + u.0 * r).ok()?,
            ccw: true,
        });
    }
    let start = segments.last()?.end();
    let curve = Curve::new(start, &segments, true).ok()?;
    Some(canonical(&curve))
}

/// The length around the area, holes included.
impl Region {
    pub fn perimeter(&self) -> Bound {
        outline::length(self.pieces(), self.slack)
    }
}

impl From<&Region> for abi::Region {
    fn from(region: &Region) -> abi::Region {
        abi::Region(region.outlines.iter().map(abi::Curve::from).collect())
    }
}

impl TryFrom<&abi::Region> for Region {
    type Error = GeomError;
    fn try_from(region: &abi::Region) -> Result<Region, GeomError> {
        Region::from_outlines(region.0.iter().map(Curve::try_from).collect::<Result<_, _>>()?)
    }
}
