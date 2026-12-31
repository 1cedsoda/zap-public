//! Loose parts that belong somewhere: a capacitor beside the pin it decouples, the parts of a group beside each other. No
//! constraint moves them, so each takes the free place that is nearest to what pulls it, one after the other. That costs a
//! look around per part, where a common solve would weigh every part against every other.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, Vec2};
use zap_geom::board::relation::Judge;
use zap_geom::board::{Placement, Placements};
use zap_geom::layers::Side;
use zap_geom::sketch::Rect;
use zap_model::{OutlineSpec, Path, PlaceAnchor};

use super::{PlaceInput, SoftTerm};
use crate::board::auto_place;
use crate::board::layout::{board_rect, corners, outline_polygon, overlap, put_origin};

/// The distance of two rings of places that are tried, and how many rings there are.
const RING: i64 = 250_000;
const RINGS: i64 = 120;
/// The cell of the index of what is there.
const CELL: i64 = 5_000_000;
/// How many places along the longer side of the board are tried for a part that nothing pulls.
const STEPS: i64 = 160;
/// A net with more pins than this pulls no part.
const FEW: usize = 6;

/// The boxes on a side of the board by the cells they touch.
#[derive(Default)]
struct Taken(BTreeMap<(bool, i64, i64), Vec<Rect>>);

impl Taken {
    fn cells(side: Side, rect: &Rect) -> impl Iterator<Item = (bool, i64, i64)> {
        let [low, _, high, _] = corners(rect);
        let of = |v: Nm| v.0.div_euclid(CELL);
        let bottom = side.is_bottom();
        (of(low.x)..=of(high.x)).flat_map(move |x| (of(low.y)..=of(high.y)).map(move |y| (bottom, x, y)))
    }

    fn add(&mut self, side: Side, rect: Rect) {
        for cell in Taken::cells(side, &rect) {
            self.0.entry(cell).or_default().push(rect);
        }
    }

    fn is_free(&self, side: Side, rect: &Rect) -> bool {
        Taken::cells(side, rect).all(|cell| {
            let there = self.0.get(&cell);
            there.is_none_or(|boxes| !boxes.iter().any(|b| overlap(b, rect)))
        })
    }
}

/// What pulls a part: a point on it and the point it wants to be at.
type Pull<'i> = (&'i PlaceAnchor, &'i PlaceAnchor);

/// The pulls of each part, by the part that comes.
fn pulls<'i>(input: &'i PlaceInput<'_>) -> BTreeMap<&'i Path, Vec<Pull<'i>>> {
    let mut out: BTreeMap<&Path, Vec<Pull<'_>>> = BTreeMap::new();
    let wishes = input
        .options
        .soft
        .iter()
        .map(|SoftTerm::Attract { a, b, .. }| (a, b));
    for (a, b) in wishes.chain(input.options.gather.iter().map(|(a, b)| (a, b))) {
        if a.instance() != b.instance() {
            out.entry(a.instance()).or_default().push((a, b));
        }
    }
    out
}

/// The outline of the board, where somebody stated one that does not follow the parts, and its cutouts as boxes.
pub(super) fn stated_edge(input: &PlaceInput<'_>) -> Option<(crate::route::Shape, Vec<Rect>)> {
    let (spec, _) = input.layout.outline.as_ref()?;
    if matches!(spec, OutlineSpec::Fit { .. }) {
        return None;
    }
    let polygon = outline_polygon(spec, &[])?;
    let holes = polygon
        .holes
        .iter()
        .filter_map(|hole| around_points(hole))
        .collect();
    Some((crate::route::Shape::Polygon(polygon.outer), holes))
}

/// The box around `points`.
fn around_points(points: &[Point2]) -> Option<Rect> {
    let xs = || points.iter().map(|p| p.x.0);
    let ys = || points.iter().map(|p| p.y.0);
    let (left, right) = (xs().min()?, xs().max()?);
    let (low, high) = (ys().min()?, ys().max()?);
    let center = Point2::new(Nm(left + (right - left) / 2), Nm(low + (high - low) / 2));
    Some(Rect::new(center, Nm(right - left), Nm(high - low)))
}

fn within(edge: &crate::route::Shape, rect: &Rect) -> bool {
    corners(rect).iter().all(|c| edge.within(*c, Nm(2)))
}

/// The parts of `loose` that reach over the stated outline.
pub(super) fn outside(
    input: &PlaceInput<'_>,
    placements: &Placements,
    loose: &BTreeSet<Path>,
) -> BTreeSet<Path> {
    let Some((edge, _)) = stated_edge(input) else {
        return BTreeSet::new();
    };
    let reaches =
        |path: &&Path| lying(input, placements, path).is_some_and(|(_, rect)| !within(&edge, &rect));
    loose.iter().filter(reaches).cloned().collect()
}

/// Puts the parts of `open` that have no place yet inside the stated outline, the largest first: each at the free place
/// nearest to the parts it is connected to, or to the middle. One that finds none is left to [`auto_place`].
pub(super) fn inside(
    input: &PlaceInput<'_>,
    placements: &mut Placements,
    open: &BTreeSet<Path>,
    pose: impl Fn(&Path) -> Placement,
) {
    let Some((edge, holes)) = stated_edge(input) else {
        return;
    };
    let crate::route::Shape::Polygon(outer) = &edge else {
        return;
    };
    let Some(board) = around_points(outer) else { return };
    let mut waiting: Vec<(i128, &Path)> = Vec::new();
    let without: Vec<&Path> = open.iter().filter(|p| placements.world(p).is_none()).collect();
    for path in without {
        placements.place(path.clone(), pose(path));
        let area =
            lying(input, placements, path).map(|(_, r)| i128::from(r.width.0) * i128::from(r.height.0));
        placements.remove(path);
        waiting.extend(area.map(|area| (area, path)));
    }
    if waiting.is_empty() {
        return;
    }
    waiting.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
    let mut taken = Taken::default();
    for path in input
        .design
        .instances()
        .keys()
        .filter(|p| input.design.is_on_board(p))
    {
        if let Some((side, rect)) = lying(input, placements, path) {
            taken.add(side, rect);
        }
    }
    for hole in holes {
        taken.add(Side::Top, hole);
        taken.add(Side::Bottom, hole);
    }
    let netlist = input.design.netlist();
    let step = (board.width.0.max(board.height.0) / STEPS).max(2 * RING);
    for (_, path) in waiting {
        // Rails reach every part and say nothing about a place.
        let near: BTreeSet<Path> = zap_geom::board::footprint::pins_of(input.design, path)
            .iter()
            .filter_map(|pin| netlist.net_of(pin))
            .filter(|net| net.pins.len() <= FEW)
            .flat_map(|net| &net.pins)
            .filter_map(|pin| pin.parent())
            .filter(|other| other != path)
            .collect();
        let near: Vec<Point2> = near
            .iter()
            .filter_map(|other| Some(lying(input, placements, other)?.1.center))
            .collect();
        let count = i64::try_from(near.len()).unwrap_or(1).max(1);
        let to = match near.is_empty() {
            true => board.center,
            false => Point2::new(
                Nm(near.iter().map(|p| p.x.0 / count).sum()),
                Nm(near.iter().map(|p| p.y.0 / count).sum()),
            ),
        };
        placements.place(path.clone(), pose(path));
        let found = lying(input, placements, path).and_then(|(side, rect)| {
            let mut best: Option<(i128, Point2)> = None;
            // Counted from the middle, so that a part alone lies in it.
            for i in -STEPS / 2..=STEPS / 2 {
                for j in -STEPS / 2..=STEPS / 2 {
                    let center =
                        Point2::new(Nm(board.center.x.0 + i * step), Nm(board.center.y.0 + j * step));
                    let (x, y) = (i128::from(center.x.0 - to.x.0), i128::from(center.y.0 - to.y.0));
                    let far = x * x + y * y;
                    if best.is_some_and(|(least, _)| least <= far) {
                        continue;
                    }
                    let there = Rect::new(center, rect.width, rect.height);
                    if within(&edge, &there) && taken.is_free(side, &there) {
                        best = Some((far, center));
                    }
                }
            }
            let (_, center) = best?;
            let start = placements.world(path)?.frame.apply_point(Point2::ORIGIN)?;
            let by = Vec2::new(
                center.x.checked_sub(rect.center.x)?,
                center.y.checked_sub(rect.center.y)?,
            );
            put_origin(placements, path, start.checked_add(by)?)
                .then_some((side, Rect::new(center, rect.width, rect.height)))
        });
        match found {
            Some((side, rect)) => taken.add(side, rect),
            None => {
                placements.remove(path);
            }
        }
    }
}

/// Puts every part of `loose` that something pulls next to it. The others, and those without a free place, are left to
/// [`inside`] and [`auto_place`]; `pose` is how a part lies.
pub(super) fn attach(
    input: &PlaceInput<'_>,
    placements: &mut Placements,
    loose: &BTreeSet<Path>,
    pose: impl Fn(&Path) -> Placement,
) -> Vec<Path> {
    let pulls = pulls(input);
    let comes = |p: &Path| loose.contains(p) && pulls.contains_key(p);
    if !loose.iter().any(comes) {
        return Vec::new();
    }
    // What is loose and follows nobody goes first, to where it goes without the others.
    if loose.iter().any(|p| !comes(p)) {
        let mut all = placements.clone();
        let others = loose.iter().filter(|p| !comes(p)).cloned().collect();
        inside(input, &mut all, &others, &pose);
        let _ = auto_place(input.design, &mut all, input.footprints);
        for path in loose.iter().filter(|p| !comes(p)) {
            if let Some(at) = all.get(path) {
                placements.place(path.clone(), *at);
            }
        }
    }
    let mut taken = Taken::default();
    let paths = input.design.instances().keys();
    for path in paths.filter(|p| input.design.is_on_board(p)) {
        if let Some((side, rect)) = lying(input, placements, path) {
            taken.add(side, rect);
        }
    }
    let edge = stated_edge(input).map(|(edge, holes)| {
        for hole in holes {
            taken.add(Side::Top, hole);
            taken.add(Side::Bottom, hole);
        }
        edge
    });

    // A part can come once one of those that pull it has a place.
    let mut waiting: BTreeMap<&Path, Vec<&Path>> = BTreeMap::new();
    let mut ready: VecDeque<&Path> = VecDeque::new();
    for path in loose.iter().filter(|p| comes(p)) {
        let hosts = || pulls.get(path).into_iter().flatten().map(|(_, to)| to.instance());
        if hosts().any(|h| placements.world(h).is_some()) {
            ready.push_back(path);
        } else {
            hosts().for_each(|h| waiting.entry(h).or_default().push(path));
        }
    }
    let mut placed = Vec::new();
    let mut done: BTreeSet<&Path> = BTreeSet::new();
    while let Some(path) = ready.pop_front() {
        if !done.insert(path) {
            continue;
        }
        let mine = pulls.get(path).map_or(&[][..], Vec::as_slice);
        if let Some((side, rect)) = settle(input, placements, path, mine, (&taken, edge.as_ref()), &pose) {
            taken.add(side, rect);
            placed.push(path.clone());
            ready.extend(waiting.remove(path).unwrap_or_default());
        }
    }
    placed
}

/// The side and the box of a part that has a place.
fn lying(input: &PlaceInput<'_>, placements: &Placements, path: &Path) -> Option<(Side, Rect)> {
    let world = placements.world(path)?;
    Some((
        world.side,
        board_rect(input.design, input.footprints, path, &world.frame)?,
    ))
}

/// Puts one part at the free place nearest to what pulls it; without one it gets none.
fn settle(
    input: &PlaceInput<'_>,
    placements: &mut Placements,
    path: &Path,
    pulls: &[Pull<'_>],
    (taken, edge): (&Taken, Option<&crate::route::Shape>),
    pose: &impl Fn(&Path) -> Placement,
) -> Option<(Side, Rect)> {
    placements.place(path.clone(), pose(path));
    let start = placements.world(path)?.frame.apply_point(Point2::ORIGIN);
    let ends = {
        let judge = Judge::new(input.design, input.footprints, placements);
        // The pad that is on the net of the other end comes, as far as the end does not name one.
        let own = |a: &PlaceAnchor, to: &PlaceAnchor| match a {
            PlaceAnchor::Pin { .. } | PlaceAnchor::Pad { .. } => judge.point(a),
            _ => judge.near_pad(path, to).or_else(|| judge.point(a)),
        };
        let ends = pulls
            .iter()
            .filter_map(|(a, to)| Some((own(a, to)?, judge.point(to)?)));
        ends.collect::<Vec<(Point2, Point2)>>()
    };
    let found = start
        .zip(lying(input, placements, path))
        .and_then(|(start, (side, rect))| {
            let (own, to) = *ends.first()?;
            let inside = |rect: &Rect| edge.is_none_or(|e| within(e, rect));
            let first = Vec2::new(to.x.checked_sub(own.x)?, to.y.checked_sub(own.y)?);
            let cost = |by: Vec2| -> f64 {
                let each = ends.iter().map(|(p, q)| {
                    let (x, y) = (q.x.0 - p.x.0 - by.x.0, q.y.0 - p.y.0 - by.y.0);
                    zap_base::num::math::hypot(x as f64, y as f64)
                });
                each.sum()
            };
            let by = (0..RINGS).find_map(|ring| {
                let mut best: Option<(f64, Vec2)> = None;
                for by in around(ring) {
                    let Some(by) = first.checked_add(by) else { continue };
                    let Some(center) = rect.center.checked_add(by) else {
                        continue;
                    };
                    let there = Rect::new(center, rect.width, rect.height);
                    if !taken.is_free(side, &there) || !inside(&there) {
                        continue;
                    }
                    let cost = cost(by);
                    if best.is_none_or(|(least, _)| cost < least) {
                        best = Some((cost, by));
                    }
                }
                best.map(|(_, by)| by)
            })?;
            put_origin(placements, path, start.checked_add(by)?).then_some(())
        });
    if found.is_none() {
        placements.remove(path);
        return None;
    }
    lying(input, placements, path)
}

/// Offsets on a ring, more of them the farther out it is.
fn around(ring: i64) -> impl Iterator<Item = Vec2> {
    let count = if ring == 0 { 1 } else { (4 * ring).clamp(8, 48) };
    let radius = (ring * RING) as f64;
    (0..count).filter_map(move |i| {
        let turn = 2.0 * core::f64::consts::PI * i as f64 / count as f64;
        let (sin, cos) = zap_base::num::math::sin_cos(turn);
        Some(Vec2::new(
            Nm(round_f64_to_i64(radius * cos)?),
            Nm(round_f64_to_i64(radius * sin)?),
        ))
    })
}
