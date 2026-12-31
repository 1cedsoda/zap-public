//! Gaps within one shape, and between shapes of one net or one drawing, that are too narrow to make: the fab closes them.
//!
//! What a shape gains by growing and shrinking again by half a limit is where it is closed. Most of that is no gap: every
//! concave corner and every wedge between a track and a pad gets a little fuller. A gap has a mouth at both ends, or none
//! where copper surrounds it; a wedge has one. A slot that ends in the copper has one, too, and counts from a length that
//! nobody draws by accident.

use std::collections::BTreeMap;

use zap_base::num::Nm;
use zap_geom::board::Board;
use zap_geom::board::measure::{Item, Owner, Slits, Spot};
use zap_geom::poly::{Rect, Shape};

use super::elements::{Copper, Elements, Opening, Silk};
use super::facing;
use super::index::{grow, touch};
use super::measure::{item, spot, union_box};

#[cfg(test)]
mod tests;

/// How exactly the arcs of growing and shrinking are followed.
const FINE: Nm = Nm(1_000);
/// Closed strips thinner than this come from the flattening of arcs.
const THIN: f64 = 5_000.0;
/// How far around a closed place its mouths and its walls are looked for.
const EDGE: Nm = Nm(3_000);
/// From this length on a gap counts though it ends in the copper, or though its two sides are joined beside it.
const LONG: f64 = 1_000_000.0;
/// Copper of one net has to face itself along this many limits: two corners of a pour, or two vias, that nearly touch
/// are apart by chance, and nothing depends on it.
const RUN: i64 = 5;
/// Two sides that are joined this near to a gap are one piece of copper with or without it.
const BESIDE: Nm = Nm(500_000);

/// A place that closes.
struct Slit {
    region: Shape,
    at: Rect,
    long: bool,
}

/// The part of `whole` around every place where two sides are closer than `below`. Closing a whole pour takes a hundred
/// times as long as finding out that nothing in it closes. With the places themselves: further out the cut takes walls
/// away.
fn close_sides(whole: &Shape, below: Nm, least: Nm) -> (Shape, Vec<Rect>) {
    let apart = (least.0 / 2).max(facing::around_a_disc(below).0);
    let mut windows = facing::gaps(whole.rings(), below, Nm(apart), LONG);
    // In a small or pointed hole every edge is near to every other one along the ring.
    let holes = whole.polygons().iter().flat_map(|p| p.holes());
    let narrow = holes.filter(|hole| facing::is_narrow_hole(hole, below));
    windows.extend(narrow.filter_map(|hole| Shape::polygon(hole.points()).ok()?.bbox()));
    let margin = Nm(apart + 2 * below.0);
    let around: Vec<Shape> = windows
        .iter()
        .map(|w| grow(w, margin))
        .filter_map(|w| Shape::rect(w.min, w.max).ok())
        .collect();
    if around.is_empty() {
        return (Shape::empty(), windows);
    }
    (whole.intersection(&Shape::union_all(&around)), windows)
}

fn wide(r: &Rect) -> i64 {
    (r.max.x.0 - r.min.x.0).max(r.max.y.0 - r.min.y.0)
}

/// The places where gaps of `whole` that are narrower than `below` close along `least` or more.
fn slits(whole: &Shape, below: Nm, least: Nm) -> Vec<Slit> {
    // A gap of the limit stays, also one that was rounded from another unit.
    let half = Nm(((below.0 - FINE.0) / 2).max(0));
    let (whole, places) = &close_sides(whole, below, least);
    if whole.is_empty() {
        return Vec::new();
    }
    let Ok(closed) = whole.grow(half, FINE).and_then(|s| s.shrink(half, FINE)) else {
        return Vec::new();
    };
    let mut out: Vec<Slit> = Vec::new();
    for polygon in closed.difference(whole).polygons() {
        let region = Shape::from_polygon(polygon.clone());
        let long = region.rings().map(facing::length).sum::<f64>() / 2.0;
        if long < least.0 as f64 || (region.area() as f64) < THIN * long {
            continue;
        }
        if let Some(at) = region.bbox().filter(|at| places.iter().any(|p| touch(p, at))) {
            let long = long >= LONG;
            out.push(Slit { region, at, long });
        }
    }
    if out.is_empty() {
        return out;
    }
    let around: Vec<Shape> = out
        .iter()
        .filter_map(|s| s.region.grow(EDGE, FINE).ok())
        .collect();
    if around.len() != out.len() {
        return Vec::new();
    }
    let open = Shape::union_all(&around).difference(&closed);
    let mouths: Vec<(Rect, Shape)> = open
        .polygons()
        .iter()
        .filter_map(|p| {
            let mouth = Shape::from_polygon(p.clone());
            let r = mouth.bbox()?;
            (wide(&r) > 2 * EDGE.0).then_some((r, mouth))
        })
        .collect();
    let mut around = around.iter();
    out.retain(|slit| {
        let near = around.next();
        let mut own = mouths.iter().filter(|(at, mouth)| {
            touch(&grow(&slit.at, EDGE), at) && near.is_some_and(|n| n.overlaps(mouth))
        });
        match (own.next(), own.next()) {
            // The mouth of a slot is as narrow as the slot; a shallow bay has a wide one.
            (Some((at, _)), None) => slit.long && wide(at) <= 2 * below.0,
            _ => true,
        }
    });
    out
}

/// How wide a slit is where it is widest.
fn width(slit: &Slit, below: Nm) -> Nm {
    let (mut kept, mut gone) = (0, below.0 / 2);
    while gone - kept > 1 {
        let middle = kept + (gone - kept) / 2;
        if slit.region.shrink(Nm(middle), FINE).is_ok_and(|s| !s.is_empty()) {
            kept = middle;
        } else {
            gone = middle;
        }
    }
    Nm(2 * kept)
}

/// Whether copper beside a slit joins its sides.
fn joined(whole: &Shape, slit: &Slit) -> bool {
    let grown = grow(&slit.at, BESIDE);
    let (Ok(window), Ok(near)) = (Shape::rect(grown.min, grown.max), slit.region.grow(EDGE, FINE)) else {
        return false;
    };
    let pieces = whole.near(&grown).intersection(&window);
    let walls = pieces
        .polygons()
        .iter()
        .filter(|p| Shape::from_polygon((*p).clone()).overlaps(&near));
    walls.count() < 2
}

/// Those of `shapes` that a slit lies between or in.
fn walls<'a, T>(shapes: &[&'a T], slit: &Slit, of: impl Fn(&T) -> (&Shape, &Rect)) -> Vec<&'a T> {
    let Ok(near) = slit.region.grow(EDGE, FINE) else {
        return Vec::new();
    };
    let reach = grow(&slit.at, EDGE);
    let is_wall = |s: &&&T| {
        let (shape, at) = of(s);
        touch(&reach, at) && near.overlaps(shape)
    };
    shapes.iter().filter(is_wall).copied().collect()
}

/// What shapes belong to that are looked at together: a net, or what has none by itself.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Together<'a> {
    Net(&'a str),
    Alone(usize),
}

impl<'a> Together<'a> {
    fn of(net: Option<&'a String>, index: usize) -> Together<'a> {
        net.map_or(Together::Alone(index), |net| Together::Net(net))
    }
}

pub(super) fn find(e: &Elements, board: &Board, what: Slits, below: Nm) -> Vec<Spot> {
    match what {
        Slits::Copper => copper(e, board, below),
        Slits::Mask => mask(e, board, below),
        Slits::Silk => silk(e, below),
    }
}

/// `items` without repeats, in their order.
fn each_once(items: impl Iterator<Item = Item>) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for item in items {
        if out.iter().all(|i| i.owner != item.owner) {
            out.push(item);
        }
    }
    out
}

fn copper(e: &Elements, board: &Board, below: Nm) -> Vec<Spot> {
    let mut groups: BTreeMap<(usize, Together<'_>), Vec<&Copper>> = BTreeMap::new();
    for (index, c) in e.copper.iter().enumerate() {
        for layer in &c.layers {
            let key = (*layer, Together::of(c.net.as_ref(), index));
            groups.entry(key).or_default().push(c);
        }
    }
    let mut out: Vec<Spot> = Vec::new();
    for ((layer, _), shapes) in &groups {
        let whole = Shape::union_all(shapes.iter().map(|c| &c.shape));
        for slit in slits(&whole, below, Nm(below.0.saturating_mul(RUN))) {
            if !slit.long && joined(&whole, &slit) {
                continue;
            }
            let walls = walls(shapes, &slit, |c| (&c.shape, &c.bbox));
            let items = each_once(walls.iter().map(|c| item(board, &c.owner, c.net.as_ref())));
            // The same pads and vias have the same gap on every layer.
            if !out.iter().any(|s| s.at == Some(slit.at) && s.items == items) {
                let size = width(&slit, below);
                out.push(spot(items, Some(slit.at), Some(*layer), size, below));
            }
        }
    }
    out
}

fn mask(e: &Elements, board: &Board, below: Nm) -> Vec<Spot> {
    let mut groups: BTreeMap<(bool, Together<'_>), Vec<&Opening>> = BTreeMap::new();
    for (index, o) in e.openings.iter().enumerate() {
        let key = (o.bottom, Together::of(o.net.as_ref(), index));
        groups.entry(key).or_default().push(o);
    }
    let mut out = Vec::new();
    for shapes in groups.values() {
        let whole = Shape::union_all(shapes.iter().map(|o| &o.shape));
        for slit in slits(&whole, below, below) {
            let walls = walls(shapes, &slit, |o| (&o.shape, &o.bbox));
            let items = each_once(walls.iter().map(|o| item(board, &o.owner, o.net.as_ref())));
            out.push(spot(items, Some(slit.at), None, width(&slit, below), below));
        }
    }
    out
}

/// One spot for each part or marking, as it is with thin lines.
fn silk(e: &Elements, below: Nm) -> Vec<Spot> {
    let mut groups: BTreeMap<(&Owner, bool), Vec<&Silk>> = BTreeMap::new();
    for s in &e.silk {
        groups.entry((&s.owner, s.bottom)).or_default().push(s);
    }
    let mut out = Vec::new();
    for ((owner, _), shapes) in &groups {
        let whole = Shape::union_all(shapes.iter().map(|s| &s.shape));
        let found = slits(&whole, below, below);
        let Some(at) = found.iter().map(|s| s.at).reduce(|a, b| union_box(&a, &b)) else {
            continue;
        };
        let size = found.iter().map(|s| width(s, below)).min().unwrap_or(Nm::ZERO);
        let of = Item {
            owner: (*owner).clone(),
            net: None,
            source: None,
        };
        out.push(Spot {
            count: found.len(),
            ..spot(vec![of], Some(at), None, size, below)
        });
    }
    out
}
