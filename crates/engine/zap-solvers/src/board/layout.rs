//! Placement by constraint (`docs/07-layout.typ`, "Three ways to place", "The solver") and the board
//! outline from its statement.
//!
//! [`solve_layout`] turns the evaluator's [`BoardLayout`] into placements. Every part with a placement
//! becomes a rectangle in one sketch: the axis-aligned box of its courtyard on the board, whose size and
//! rotation stay fixed (`rigid`; a part's rotation is stated, never solved). Parts a rule may move (the
//! subject of `near(x, ..)`, the parts of a row, every part a relation names) are unknowns unless
//! `locked`; all other parts are fixed. Anchors are points at fixed offsets in their part's box (pad
//! centers, the origin, the courtyard center). Implicit constraints keep moved parts off every other part
//! on the same side (`no_overlap` of the courtyards) and inside an explicit convex outline.
//! [`zap_geom::solve::solve`] moves as little as possible from the start: a part's previous position when the
//! caller passes one (least change across edits), else its `at` position, else a seed next to what it
//! is constrained to. Conflicts come back as `solve.conflict` with every statement involved as a label.
//!
//! *Soft objectives* (affinities; [`crate::board::affinity::place_options`]): [`PlaceOptions::soft`] carries
//! weighted terms that pull parts together without being required. They enter the solve as weighted soft
//! rows (`zap_geom::solve::Soft`), ranked below every constraint: they move only the parts that rules move, and
//! only as far as the constraints allow.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::{Nm, Point2, Vec2};
use zap_geom::layers::Side;
use zap_geom::sketch::{
    AnchorRole, Constraint, ConstraintKind, Entity, Frame, Polygon, Rect, Ref, Sketch, Target,
};
use zap_geom::solve::{Solution, SolveOptions};
use zap_model::{
    BoardLayout, Design, KeepoutSpec, LayoutRule, LengthBound, OutlineSpec, Path, PlaceAnchor, RuleEnd,
    ZoneLayer, ZoneShape,
};

use crate::board::auto_place;
use crate::board::tracks::triangles;
use crate::board::view::placed_ancestor;
use zap_geom::board::footprint::{Footprints, PartFootprint, resolve};
use zap_geom::board::relation::{Judge, ROUNDING, mirrored, places};
pub(crate) use zap_geom::board::relation::{anchor_text, mm, rule_text};
use zap_geom::board::room;
use zap_geom::board::zones::placed_shape;
use zap_geom::board::{Placement, Placements, codes};
use zap_geom::poly::Shape;

mod relate;
#[cfg(test)]
mod tests;

/// A soft objective for the placement solver: wanted, not required.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SoftTerm {
    /// Pull two anchors together with a relative weight (a purpose's affinity between two parts).
    Attract {
        a: PlaceAnchor,
        b: PlaceAnchor,
        weight: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceOptions {
    pub solve: SolveOptions,
    /// Soft objectives; see the module documentation.
    pub soft: Vec<SoftTerm>,
    /// Points that wishes pull together beside the affinities: the parts of a group, the pins of a loop.
    /// The first is on the part that comes, if one of them does.
    pub gather: Vec<(PlaceAnchor, PlaceAnchor)>,
    /// Points that `apart` wants away from each other.
    pub repel: Vec<(PlaceAnchor, PlaceAnchor)>,
    /// Parts that stay where they start, whatever rule names them.
    pub held: BTreeSet<Path>,
}

impl Default for PlaceOptions {
    fn default() -> PlaceOptions {
        PlaceOptions {
            solve: SolveOptions {
                report_dof: false,
                ..SolveOptions::default()
            },
            soft: Vec::new(),
            gather: Vec::new(),
            repel: Vec::new(),
            held: BTreeSet::new(),
        }
    }
}

/// How far a wish to be apart pushes where it names no distance.
const REPEL: Nm = Nm(20_000_000);

/// The result of [`solve_layout`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutSolution {
    /// The input placements with constrained parts placed or moved (in their parent's frame).
    pub placements: Placements,
    /// Parts whose placement differs from the input (placed or moved by the solver), in path order.
    pub moved: Vec<Path>,
    /// Whether every group of constraints was solved.
    pub solved: bool,
    pub diagnostics: Vec<Diagnostic>,
}

/// One part in the sketch.
struct Part {
    path: Path,
    name: String,
    footprint: PartFootprint,
    frame: Frame,
    side: Side,
    /// The courtyard box on the board at the start.
    rect: Rect,
    movable: bool,
}

/// The courtyard box of a placed footprint, axis-aligned on the board; a 0.1 mm square at the origin
/// for a footprint without a courtyard.
fn board_box(footprint: &PartFootprint, frame: &Frame) -> Option<Rect> {
    let points: Option<Vec<Point2>> = footprint
        .footprint
        .courtyard
        .iter()
        .map(|p| frame.apply_point(*p))
        .collect();
    let points = points?;
    let (Some(min_x), Some(max_x), Some(min_y), Some(max_y)) = (
        points.iter().map(|p| p.x.0).min(),
        points.iter().map(|p| p.x.0).max(),
        points.iter().map(|p| p.y.0).min(),
        points.iter().map(|p| p.y.0).max(),
    ) else {
        let at = frame.apply_point(Point2::ORIGIN)?;
        return Some(Rect::new(at, Nm(100_000), Nm(100_000)));
    };
    let center = Point2::new(
        Nm(min_x + (max_x.checked_sub(min_x)?) / 2),
        Nm(min_y + (max_y.checked_sub(min_y)?) / 2),
    );
    Some(Rect::new(
        center,
        Nm((max_x - min_x).max(100_000)),
        Nm((max_y - min_y).max(100_000)),
    ))
}

/// The box of a part's courtyard on the board.
pub(crate) fn board_rect(
    design: &Design,
    footprints: &Footprints,
    path: &Path,
    frame: &Frame,
) -> Option<Rect> {
    board_box(&resolve(design, path, footprints), frame)
}
fn vec_between(from: Point2, to: Point2) -> Option<Vec2> {
    Some(Vec2::new(to.x.checked_sub(from.x)?, to.y.checked_sub(from.y)?))
}

fn bound_target(bound: LengthBound) -> Target<Nm> {
    match bound {
        LengthBound::Equal(v) => Target::Equal(v),
        LengthBound::AtMost(v) => Target::AtMost(v),
        LengthBound::AtLeast(v) => Target::AtLeast(v),
    }
}

struct Builder {
    parts: Vec<Part>,
    by_path: BTreeMap<Path, usize>,
    diagnostics: Vec<Diagnostic>,
}

impl Builder {
    /// The parts on the board; those `may_move` allows can move unless they are locked.
    fn new(
        design: &Design,
        placements: &Placements,
        footprints: &Footprints,
        may_move: impl Fn(&Path) -> bool,
    ) -> Builder {
        let mut b = Builder {
            parts: Vec::new(),
            by_path: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        for (path, _) in design.instances() {
            if !is_part(design, path) {
                continue;
            }
            let Some(world) = placements.world(path) else {
                continue;
            };
            let footprint = resolve(design, path, footprints);
            let Some(rect) = board_box(&footprint, &world.frame) else {
                continue;
            };
            b.by_path.insert(path.clone(), b.parts.len());
            b.parts.push(Part {
                path: path.clone(),
                name: format!("part{}_", b.parts.len()),
                footprint,
                frame: world.frame,
                side: world.side,
                rect,
                movable: may_move(path) && !world.locked,
            });
        }
        b
    }
    /// The pad center of `pin` on its part, on the board.
    fn pad_point(&self, part: &Part, pin: &Path) -> Option<Point2> {
        let index = part.footprint.pins.iter().position(|p| p.as_ref() == Some(pin))?;
        let pad = part.footprint.footprint.pads.get(index)?;
        part.frame.apply_point(pad.center)
    }

    /// Where an anchor of a part lies on the board; `None` for a pin without a pad.
    fn on_part(&self, part: &Part, anchor: &PlaceAnchor) -> Option<Point2> {
        match anchor {
            PlaceAnchor::Center(_) => Some(part.rect.center),
            PlaceAnchor::Origin(_) => part.frame.apply_point(Point2::ORIGIN),
            PlaceAnchor::Pin { pin, .. } => self.pad_point(part, pin),
            PlaceAnchor::Pad { pin, pad, .. } => {
                let PartFootprint { footprint, pins, .. } = &part.footprint;
                let is_it = |(p, of): &(&zap_geom::footprint::Pad, &Option<Path>)| {
                    p.number == *pad && of.as_ref() == Some(pin)
                };
                let (found, _) = footprint.pads.iter().zip(pins).find(is_it)?;
                part.frame.apply_point(found.center)
            }
            PlaceAnchor::Item { .. } => None,
            PlaceAnchor::Offset { anchor, by } => {
                let by = part.frame.apply_vec(Vec2::new(by.x, by.y))?;
                self.on_part(part, anchor)?.checked_add(by)
            }
        }
    }
    /// A reference to `point` on the part at index `i`: a fixed offset in its box.
    fn local(&self, i: usize, point: Point2) -> Option<Ref> {
        let part = self.parts.get(i)?;
        let v = vec_between(part.rect.center, point)?;
        Some(Ref::anchor(part.name.clone(), AnchorRole::Local(v)))
    }

    /// The sketch reference of an anchor; `None` (after a `board.unresolved_anchor` error) when its
    /// instance is not on the board.
    fn anchor(&mut self, anchor: &PlaceAnchor, judge: &Judge<'_>, span: Span) -> Option<Ref> {
        let path = anchor.instance();
        if let Some(&i) = self.by_path.get(path) {
            let part = self.parts.get(i)?;
            return match anchor {
                PlaceAnchor::Center(_) => Some(Ref::anchor(part.name.clone(), AnchorRole::Center)),
                _ => match self.on_part(part, anchor) {
                    Some(p) => self.local(i, p),
                    None => {
                        let what = format!(
                            "`{}` has no pad on the footprint of `{path}`",
                            anchor_text(anchor)
                        );
                        self.unresolved(span, what);
                        None
                    }
                },
            };
        }
        // A place in the layout of a module, or the middle of its parts: a constant.
        if !matches!(anchor, PlaceAnchor::Pin { .. })
            && let Some(at) = judge.point(anchor)
        {
            return Some(Ref::point(at));
        }
        self.unresolved(span, format!("`{}` is not on the board", anchor_text(anchor)));
        None
    }

    fn unresolved(&mut self, span: Span, message: String) {
        self.diagnostics.push(
            Diagnostic::error(codes::UNRESOLVED_ANCHOR, span, message)
                .with_hint("place the part it lies on, or give it a package with that pin"),
        );
    }
}

/// Puts `path` so that its board origin is `origin`, in its parent's frame; `false` if that overflows.
pub(crate) fn put_origin(placements: &mut Placements, path: &Path, origin: Point2) -> bool {
    let Some(mut placement) = placements.get(path).copied() else {
        return false;
    };
    let local = match placed_ancestor(placements, path) {
        Some(frame) => frame.inverse().and_then(|inv| inv.apply_point(origin)),
        None => Some(origin),
    };
    let Some(local) = local else { return false };
    placement.position = local;
    placements.place(path.clone(), placement);
    true
}

fn world_origin(placements: &Placements, path: &Path) -> Option<Point2> {
    placements.world(path)?.frame.apply_point(Point2::ORIGIN)
}

/// Seeds for parts that rules place without coordinates: next to what `near` names, `k` steps from the
/// first part of a row; the rest stay where [`auto_place`] put them.
fn seed(
    design: &Design,
    layout: &BoardLayout,
    placements: &mut Placements,
    needs_seed: &BTreeSet<Path>,
    footprints: &Footprints,
) {
    let grid = placements.clone();
    for constraint in &layout.constraints {
        match &constraint.rule {
            LayoutRule::Pattern { parts, step } => {
                let Some(first) = parts.first().and_then(|p| world_origin(placements, p)) else {
                    continue;
                };
                for (k, part) in parts.iter().enumerate().skip(1) {
                    if !needs_seed.contains(part) {
                        continue;
                    }
                    let k = k as i64;
                    let (Some(x), Some(y)) = (
                        step.0.0.checked_mul(k).and_then(|d| first.x.0.checked_add(d)),
                        step.1.0.checked_mul(k).and_then(|d| first.y.0.checked_add(d)),
                    ) else {
                        continue;
                    };
                    put_origin(placements, part, Point2::new(Nm(x), Nm(y)));
                }
            }
            LayoutRule::Gap {
                a,
                b,
                bound: LengthBound::AtMost(within),
            } => {
                // Whichever end is one part without a place comes to the other.
                let comes = |end: &RuleEnd| match end.parts().as_slice() {
                    [one] if needs_seed.contains(*one) => Some((*one).clone()),
                    _ => None,
                };
                let (part, host) = match (comes(a), comes(b)) {
                    (Some(part), _) => (part, b),
                    (None, Some(part)) => (part, a),
                    _ => continue,
                };
                let judge = Judge::new(design, footprints, placements);
                let pads = judge.pads(host);
                let Some(pad) = pads.iter().find(|p| p.part != part) else {
                    continue;
                };
                let found = (pad.center, judge.part(&pad.part).map_or(pad.center, |p| p.origin));
                beside(design, footprints, placements, &part, found, *within);
            }
            LayoutRule::Region {
                what,
                area,
                outside: false,
                ..
            } => {
                let shape = Judge::new(design, footprints, placements).region(area, &constraint.scope);
                let Some(area) = shape.bbox() else { continue };
                let middle = |a: Nm, b: Nm| Nm(a.0 + (b.0 - a.0) / 2);
                let at = Point2::new(middle(area.min.x, area.max.x), middle(area.min.y, area.max.y));
                for part in what.parts().into_iter().filter(|p| needs_seed.contains(*p)) {
                    put_origin(placements, part, at);
                }
            }
            LayoutRule::Order {
                axis,
                anchors,
                descending,
            } => {
                let Some(frame) = frame_of(&constraint.scope, placements) else {
                    continue;
                };
                let sign = if *descending { -1 } else { 1 };
                for pair in anchors.windows(2) {
                    let [before, after] = pair else { continue };
                    let part = after.instance();
                    let (Some(from), Some(now)) = (
                        world_origin(placements, before.instance()),
                        world_origin(placements, part),
                    ) else {
                        continue;
                    };
                    if !needs_seed.contains(part) {
                        continue;
                    }
                    // As far on as the part is wide, if it is not there already.
                    let size = resolve(design, part, footprints).footprint.courtyard_bounds();
                    let step = size.width().0.max(size.height().0) * sign;
                    let by = match axis {
                        zap_model::PlaceAxis::X => Vec2::new(Nm(step), Nm::ZERO),
                        zap_model::PlaceAxis::Y => Vec2::new(Nm::ZERO, Nm(step)),
                    };
                    let Some(by) = frame.apply_vec(by) else { continue };
                    let ahead = (now.x.0 - from.x.0).signum() * by.x.0.signum()
                        + (now.y.0 - from.y.0).signum() * by.y.0.signum();
                    // Where it lies on the grid says nothing; where another rule put it does.
                    let on_grid = placements.get(part) == grid.get(part);
                    if (ahead <= 0 || on_grid)
                        && let Some(at) = from.checked_add(by)
                    {
                        put_origin(placements, part, at);
                    }
                }
            }
            LayoutRule::Symmetric { a, b, about } => {
                let line = frame_of(&constraint.scope, placements)
                    .and_then(|f| Some((f.apply_point(about.0)?, f.apply_point(about.1)?)));
                let Some(line) = line else { continue };
                let (a, b) = (a.instance(), b.instance());
                let (from, part) = if needs_seed.contains(b) { (a, b) } else { (b, a) };
                let image = world_origin(placements, from).and_then(|p| mirrored(p, line));
                if let (Some(at), true) = (image, needs_seed.contains(part)) {
                    put_origin(placements, part, at);
                }
            }
            LayoutRule::Arrange {
                parts,
                shape,
                step: Some(step),
            } => {
                let Some(first) = parts.first().and_then(|p| world_origin(placements, p)) else {
                    continue;
                };
                for (part, (x, y)) in parts.iter().zip(places(*shape, parts.len(), step.0 as f64)) {
                    let by = |v| zap_base::num::round::round_f64_to_i64(v).map(Nm);
                    if let (Some(x), Some(y), true) = (by(x), by(y), needs_seed.contains(part))
                        && let Some(at) = first.checked_add(Vec2::new(x, y))
                    {
                        put_origin(placements, part, at);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The instances in whose layout a rule names a place.
fn places_in(rule: &LayoutRule) -> impl Iterator<Item = &Path> {
    let anchors: Vec<&PlaceAnchor> = match rule {
        LayoutRule::Dist { a, b, .. } | LayoutRule::Symmetric { a, b, .. } => vec![a, b],
        LayoutRule::On { point, .. } => vec![point],
        LayoutRule::Align { anchors, .. } | LayoutRule::Order { anchors, .. } => anchors.iter().collect(),
        LayoutRule::Gap { a, b, .. } | LayoutRule::Clearance { a, b, .. } => {
            let points = [a, b].into_iter().filter_map(|e| match e {
                RuleEnd::Point(anchor) => Some(anchor),
                _ => None,
            });
            points.collect()
        }
        _ => Vec::new(),
    };
    anchors.into_iter().filter_map(|a| match a {
        PlaceAnchor::Offset { anchor, .. } => Some(anchor.instance()),
        _ => None,
    })
}
/// The frame a relation is stated in.
fn frame_of(scope: &Path, placements: &Placements) -> Option<Frame> {
    if scope.is_root() {
        return Some(Frame::IDENTITY);
    }
    placements.frame(scope)
}
/// Puts a part next to `anchor`, away from the origin of the part that has it, one courtyard size beyond `within`.
fn beside(
    design: &Design,
    footprints: &Footprints,
    placements: &mut Placements,
    part: &Path,
    (anchor, host): (Point2, Point2),
    within: Nm,
) {
    let size = resolve(design, part, footprints).footprint.courtyard_bounds();
    let reach = (size.width().0.max(size.height().0) / 2).saturating_add(within.0 / 2) as f64;
    let (dx, dy) = ((anchor.x.0 - host.x.0) as f64, (anchor.y.0 - host.y.0) as f64);
    let norm = zap_base::num::math::hypot(dx, dy);
    let (ux, uy) = if norm > 0.0 {
        (dx / norm, dy / norm)
    } else {
        (1.0, 0.0)
    };
    let by = |v| zap_base::num::round::round_f64_to_i64(v).map(Nm);
    if let (Some(x), Some(y)) = (by(ux * reach), by(uy * reach))
        && let Some(origin) = anchor.checked_add(Vec2::new(x, y))
    {
        put_origin(placements, part, origin);
    }
}

/// Something the placements break: the parts that could give way, and what they break.
pub(crate) type Broken = (Vec<Path>, String);

/// What `placements` break of the rules, the outline and the room between courtyards that [`solve_layout`] keeps, as
/// far as a part of `solved` takes part in it. Judged on the positions as they are, whoever chose them.
pub(crate) fn broken(
    design: &Design,
    placements: &Placements,
    layout: &BoardLayout,
    footprints: &Footprints,
    solved: &BTreeSet<Path>,
) -> Vec<Broken> {
    let b = Builder::new(design, placements, footprints, |path| solved.contains(path));
    let judge = Judge::new(design, footprints, placements);
    let mut out = Vec::new();
    for constraint in &layout.constraints {
        let rule = &constraint.rule;
        let parts: Vec<Path> = rule
            .movable()
            .into_iter()
            .filter(|p| solved.contains(*p))
            .cloned()
            .collect();
        if !parts.is_empty() && judge.judge(constraint).is_some_and(|v| !v.holds) {
            out.push((parts, rule_text(rule)));
        }
    }
    for (i, a) in b.parts.iter().enumerate() {
        for c in b.parts.iter().skip(i + 1) {
            if a.side == c.side && (a.movable || c.movable) && overlap(&a.rect, &c.rect) {
                let movable = [a, c].into_iter().filter(|p| p.movable);
                out.push((
                    movable.map(|p| p.path.clone()).collect(),
                    format!("courtyards of {} and {} apart", a.path, c.path),
                ));
            }
        }
    }
    out.extend(broken_areas(&b.parts, placements, &judge, layout));
    if let Some((OutlineSpec::Fit { .. }, _)) | None = &layout.outline {
        return out;
    }
    let edge = layout
        .outline
        .as_ref()
        .and_then(|(spec, _)| outline_polygon(spec, &[]));
    if let Some(edge) = edge {
        let inside = crate::route::Shape::Polygon(edge.outer);
        for part in b.parts.iter().filter(|p| p.movable) {
            if !corners(&part.rect)
                .iter()
                .all(|c| inside.within(*c, Nm(ROUNDING)))
            {
                out.push((
                    vec![part.path.clone()],
                    format!("{} inside the outline", part.path),
                ));
            }
        }
    }
    out
}

/// The solved parts that are out of their room or in an area that takes no parts, as [`areas`] states it.
fn broken_areas(
    parts: &[Part],
    placements: &Placements,
    judge: &Judge<'_>,
    layout: &BoardLayout,
) -> Vec<Broken> {
    let mut out = Vec::new();
    // Without the edge that rounding may move over a line.
    let body = |part: &Part| {
        let inner = |v: Nm| Nm(v.0.saturating_sub(2 * ROUNDING).max(0));
        let rect = Rect {
            width: inner(part.rect.width),
            height: inner(part.rect.height),
            ..part.rect
        };
        let [low, _, high, _] = corners(&rect);
        Shape::rect(low, high).unwrap_or_else(|_| Shape::empty())
    };
    for room in &layout.rooms {
        let (shape, sides) = room::region(judge, room);
        if shape.is_empty() {
            continue;
        }
        for part in parts.iter().filter(|p| p.movable) {
            let is_in = part.path.starts_with(&room.subject);
            let text = if is_in && !body(part).difference(&shape).is_empty() {
                format!("{} inside the room of {}", part.path, room.subject)
            } else if !is_in && sides.contains(&part.side) && !body(part).intersection(&shape).is_empty() {
                format!("{} outside the room of {}", part.path, room.subject)
            } else {
                continue;
            };
            out.push((vec![part.path.clone()], text));
        }
    }
    for keepout in layout.keepouts.iter().filter(|k| k.parts) {
        let shape = placed_shape(&keepout.shape, &keepout.instance, placements);
        let covered = parts.iter().filter(|p| p.movable && is_kept_off(keepout, p.side));
        for part in covered.filter(|p| !body(p).intersection(&shape).is_empty()) {
            out.push((
                vec![part.path.clone()],
                format!("{} outside the keepout", part.path),
            ));
        }
    }
    out
}

/// Whether `keepout` takes no parts on `side`.
fn is_kept_off(keepout: &KeepoutSpec, side: Side) -> bool {
    let outer = if side.is_bottom() {
        ZoneLayer::Bottom
    } else {
        ZoneLayer::Top
    };
    keepout.layers.contains(&outer)
}

pub(crate) fn corners(r: &Rect) -> [Point2; 4] {
    let (w, h) = (r.width.0 / 2, r.height.0 / 2);
    [(-w, -h), (w, -h), (w, h), (-w, h)].map(|(x, y)| {
        Point2::new(
            Nm(r.center.x.0.saturating_add(x)),
            Nm(r.center.y.0.saturating_add(y)),
        )
    })
}

/// Whether two boxes share more than rounding leaves.
pub(crate) fn overlap(a: &Rect, b: &Rect) -> bool {
    let shared = |ca: Nm, wa: Nm, cb: Nm, wb: Nm| (wa.0 + wb.0) / 2 - (ca.0 - cb.0).abs();
    shared(a.center.x, a.width, b.center.x, b.width) > ROUNDING
        && shared(a.center.y, a.height, b.center.y, b.height) > ROUNDING
}

/// The parts of `loose`, in their order, that lie on another part of their side: on any that is not loose, or on a
/// loose one before them that stays.
pub(crate) fn in_the_way(
    design: &Design,
    placements: &Placements,
    footprints: &Footprints,
    loose: &BTreeSet<Path>,
) -> BTreeSet<Path> {
    let b = Builder::new(design, placements, footprints, |_| false);
    let mut out: BTreeSet<Path> = BTreeSet::new();
    for part in b.parts.iter().filter(|p| loose.contains(&p.path)) {
        let on_another = b.parts.iter().any(|other| {
            let first = !loose.contains(&other.path) || other.path < part.path;
            first && !out.contains(&other.path) && other.side == part.side && overlap(&part.rect, &other.rect)
        });
        if on_another {
            out.insert(part.path.clone());
        }
    }
    out
}

/// The grid on which [`settle`] looks for a place, and how many steps it goes from where the part is.
const SETTLE_STEP: i64 = 250_000;
const SETTLE_RINGS: i64 = 40;
/// How often [`settle`] moves one part: what goes after it may push it again.
const SETTLE_MOVES: usize = 3;

/// Moves the parts of `movable` that break something, one at a time, to the nearest place where they break nothing;
/// `None` when that does not end with everything kept. The solver keeps two parts apart along one axis, chosen where
/// they overlap, so a crowd around one pin can end in a knot that no small move undoes.
fn settle(
    design: &Design,
    placements: &Placements,
    layout: &BoardLayout,
    footprints: &Footprints,
    movable: &BTreeSet<Path>,
) -> Option<Placements> {
    let steps = steps_outwards();
    let mut placements = placements.clone();
    let mut moves: BTreeMap<Path, usize> = BTreeMap::new();
    loop {
        let found = broken(design, &placements, layout, footprints, movable);
        if found.is_empty() {
            return Some(placements);
        }
        let part = found
            .iter()
            .flat_map(|(parts, _)| parts)
            .filter(|p| moves.get(*p).is_none_or(|n| *n < SETTLE_MOVES))
            .min_by_key(|p| moves.get(*p).copied().unwrap_or(0))?
            .clone();
        *moves.entry(part.clone()).or_default() += 1;
        let start = world_origin(&placements, &part)?;
        let alone = BTreeSet::from([part.clone()]);
        let free = steps.iter().find_map(|step| {
            let mut there = placements.clone();
            put_origin(&mut there, &part, start.checked_add(*step)?);
            let fits = broken(design, &there, layout, footprints, &alone).is_empty();
            fits.then_some(there)
        });
        if let Some(there) = free {
            placements = there;
        }
    }
}

/// The steps of [`settle`] around a point, the shortest first.
fn steps_outwards() -> Vec<Vec2> {
    let across = || -SETTLE_RINGS..=SETTLE_RINGS;
    let mut all: Vec<(i64, i64)> = across().flat_map(|x| across().map(move |y| (x, y))).collect();
    all.sort_by_key(|(x, y)| (x * x + y * y, *x, *y));
    all.iter()
        .map(|(x, y)| Vec2::new(Nm(x * SETTLE_STEP), Nm(y * SETTLE_STEP)))
        .collect()
}

pub(crate) fn is_part(design: &Design, path: &Path) -> bool {
    design.is_on_board(path)
}

/// Places and moves the parts `layout` constrains; see the module documentation. `placements` are the
/// evaluator's (`Placements::from_placed`); `previous` is the last solution, where movable parts start.
pub fn solve_layout(
    design: &Design,
    placements: &Placements,
    layout: &BoardLayout,
    footprints: &Footprints,
    previous: Option<&Placements>,
    options: &PlaceOptions,
) -> LayoutSolution {
    let original = placements;
    let mut placements = original.clone();
    let mut diagnostics = Vec::new();
    if layout.constraints.is_empty() && layout.poses.is_empty() {
        return LayoutSolution {
            placements,
            moved: Vec::new(),
            solved: true,
            diagnostics,
        };
    }

    // Which instances rules move, and the first statement that moves each.
    let mut moved_by: BTreeMap<Path, Span> = BTreeMap::new();
    for constraint in &layout.constraints {
        for path in constraint.rule.movable() {
            moved_by.entry(path.clone()).or_insert(constraint.span);
        }
    }
    // A place in the layout of a module is no block that somebody wants to move.
    let places = layout.constraints.iter().flat_map(|c| places_in(&c.rule));
    let mut warned_blocks: BTreeSet<Path> = places.cloned().collect();
    moved_by.retain(|path, span| {
        if is_part(design, path) {
            return true;
        }
        if design.instance(path).is_some() && warned_blocks.insert(path.clone()) {
            diagnostics.push(
                Diagnostic::warning(
                    codes::CONSTRAINT_TARGET,
                    *span,
                    format!("only parts move by constraint; the block `{path}` stays where it is placed"),
                )
                .with_path(path.to_string())
                .with_hint("constrain the parts inside it, or place the block with `at`"),
            );
        }
        false
    });

    // Poses without coordinates, and constrained parts without any placement, need a start position.
    let mut needs_seed = BTreeSet::new();
    for (path, pose) in &layout.poses {
        if placements.get(path).is_none() {
            let mut placement = Placement::at(Point2::ORIGIN).rotated(pose.rotation);
            if pose.bottom {
                placement = placement.on(Side::Bottom);
            }
            if pose.locked {
                placement = placement.locked();
            }
            placements.place(path.clone(), placement);
            needs_seed.insert(path.clone());
        }
    }
    for path in moved_by.keys() {
        if placements.get(path).is_none() {
            placements.place(path.clone(), Placement::at(Point2::ORIGIN));
            needs_seed.insert(path.clone());
        }
    }
    if !needs_seed.is_empty() {
        let mut grid = placements.clone();
        for path in &needs_seed {
            grid.remove(path);
        }
        let _ = auto_place(design, &mut grid, footprints);
        for path in &needs_seed {
            if let (Some(at), Some(mut placement)) = (grid.get(path).copied(), placements.get(path).copied())
            {
                placement.position = at.position;
                placements.place(path.clone(), placement);
            }
        }
        seed(design, layout, &mut placements, &needs_seed, footprints);
    }
    // Least change across edits: a movable part starts where the last solution had it.
    if let Some(previous) = previous {
        for path in moved_by.keys().chain(layout.poses.keys()) {
            if let (Some(prev), Some(now)) = (previous.get(path), placements.get(path).copied())
                && prev.rotation == now.rotation
                && prev.side == now.side
            {
                placements.place(
                    path.clone(),
                    Placement {
                        position: prev.position,
                        ..now
                    },
                );
                needs_seed.remove(path);
            }
        }
    }

    // First without keeping courtyards apart, so each pair of parts that must not overlap is then kept
    // apart along the axis where it overlaps least near its goal, not where it happened to start.
    let loose = pass(design, &placements, layout, footprints, &moved_by, options, false);
    let mut result = if loose.solved {
        let tight = |start: &Placements, options: &PlaceOptions| {
            pass(design, start, layout, footprints, &moved_by, options, true)
        };
        // Which statements are in conflict takes many more solves, and is asked only once nothing else helps.
        let mut quick = options.clone();
        quick.solve.max_conflict_tests = 0;
        let first = tight(&loose.placements, &quick);
        let movable = moved_by.keys().filter(|p| !options.held.contains(*p));
        let movable: BTreeSet<Path> = movable.cloned().collect();
        if first.solved {
            first
        } else if let Some(placements) = settle(design, &first.placements, layout, footprints, &movable) {
            Pass {
                placements,
                solved: true,
                diagnostics: Vec::new(),
            }
        } else {
            let direct = tight(&placements, &quick);
            if direct.solved {
                direct
            } else {
                tight(&loose.placements, options)
            }
        }
    } else {
        loose
    };
    diagnostics.append(&mut result.diagnostics);
    let placements = result.placements;
    let moved: Vec<Path> = moved_by
        .keys()
        .filter(|p| placements.get(p) != original.get(p))
        .cloned()
        .collect();
    LayoutSolution {
        placements,
        moved,
        solved: result.solved,
        diagnostics,
    }
}

/// One solve of the whole layout from `placements`: with or without the implicit constraints that keep
/// courtyards apart and parts inside the outline.
struct Pass {
    placements: Placements,
    solved: bool,
    diagnostics: Vec<Diagnostic>,
}

fn pass(
    design: &Design,
    placements: &Placements,
    layout: &BoardLayout,
    footprints: &Footprints,
    moved_by: &BTreeMap<Path, Span>,
    options: &PlaceOptions,
    overlap: bool,
) -> Pass {
    let mut placements = placements.clone();
    let mut diagnostics = Vec::new();
    // The sketch: one box per placed part.
    let mut b = Builder::new(design, &placements, footprints, |path| {
        moved_by.contains_key(path) && !options.held.contains(path)
    });
    let mut sketch = Sketch::new();
    for part in &b.parts {
        let span = design.instance(&part.path).map_or(Span::DETACHED, |i| i.span);
        // The names are numbered, so none is taken.
        let _ = sketch.add(part.name.clone(), Entity::Rect(part.rect), span);
    }
    for part in &b.parts {
        let kind = if part.movable {
            ConstraintKind::Rigid(Ref::entity(part.name.clone()))
        } else {
            ConstraintKind::Fixed(Ref::entity(part.name.clone()))
        };
        sketch.constrain(Constraint::detached(kind));
    }

    let judge = Judge::new(design, footprints, &placements);
    let mut relate = relate::Relate {
        b: &mut b,
        sketch: &mut sketch,
        judge: &judge,
        extra: 0,
    };
    for constraint in &layout.constraints {
        relate.constrain(constraint);
    }

    // Moved parts stay off the others on their side, and inside an explicit outline.
    for (i, a) in b.parts.iter().enumerate() {
        for c in b.parts.iter().skip(i + 1) {
            if !overlap || !(a.movable || c.movable) || a.side != c.side {
                continue;
            }
            let mover = if a.movable { &a.path } else { &c.path };
            let span = moved_by.get(mover).copied().unwrap_or(Span::DETACHED);
            sketch.constrain(
                Constraint::new(
                    ConstraintKind::NoOverlap(vec![Ref::entity(a.name.clone()), Ref::entity(c.name.clone())]),
                    span,
                )
                .labelled(format!("courtyards of {} and {} apart", a.path, c.path)),
            );
        }
    }
    if overlap
        && let Some((
            spec @ (OutlineSpec::Rect { .. } | OutlineSpec::Polygon(_) | OutlineSpec::Area { .. }),
            span,
        )) = &layout.outline
        && let Some(outline) = outline_polygon(spec, &[])
        && sketch
            .add_construction("outline_", Entity::Polygon(outline), *span)
            .is_ok()
    {
        sketch.constrain(Constraint::detached(ConstraintKind::Fixed(Ref::entity(
            "outline_",
        ))));
        for part in b.parts.iter().filter(|p| p.movable) {
            sketch.constrain(
                Constraint::new(
                    ConstraintKind::Inside {
                        what: Ref::entity(part.name.clone()),
                        region: Ref::entity("outline_"),
                    },
                    *span,
                )
                .labelled(format!("{} inside the outline", part.path)),
            );
        }
    }

    if overlap {
        areas(&mut sketch, &b.parts, layout, &judge, &placements);
    }
    // Soft objectives only in the pass that keeps courtyards apart, the one whose result counts; an
    // anchor that does not resolve leaves its term out silently (affinities are measured elsewhere).
    let mut solve = options.solve.clone();
    if overlap {
        let mut quietly = |a: &PlaceAnchor, to: &PlaceAnchor| -> Option<(Ref, Ref)> {
            let quiet = b.diagnostics.len();
            let refs = (
                b.anchor(a, &judge, Span::DETACHED),
                b.anchor(to, &judge, Span::DETACHED),
            );
            b.diagnostics.truncate(quiet);
            refs.0.zip(refs.1)
        };
        for SoftTerm::Attract { a, b: to, weight } in &options.soft {
            let ends = quietly(a, to);
            solve.soft.extend(ends.map(|(a, b)| relate::pull(a, b, *weight)));
        }
        for (a, to) in relate::gathered(layout).iter().chain(&options.gather) {
            let ends = quietly(a, to);
            solve.soft.extend(ends.map(|(a, b)| relate::pull(a, b, 1)));
        }
        for (a, to) in &options.repel {
            let ends = quietly(a, to);
            solve.soft.extend(ends.map(|(a, b)| relate::push(a, b, REPEL, 1)));
        }
    }
    let result = zap_geom::solve::solve(&sketch, &Solution::new(), &solve);
    diagnostics.append(&mut b.diagnostics);
    let names: Vec<(String, String)> = b
        .parts
        .iter()
        .map(|p| (format!("`{}`", p.name), format!("`{}`", p.path)))
        .collect();
    for mut d in result.diagnostics.iter().cloned() {
        for (from, to) in &names {
            d.message = d.message.replace(from, to);
            for label in &mut d.labels {
                label.message = label.message.replace(from, to);
            }
            for hint in &mut d.hints {
                *hint = hint.replace(from, to);
            }
        }
        if let Some(path) = d.path.take() {
            d.path = b
                .parts
                .iter()
                .find(|p| p.name == path)
                .map_or(Some(path), |p| Some(p.path.to_string()));
        }
        // A relation can be several constraints, which all say the same about it.
        let same = |o: &Diagnostic| o.code == d.code && o.span == d.span && o.message == d.message;
        if !diagnostics.iter().any(same) {
            diagnostics.push(d);
        }
    }

    // Write back: a box that moved moves its part's origin by the same vector.
    for part in b.parts.iter().filter(|p| p.movable) {
        let Some(Entity::Rect(solved)) = result.entity(&part.name) else {
            continue;
        };
        let delta = vec_between(part.rect.center, solved.center);
        let origin = part.frame.apply_point(Point2::ORIGIN);
        let (Some(delta), Some(origin)) = (delta, origin) else {
            continue;
        };
        if delta == Vec2::ZERO {
            continue;
        }
        if let Some(new_origin) = origin.checked_add(delta) {
            put_origin(&mut placements, &part.path, new_origin);
        }
    }
    Pass {
        placements,
        solved: result.is_solved(),
        diagnostics,
    }
}

/// Moved parts stay in the rooms of the modules around them, and out of the areas that take no parts on their side.
fn areas(
    sketch: &mut Sketch,
    parts: &[Part],
    layout: &BoardLayout,
    judge: &Judge<'_>,
    placements: &Placements,
) {
    let on_board = |shape: &ZoneShape, instance: &Path| placed_shape(shape, instance, placements);
    let fixed = |sketch: &mut Sketch, name: String, points: Vec<Point2>, span: Span| -> Option<Ref> {
        let area = Entity::Polygon(Polygon::new(points));
        sketch.add_construction(name.clone(), area, span).ok()?;
        sketch.constrain(Constraint::detached(ConstraintKind::Fixed(Ref::entity(
            name.clone(),
        ))));
        Some(Ref::entity(name))
    };
    for (i, room) in layout.rooms.iter().enumerate() {
        let (shape, sides) = room::region(judge, room);
        let strange = |p: &&Part| p.movable && sides.contains(&p.side) && !p.path.starts_with(&room.subject);
        if parts.iter().any(|p| strange(&p)) {
            for (n, piece) in convex(&shape).into_iter().enumerate() {
                let Some(area) = fixed(sketch, format!("room{i}_{n}_"), piece, room.span) else {
                    continue;
                };
                for part in parts.iter().filter(strange) {
                    let kind = ConstraintKind::NoOverlap(vec![Ref::entity(part.name.clone()), area.clone()]);
                    let label = format!("{} outside the room of {}", part.path, room.subject);
                    sketch.constrain(Constraint::new(kind, room.span).labelled(label));
                }
            }
        }
        // One that follows its parts holds none of them back.
        if !room.shape.follows().is_empty() {
            continue;
        }
        let inside = |p: &&Part| p.movable && p.path.starts_with(&room.subject);
        // A room of several pieces has no single region to stay in.
        let [area] = shape.polygons() else { continue };
        if !parts.iter().any(|p| inside(&p)) {
            continue;
        }
        let Some(region) = fixed(
            sketch,
            format!("room{i}_"),
            area.outer().points().to_vec(),
            room.span,
        ) else {
            continue;
        };
        for part in parts.iter().filter(inside) {
            let kind = ConstraintKind::Inside {
                what: Ref::entity(part.name.clone()),
                region: region.clone(),
            };
            let label = format!("{} inside the room of {}", part.path, room.subject);
            sketch.constrain(Constraint::new(kind, room.span).labelled(label));
        }
    }
    for (i, keepout) in layout.keepouts.iter().enumerate().filter(|(_, k)| k.parts) {
        let covers = |p: &&Part| p.movable && is_kept_off(keepout, p.side);
        if !parts.iter().any(|p| covers(&p)) {
            continue;
        }
        let shape = on_board(&keepout.shape, &keepout.instance);
        for (n, piece) in convex(&shape).into_iter().enumerate() {
            let Some(area) = fixed(sketch, format!("keepout{i}_{n}_"), piece, keepout.span) else {
                continue;
            };
            for part in parts.iter().filter(covers) {
                let kind = ConstraintKind::NoOverlap(vec![Ref::entity(part.name.clone()), area.clone()]);
                let label = format!("{} outside the keepout", part.path);
                sketch.constrain(Constraint::new(kind, keepout.span).labelled(label));
            }
        }
    }
}

/// An area in convex pieces: `NoOverlap` takes an operand as its convex hull.
fn convex(shape: &Shape) -> Vec<Vec<Point2>> {
    match shape.polygons() {
        [one] if one.holes().is_empty() && is_convex(one.outer().points()) => {
            vec![one.outer().points().to_vec()]
        }
        _ => triangles(shape),
    }
}
/// Whether a ring turns one way only.
fn is_convex(ring: &[Point2]) -> bool {
    let next = |i: usize| ring[(i) % ring.len()];
    let mut turns = (0..ring.len()).map(|i| Point2::orientation(next(i), next(i + 1), next(i + 2)));
    let first = turns.clone().find(|t| t.is_ne());
    turns.all(|t| t.is_eq() || Some(t) == first)
}
/// Points per quarter circle of a rounded outline corner.
pub const CORNER_SEGMENTS: u32 = 8;

/// A rectangle with rounded corners as a counterclockwise polygon, each corner arc split into
/// [`CORNER_SEGMENTS`] chords whose ends lie on the arc (rounded to nanometers).
pub fn rounded_rect(center: Point2, width: Nm, height: Nm, radius: Nm) -> Option<Polygon> {
    let (hw, hh) = (width.0 / 2, height.0 / 2);
    let r = radius.0.clamp(0, hw.min(hh));
    if r == 0 {
        let p = |x: i64, y: i64| {
            Some(Point2::new(
                center.x.checked_add(Nm(x))?,
                center.y.checked_add(Nm(y))?,
            ))
        };
        return Some(Polygon::new(vec![
            p(-hw, -hh)?,
            p(hw, -hh)?,
            p(hw, hh)?,
            p(-hw, hh)?,
        ]));
    }
    let mut out = Vec::new();
    // Corner centers counterclockwise from the lower right, each arc starting at its quarter angle.
    let corners = [
        (hw - r, -hh + r, -90.0),
        (hw - r, hh - r, 0.0),
        (-hw + r, hh - r, 90.0),
        (-hw + r, -hh + r, 180.0),
    ];
    for (cx, cy, start) in corners {
        for k in 0..=CORNER_SEGMENTS {
            let deg: f64 = start + 90.0 * f64::from(k) / f64::from(CORNER_SEGMENTS);
            let rad = deg * (core::f64::consts::PI / 180.0);
            let dx = zap_base::num::round::round_f64_to_i64(r as f64 * zap_base::num::math::cos(rad))?;
            let dy = zap_base::num::round::round_f64_to_i64(r as f64 * zap_base::num::math::sin(rad))?;
            out.push(Point2::new(
                center.x.checked_add(Nm(cx + dx))?,
                center.y.checked_add(Nm(cy + dy))?,
            ));
        }
    }
    out.dedup();
    Some(Polygon::new(out))
}

/// The polygon an outline statement describes. `fits parts` needs the courtyard boxes of the placed parts
/// (`boxes`); it is `None` without any.
pub fn outline_polygon(spec: &OutlineSpec, boxes: &[(Point2, Point2)]) -> Option<Polygon> {
    match spec {
        OutlineSpec::Rect {
            center,
            width,
            height,
            radius,
        } => rounded_rect(*center, *width, *height, *radius),
        OutlineSpec::Polygon(points) => Some(Polygon::new(points.clone())),
        OutlineSpec::Area { outer, holes } => Some(Polygon {
            holes: holes.clone(),
            ..Polygon::new(outer.clone())
        }),
        OutlineSpec::Fit { margin, radius, .. } => {
            let min_x = boxes.iter().map(|b| b.0.x.0).min()?.checked_sub(margin.0)?;
            let min_y = boxes.iter().map(|b| b.0.y.0).min()?.checked_sub(margin.0)?;
            let max_x = boxes.iter().map(|b| b.1.x.0).max()?.checked_add(margin.0)?;
            let max_y = boxes.iter().map(|b| b.1.y.0).max()?.checked_add(margin.0)?;
            let center = Point2::new(Nm(min_x + (max_x - min_x) / 2), Nm(min_y + (max_y - min_y) / 2));
            rounded_rect(center, Nm(max_x - min_x), Nm(max_y - min_y), *radius)
        }
    }
}

/// The outline as stated, around the parts it names where it fits parts.
pub fn stated_outline(
    spec: &OutlineSpec,
    design: &Design,
    placements: &Placements,
    footprints: &Footprints,
) -> Option<Polygon> {
    let boxes = match spec {
        OutlineSpec::Fit { parts, .. } => boxes_of(design, placements, footprints, parts),
        // The others say where they are.
        _ => Vec::new(),
    };
    outline_polygon(spec, &boxes)
}

/// The courtyard boxes (lower left, upper right) of every placed part on the board.
pub fn part_boxes(
    design: &Design,
    placements: &Placements,
    footprints: &Footprints,
) -> Vec<(Point2, Point2)> {
    boxes_of(design, placements, footprints, &[])
}

/// The boxes of the parts at or below `among`, of all where it is empty.
fn boxes_of(
    design: &Design,
    placements: &Placements,
    footprints: &Footprints,
    among: &[Path],
) -> Vec<(Point2, Point2)> {
    design
        .instances()
        .iter()
        .filter(|(path, _)| design.is_on_board(path))
        .filter(|(path, _)| among.is_empty() || among.iter().any(|a| path.starts_with(a)))
        .filter_map(|(path, _)| {
            let world = placements.world(path)?;
            let rect = board_box(&resolve(design, path, footprints), &world.frame)?;
            let (hw, hh) = (rect.width.0 / 2, rect.height.0 / 2);
            Some((
                Point2::new(Nm(rect.center.x.0 - hw), Nm(rect.center.y.0 - hh)),
                Point2::new(Nm(rect.center.x.0 + hw), Nm(rect.center.y.0 + hh)),
            ))
        })
        .collect()
}
