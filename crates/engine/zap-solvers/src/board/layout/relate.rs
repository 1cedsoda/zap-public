//! The relations as constraints of the sketch that places parts. What they mean says
//! [`zap_geom::board::relation`]; a constraint here is at least as strict, so what the sketch meets holds there, and what
//! it has no constraint for is only judged:
//!
//! - an area that is not convex, for `inside`;
//! - the areas of `compact` and `loop`, for which parts are pulled together;
//! - axes of a module that is not turned by quarters.

use std::collections::BTreeSet;

use zap_base::diag::Span;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, Vec2};
use zap_geom::board::relation::{Judge, Pad, between, nearest, places};
use zap_geom::sketch::{
    AnchorRole, AnchorValue, Axis, Constraint, ConstraintKind, Entity, Frame, Polygon, Polyline, Rect, Ref,
    Segment, Sketch, Target,
};
use zap_geom::solve::Soft;
use zap_model::{
    Arrangement, BoardLayout, LayoutConstraint, LayoutRule, LengthBound, Path, PlaceAnchor, PlaceAxis,
    RuleEnd, ZoneShape,
};

use super::{Builder, bound_target, is_convex, rule_text};
use crate::board::tracks::triangles;

/// Beyond this and twice the asked distance two parts do not meet in one solve.
const FAR: i64 = 10_000_000;
/// The room between the courtyards of an arrangement whose step nobody states.
const FREE_GAP: i64 = 500_000;

/// The axis of the board an axis of a frame points along, and whether the same way; `None` between the axes.
fn board_axis(frame: &Frame, axis: PlaceAxis) -> Option<(Axis, bool)> {
    const LONG: i64 = 1_000_000;
    let along = match axis {
        PlaceAxis::X => Vec2::new(Nm(LONG), Nm::ZERO),
        PlaceAxis::Y => Vec2::new(Nm::ZERO, Nm(LONG)),
    };
    let on = frame.apply_vec(along)?;
    match (on.x.0, on.y.0) {
        (LONG, 0) => Some((Axis::X, true)),
        (x, 0) if x == -LONG => Some((Axis::X, false)),
        (0, LONG) => Some((Axis::Y, true)),
        (0, y) if y == -LONG => Some((Axis::Y, false)),
        _ => None,
    }
}

/// An offset seen from the other side.
fn turned(bound: LengthBound) -> LengthBound {
    match bound {
        LengthBound::Equal(v) => LengthBound::Equal(Nm(-v.0)),
        LengthBound::AtMost(v) => LengthBound::AtLeast(Nm(-v.0)),
        LengthBound::AtLeast(v) => LengthBound::AtMost(Nm(-v.0)),
    }
}

pub(super) fn boxed(points: &[Point2]) -> Option<Rect> {
    let (x, y) = (points.iter().map(|p| p.x.0), points.iter().map(|p| p.y.0));
    let (x0, x1, y0, y1) = (x.clone().min()?, x.max()?, y.clone().min()?, y.max()?);
    let center = Point2::new(Nm(x0 + (x1 - x0) / 2), Nm(y0 + (y1 - y0) / 2));
    // An odd side is rounded up, so the box still covers the points.
    let side = |from: i64, to: i64| Nm((to - from + 1).max(2));
    Some(Rect::new(center, side(x0, x1), side(y0, y1)))
}

/// How far two boxes are apart along the axis where they are farther.
fn far(a: &Rect, b: &Rect) -> i64 {
    let gap = |ca: Nm, wa: Nm, cb: Nm, wb: Nm| (ca.0 - cb.0).abs() - (wa.0 + wb.0) / 2;
    gap(a.center.x, a.width, b.center.x, b.width).max(gap(a.center.y, a.height, b.center.y, b.height))
}

/// The least distance from the center of a pad to its edge.
fn inner(pad: &Pad) -> i64 {
    let near = between(&[pad.center], &pad.outline).map_or(0.0, |(far, ..)| far);
    // A center beside the copper says nothing about how close the edge is.
    round_f64_to_i64(near.floor())
        .unwrap_or(0)
        .saturating_sub(1)
        .max(0)
}

/// The constraints of one relation, on a sketch that has a box for every part of `b`.
pub(super) struct Relate<'s, 'j> {
    pub b: &'s mut Builder,
    pub sketch: &'s mut Sketch,
    pub judge: &'j Judge<'j>,
    /// Counts what is added beside the parts.
    pub extra: usize,
}

impl Relate<'_, '_> {
    fn add(&mut self, kind: ConstraintKind, of: &LayoutConstraint) {
        self.sketch
            .constrain(Constraint::new(kind, of.span).labelled(rule_text(&of.rule)));
    }

    fn name(&mut self) -> String {
        self.extra += 1;
        format!("related{}_", self.extra)
    }

    /// Something that does not move.
    fn fixed(&mut self, shape: Entity, span: Span) -> Option<Ref> {
        let name = self.name();
        self.sketch.add_construction(name.clone(), shape, span).ok()?;
        self.sketch
            .constrain(Constraint::detached(ConstraintKind::Fixed(Ref::entity(
                name.clone(),
            ))));
        Some(Ref::entity(name))
    }

    /// A box on the part `i`, grown by `by` on each side, that moves with it.
    fn body(&mut self, i: usize, rect: &Rect, by: Nm, span: Span) -> Option<Ref> {
        let (movable, own) = self.b.parts.get(i).map(|p| (p.movable, p.rect))?;
        if by == Nm::ZERO && *rect == own {
            return Some(Ref::entity(self.b.parts.get(i)?.name.clone()));
        }
        let side = |v: Nm| Nm(v.0.saturating_add(by.0.saturating_mul(2)));
        let grown = Rect::new(rect.center, side(rect.width), side(rect.height));
        if !movable {
            return self.fixed(Entity::Rect(grown), span);
        }
        let at = self.b.local(i, rect.center)?;
        let name = self.name();
        self.sketch
            .add_construction(name.clone(), Entity::Rect(grown), span)
            .ok()?;
        self.sketch
            .constrain(Constraint::detached(ConstraintKind::Rigid(Ref::entity(
                name.clone(),
            ))));
        let center = Ref::anchor(name.clone(), AnchorRole::Center);
        self.sketch
            .constrain(Constraint::detached(ConstraintKind::Coincident(center, at)));
        Some(Ref::entity(name))
    }

    /// What an end occupies: a box for each part, or for each pad of a pin.
    fn boxes(&self, end: &RuleEnd) -> Vec<(usize, Rect)> {
        match end {
            RuleEnd::Parts { parts, .. } => {
                let known = parts.iter().filter_map(|p| self.b.by_path.get(p));
                known
                    .filter_map(|i| Some((*i, self.b.parts.get(*i)?.rect)))
                    .collect()
            }
            _ => {
                let pads = self.judge.pads(end);
                let known = pads
                    .iter()
                    .filter_map(|p| Some((*self.b.by_path.get(&p.part)?, boxed(&p.outline)?)));
                known.collect()
            }
        }
    }

    fn moves(&self, i: usize) -> bool {
        self.b.parts.get(i).is_some_and(|p| p.movable)
    }

    pub fn constrain(&mut self, of: &LayoutConstraint) {
        let span = of.span;
        let frame = self.judge.frame(&of.scope);
        match &of.rule {
            LayoutRule::Dist { a, b, axis, bound } => {
                let (Some(a), Some(b)) = (
                    self.b.anchor(a, self.judge, span),
                    self.b.anchor(b, self.judge, span),
                ) else {
                    return;
                };
                let Some(axis) = axis else {
                    let value = bound_target(*bound);
                    self.add(ConstraintKind::Dist { a, b, value }, of);
                    return;
                };
                let Some((axis, same)) = board_axis(&frame, *axis) else {
                    return;
                };
                let value = bound_target(if same { *bound } else { turned(*bound) });
                let kind = match axis {
                    Axis::X => ConstraintKind::DistX { a, b, value },
                    Axis::Y => ConstraintKind::DistY { a, b, value },
                };
                self.add(kind, of);
            }
            LayoutRule::Align { axis, anchors } => {
                if let (Some(refs), Some((axis, _))) =
                    (self.anchors(anchors, span), board_axis(&frame, *axis))
                {
                    self.add(ConstraintKind::Align { axis, refs }, of);
                }
            }
            LayoutRule::Order {
                axis,
                anchors,
                descending,
            } => {
                let (Some(mut refs), Some((axis, same))) =
                    (self.anchors(anchors, span), board_axis(&frame, *axis))
                else {
                    return;
                };
                if same == *descending {
                    refs.reverse();
                }
                if refs.len() > 1 {
                    self.add(ConstraintKind::Order { axis, refs }, of);
                }
            }
            LayoutRule::Distribute { axis, parts } => self.distribute(parts, *axis, &frame, of),
            LayoutRule::Pattern { parts, step } => {
                let step = Vec2::new(step.0, step.1);
                let steps = vec![frame.apply_vec(step); parts.len().saturating_sub(1)];
                self.chain(parts, &steps, of);
            }
            LayoutRule::Arrange { parts, shape, step } => {
                let step = step.map_or_else(|| self.free_step(parts, *shape), |s| s.0 as f64);
                let at: Vec<Option<Vec2>> = places(*shape, parts.len(), step)
                    .into_iter()
                    .map(|(x, y)| {
                        let by = |v| round_f64_to_i64(v).map(Nm);
                        frame.apply_vec(Vec2::new(by(x)?, by(y)?))
                    })
                    .collect();
                let between = |w: &[Option<Vec2>]| {
                    let (a, b) = (w[0]?, w[1]?);
                    Some(Vec2::new(b.x.checked_sub(a.x)?, b.y.checked_sub(a.y)?))
                };
                let steps: Vec<Option<Vec2>> = at.windows(2).map(between).collect();
                self.chain(parts, &steps, of);
            }
            LayoutRule::Gap { a, b, bound } => match bound {
                LengthBound::AtMost(most) | LengthBound::Equal(most) => self.close(a, b, *most, of),
                LengthBound::AtLeast(least) => self.keep_apart(a, b, *least, of),
            },
            LayoutRule::Clearance { a, b, min } => self.keep_apart(a, b, *min, of),
            LayoutRule::Region {
                what,
                area,
                margin,
                outside,
            } => {
                let shape = self.judge.region(area, &of.scope);
                if *outside {
                    self.keep_off(what, &triangles(&shape), *margin, of);
                    return;
                }
                let [one] = shape.polygons() else { return };
                let ring = one.outer().points().to_vec();
                if !one.holes().is_empty() || !is_convex(&ring) {
                    return;
                }
                let Some(region) = self.fixed(Entity::Polygon(Polygon::new(ring)), span) else {
                    return;
                };
                for (i, rect) in self.boxes(what) {
                    if self.moves(i)
                        && let Some(what) = self.body(i, &rect, *margin, span)
                    {
                        let region = region.clone();
                        self.add(ConstraintKind::Inside { what, region }, of);
                    }
                }
            }
            LayoutRule::On { point, curve } => {
                let Some(point) = self.b.anchor(point, self.judge, span) else {
                    return;
                };
                let on: Option<Vec<Point2>> = curve.iter().map(|p| frame.apply_point(*p)).collect();
                match on.as_deref() {
                    Some([one]) => self.add(ConstraintKind::Coincident(point, Ref::point(*one)), of),
                    Some([a, b]) => {
                        let curve = Ref::Value(AnchorValue::Segment(Segment::new(*a, *b)));
                        // The sketch keeps a point on the line; around the middle by half the length it is the segment.
                        let half =
                            zap_base::num::math::hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64) / 2.0;
                        let half = round_f64_to_i64(half).unwrap_or(0);
                        let middle = |a: Nm, b: Nm| Nm(a.0 + (b.0 - a.0) / 2);
                        let middle = Point2::new(middle(a.x, b.x), middle(a.y, b.y));
                        let within = ConstraintKind::Dist {
                            a: point.clone(),
                            b: Ref::point(middle),
                            value: Target::AtMost(Nm(half)),
                        };
                        self.add(ConstraintKind::On { point, curve }, of);
                        self.add(within, of);
                    }
                    Some(many) if many.len() > 2 => {
                        let chain = Entity::Polyline(Polyline {
                            points: many.to_vec(),
                        });
                        if let Some(curve) = self.fixed(chain, span) {
                            self.add(ConstraintKind::On { point, curve }, of);
                        }
                    }
                    _ => {}
                }
            }
            LayoutRule::Symmetric { a, b, about } => {
                let (Some(a), Some(b), Some(p), Some(q)) = (
                    self.b.anchor(a, self.judge, span),
                    self.b.anchor(b, self.judge, span),
                    frame.apply_point(about.0),
                    frame.apply_point(about.1),
                ) else {
                    return;
                };
                let about = Ref::Value(AnchorValue::Segment(Segment::new(p, q)));
                self.add(ConstraintKind::Symmetric { a, b, about }, of);
            }
            LayoutRule::SameSide { .. } | LayoutRule::Hull { .. } | LayoutRule::Loop { .. } => {}
        }
    }

    fn anchors(&mut self, of: &[PlaceAnchor], span: Span) -> Option<Vec<Ref>> {
        of.iter().map(|a| self.b.anchor(a, self.judge, span)).collect()
    }

    /// Each part at a step from the one before it.
    fn chain(&mut self, parts: &[Path], steps: &[Option<Vec2>], of: &LayoutConstraint) {
        let origins: Vec<PlaceAnchor> = parts.iter().cloned().map(PlaceAnchor::Origin).collect();
        let Some(origins) = self.anchors(&origins, of.span) else {
            return;
        };
        for (pair, step) in origins.windows(2).zip(steps) {
            let (a, b, Some(step)) = (pair[0].clone(), pair[1].clone(), step) else {
                return;
            };
            let value = Target::Equal(step.x);
            self.add(
                ConstraintKind::DistX {
                    a: a.clone(),
                    b: b.clone(),
                    value,
                },
                of,
            );
            let value = Target::Equal(step.y);
            self.add(ConstraintKind::DistY { a, b, value }, of);
        }
    }

    /// The step of an arrangement that states none: what two parts that stay have, else what the largest part needs.
    fn free_step(&self, parts: &[Path], shape: Arrangement) -> f64 {
        let known = parts.iter().enumerate().filter_map(|(i, path)| {
            let part = self.b.parts.get(*self.b.by_path.get(path)?)?;
            (!part.movable).then(|| part.frame.apply_point(Point2::ORIGIN).map(|p| (i, p)))?
        });
        let known: Vec<(usize, Point2)> = known.take(2).collect();
        if let [(i, p), (j, q)] = known.as_slice() {
            let unit = places(shape, parts.len(), 1.0);
            if let (Some(a), Some(b)) = (unit.get(*i), unit.get(*j)) {
                let apart = zap_base::num::math::hypot(b.0 - a.0, b.1 - a.1);
                let there = zap_base::num::math::hypot((q.x.0 - p.x.0) as f64, (q.y.0 - p.y.0) as f64);
                if apart > 0.0 {
                    return there / apart;
                }
            }
        }
        let sizes = parts
            .iter()
            .filter_map(|p| self.b.parts.get(*self.b.by_path.get(p)?));
        let largest = sizes.map(|p| p.rect.width.0.max(p.rect.height.0)).max();
        largest.unwrap_or(0).saturating_add(FREE_GAP) as f64
    }

    /// Equal gaps between the boxes, in the order the parts lie in. A point is taken on each part so that equal gaps are
    /// equal steps between the points.
    fn distribute(&mut self, parts: &[Path], axis: PlaceAxis, frame: &Frame, of: &LayoutConstraint) {
        let Some((axis, _)) = board_axis(frame, axis) else {
            return;
        };
        let along = |p: Point2| if axis == Axis::X { p.x.0 } else { p.y.0 };
        let mut known: Vec<(usize, Rect)> = Vec::new();
        for path in parts {
            let Some(&i) = self.b.by_path.get(path) else {
                return;
            };
            let Some(part) = self.b.parts.get(i) else { return };
            known.push((i, part.rect));
        }
        known.sort_by_key(|(_, r)| along(r.center));
        let mut refs = Vec::new();
        let (mut shift, mut before) = (0, None);
        for (i, rect) in known {
            let size = if axis == Axis::X {
                rect.width.0
            } else {
                rect.height.0
            };
            shift += before.map_or(0, |b: i64| (b + size) / 2);
            before = Some(size);
            let point = if axis == Axis::X {
                Point2::new(Nm(rect.center.x.0 - shift), rect.center.y)
            } else {
                Point2::new(rect.center.x, Nm(rect.center.y.0 - shift))
            };
            let Some(at) = self.b.local(i, point) else { return };
            refs.push(at);
        }
        if refs.len() > 2 {
            self.add(ConstraintKind::Distribute { axis, refs }, of);
        }
    }

    /// The nearest pads of two ends come together, those on one net before others.
    fn close(&mut self, a: &RuleEnd, b: &RuleEnd, most: Nm, of: &LayoutConstraint) {
        if let (RuleEnd::Area(area), end) | (end, RuleEnd::Area(area)) = (a, b) {
            self.close_to_edge(end, area, most, of);
            return;
        }
        let (first, second) = (self.judge.pads(a), self.judge.pads(b));
        let net = |p: &Pad| self.judge.net(p.pin.as_ref()?);
        let on = |pads: &[Pad], nets: &BTreeSet<usize>| -> Vec<Pad> {
            let shares = |p: &&Pad| net(p).is_some_and(|n| nets.contains(&n));
            pads.iter().filter(shares).cloned().collect()
        };
        let own = on(&first, &second.iter().filter_map(net).collect());
        let other = on(&second, &own.iter().filter_map(net).collect());
        let Some((_, _, _, p, q)) = nearest(&own, &other).or_else(|| nearest(&first, &second)) else {
            return;
        };
        let (Some(a), Some(b)) = (self.pad(p), self.pad(q)) else {
            return;
        };
        let value = Target::AtMost(Nm(most.0 + inner(p) + inner(q)));
        self.add(ConstraintKind::Dist { a, b, value }, of);
    }

    /// A pad comes to the point of the edge of an area that is nearest to it now.
    fn close_to_edge(&mut self, end: &RuleEnd, area: &ZoneShape, most: Nm, of: &LayoutConstraint) {
        let shape = self.judge.region(area, &of.scope);
        let rings = shape
            .polygons()
            .iter()
            .flat_map(|p| std::iter::once(p.outer()).chain(p.holes()));
        let rings: Vec<&[Point2]> = rings.map(|c| c.points()).collect();
        let pads = self.judge.pads(end);
        let all = pads.iter().flat_map(|p| rings.iter().map(move |r| (p, r)));
        let gaps = all.filter_map(|(p, r)| Some((between(&p.outline, r)?, p)));
        let Some(((_, _, at), pad)) = gaps.min_by(|x, y| x.0.0.total_cmp(&y.0.0)) else {
            return;
        };
        let Some(a) = self.pad(pad) else { return };
        let value = Target::AtMost(Nm(most.0 + inner(pad)));
        let b = Ref::point(at);
        self.add(ConstraintKind::Dist { a, b, value }, of);
    }

    fn pad(&self, pad: &Pad) -> Option<Ref> {
        match self.b.by_path.get(&pad.part) {
            Some(i) => self.b.local(*i, pad.center),
            // A place in the layout of a module.
            None => Some(Ref::point(pad.center)),
        }
    }

    /// Boxes around everything of two ends keep a distance. Of two that lie far from each other nothing is said, or two
    /// nets all over the board would cost the product of their pins.
    fn keep_apart(&mut self, a: &RuleEnd, b: &RuleEnd, least: Nm, of: &LayoutConstraint) {
        if let (RuleEnd::Area(area), end) | (end, RuleEnd::Area(area)) = (a, b) {
            let shape = self.judge.region(area, &of.scope);
            self.keep_off(end, &triangles(&shape), least, of);
            return;
        }
        for (point, end) in [(a, b), (b, a)] {
            if let RuleEnd::Point(anchor) = point
                && !self.b.by_path.contains_key(anchor.instance())
            {
                // A place in the layout of a module does not move: the least area around it.
                let Some(at) = self.judge.point(anchor) else {
                    return;
                };
                let corner = |x, y| Point2::new(Nm(at.x.0.saturating_add(x)), Nm(at.y.0.saturating_add(y)));
                let around = vec![corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)];
                self.keep_off(end, &[around], least, of);
                return;
            }
        }
        let (first, second) = (self.boxes(a), self.boxes(b));
        let reach = least.0.saturating_mul(2).saturating_add(FAR);
        for (i, p) in &first {
            let mut grown = None;
            for (j, q) in &second {
                if i == j || !(self.moves(*i) || self.moves(*j)) || far(p, q) > reach {
                    continue;
                }
                if grown.is_none() {
                    grown = self.body(*i, p, least, of.span);
                }
                let (Some(p), Some(q)) = (grown.clone(), self.body(*j, q, Nm::ZERO, of.span)) else {
                    continue;
                };
                self.add(ConstraintKind::NoOverlap(vec![p, q]), of);
            }
        }
    }

    /// The boxes of an end keep a distance from convex pieces.
    fn keep_off(&mut self, end: &RuleEnd, pieces: &[Vec<Point2>], least: Nm, of: &LayoutConstraint) {
        let areas: Vec<Ref> = pieces
            .iter()
            .filter_map(|p| self.fixed(Entity::Polygon(Polygon::new(p.clone())), of.span))
            .collect();
        for (i, rect) in self.boxes(end) {
            if !self.moves(i) {
                continue;
            }
            let Some(body) = self.body(i, &rect, least, of.span) else {
                continue;
            };
            for area in &areas {
                self.add(ConstraintKind::NoOverlap(vec![body.clone(), area.clone()]), of);
            }
        }
    }
}

/// What a bound on an area pulls together: the parts of a group to the first, the pins of a loop to the next on another
/// part.
pub(super) fn gathered(layout: &BoardLayout) -> Vec<(PlaceAnchor, PlaceAnchor)> {
    let mut out = Vec::new();
    for constraint in &layout.constraints {
        match &constraint.rule {
            LayoutRule::Hull { what, .. } => {
                let parts = what.parts();
                let center = |p: &Path| PlaceAnchor::Center(p.clone());
                out.extend(parts.iter().skip(1).map(|p| (center(p), center(parts[0]))));
            }
            LayoutRule::Loop { pins, .. } => {
                let next = pins.iter().cycle().skip(1);
                let steps = pins.iter().zip(next).filter(|(a, b)| a.0 != b.0);
                let pin = |(part, pin): &(Path, Path)| PlaceAnchor::Pin {
                    part: part.clone(),
                    pin: pin.clone(),
                };
                out.extend(steps.map(|(a, b)| (pin(a), pin(b))));
            }
            _ => {}
        }
    }
    out
}

/// A pull of two points toward each other.
pub(super) fn pull(a: Ref, b: Ref, weight: u32) -> Soft {
    let value = Target::AtMost(Nm::ZERO);
    Soft {
        kind: ConstraintKind::Dist { a, b, value },
        weight,
    }
}

/// A push that ends where two points are `reach` apart.
pub(super) fn push(a: Ref, b: Ref, reach: Nm, weight: u32) -> Soft {
    let value = Target::AtLeast(reach);
    Soft {
        kind: ConstraintKind::Dist { a, b, value },
        weight,
    }
}
