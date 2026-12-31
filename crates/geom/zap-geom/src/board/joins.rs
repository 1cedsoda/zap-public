//! Which pads the copper of a board joins, net by net.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher as _};
use std::sync::Arc;

use zap_base::num::Nm;
use zap_model::fast::FastMap;
use zap_model::{Design, Netlist, Path};

use crate::board::Board;
use crate::board::apart::{Prepared, touching};
use crate::board::content::{Content as _, ContentHasher, key_of};
use crate::board::copper::{CopperGeometry, CopperItem, Via};
use crate::board::footprint::{Footprints, PartAt, PartFootprint, parts_at};
use crate::board::memo::Memo;
use crate::board::near::{Area, Near, area_of_shape, grown};
use crate::board::zones::{PadShape, TOLERANCE, find, item_shape, pad_shapes, via_layers, via_shape};
use crate::footprint::PadKind;
use crate::poly::{Join, Polygon, Shape};

#[cfg(test)]
mod tests;

/// A shape and the key of its content.
#[derive(Clone, Debug)]
pub struct Keyed {
    pub shape: Arc<Shape>,
    pub key: u128,
}

impl Keyed {
    pub fn new(shape: Shape) -> Keyed {
        let key = key_of(&shape);
        Keyed {
            shape: Arc::new(shape),
            key,
        }
    }
}

/// The layers of a board, as [`JoinCache::pads`] reads them.
#[derive(Clone, Copy, Debug)]
pub struct Layers<'a> {
    board: &'a Board,
    key: u128,
}

impl<'a> Layers<'a> {
    pub fn of(board: &'a Board) -> Layers<'a> {
        let mut key = ContentHasher::default();
        board.stackup.copper().hash(&mut key);
        if board.is_divided() {
            board.regions.content(&mut key);
        }
        Layers {
            board,
            key: key.key(),
        }
    }
}

/// The pads of a net that its copper joins.
#[derive(Clone, Debug)]
pub struct NetJoins {
    /// Changes with the pairs.
    pub key: u128,
    /// Each pad of a group with the first pad of the group (path order).
    pub pairs: Arc<[(Terminal, Terminal)]>,
}

/// A pad as the end of a connection.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Terminal {
    pub pin: Path,
    /// `None` for a pin with one pad. Otherwise the number of the pad; where a pin has a number several times, from the
    /// second on with `:2`, `:3` in the order of the pads.
    pub pad: Option<Arc<str>>,
}

impl std::fmt::Display for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.pad {
            Some(pad) => write!(f, "{}#{pad}", self.pin),
            None => write!(f, "{}", self.pin),
        }
    }
}

impl Terminal {
    /// The inverse of its text: `mcu.dvdd#50`, `mcu.dvdd`.
    pub fn parse(text: &str) -> Option<Terminal> {
        // A key of a path may have a `#` in its quotes.
        let split = text.rsplit_once('#').filter(|(_, pad)| !pad.is_empty());
        let with_pad = split.and_then(|(pin, pad)| Some((Path::parse(pin)?, Some(Arc::from(pad)))));
        let (pin, pad) = with_pad.or_else(|| Some((Path::parse(text)?, None)))?;
        Some(Terminal { pin, pad })
    }
}

/// The terminal of each pad of `part`, by pad index; none for a pad without a pin and for a hole that is not plated.
pub fn terminals(part: &PartFootprint) -> Vec<Option<Terminal>> {
    let pads = part.footprint.pads.iter().enumerate();
    let pins: Vec<Option<&Path>> = pads
        .map(|(i, pad)| {
            part.pins
                .get(i)?
                .as_ref()
                .filter(|_| !matches!(pad.kind, PadKind::Hole(_)))
        })
        .collect();
    let mut count: FastMap<&Path, usize> = FastMap::default();
    pins.iter()
        .flatten()
        .for_each(|pin| *count.entry(pin).or_default() += 1);
    let mut seen: FastMap<(&Path, &str), usize> = FastMap::default();
    let named = pins.iter().zip(&part.footprint.pads).map(|(pin, pad)| {
        let pin = (*pin)?;
        let is_one = count.get(pin) == Some(&1);
        let pad = (!is_one).then(|| {
            let n = seen.entry((pin, &pad.number)).or_default();
            *n += 1;
            match *n {
                1 => Arc::from(pad.number.as_str()),
                n => Arc::from(format!("{}:{n}", pad.number)),
            }
        });
        Some(Terminal {
            pin: pin.clone(),
            pad,
        })
    });
    named.collect()
}
/// What hangs together on some nets, by the key of their copper. It takes longest for the net of a plane, so who lays the
/// copper hands it on to who draws it.
#[derive(Clone, Debug, Default)]
pub struct Found(Arc<[(u128, Arc<[usize]>)]>);
/// What joining the nets had to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JoinWork {
    pub nets: usize,
    /// Shapes grown as a whole.
    pub grown: usize,
    /// Pairs of shapes tested.
    pub pairs: usize,
    /// Nets, or layers of one, of which it was worked out what hangs together.
    pub groups: usize,
}

/// What [`net_joins`] and the 3D copper of a board keep between builds: the shapes of copper by what states them, and
/// the joins of a net by the shapes on it. A net none of whose copper changed is not looked at again; of one that
/// changed only new pairs of shapes are tested.
#[derive(Clone, Debug, Default)]
pub struct JoinCache {
    copper: Memo<Option<Keyed>>,
    pieces: Memo<Arc<[Keyed]>>,
    pads: Memo<Arc<[PadShape]>>,
    grown: Memo<Option<Keyed>>,
    overlaps: Memo<bool>,
    /// [`roots`] by the layers and shapes of the elements.
    roots: Memo<Arc<[usize]>>,
    /// What [`copper_groups_cached`] looked at last.
    asked: Vec<(Vec<Element>, Arc<[usize]>)>,
    nets: Memo<NetJoins>,
}

impl JoinCache {
    /// The shape of a track or an area ([`item_shape`]).
    pub fn item(&mut self, item: &CopperItem) -> Option<Keyed> {
        let key = match &item.geometry {
            CopperGeometry::Track { points, width } => key_of(&("track", points, width)),
            CopperGeometry::Area(shape) => key_of(&("area", shape)),
        };
        self.copper.get(key, || item_shape(item).map(Keyed::new))
    }

    /// The parts of an item that do not hang together by themselves: the polygons of an area.
    fn pieces(&mut self, item: &CopperItem) -> Arc<[Keyed]> {
        let Some(whole) = self.item(item) else {
            return Arc::default();
        };
        let polygons = whole.shape.polygons();
        if polygons.len() < 2 || matches!(item.geometry, CopperGeometry::Track { .. }) {
            return [whole.clone()].into();
        }
        let alone = |p: &Polygon| Keyed::new(Shape::from_pieces(vec![p.clone()]));
        self.pieces
            .get(whole.key, || polygons.iter().map(alone).collect())
    }

    /// The pad of a via ([`via_shape`]).
    pub fn via(&mut self, via: &Via) -> Option<Keyed> {
        let key = key_of(&("via", via.at, via.diameter));
        self.copper.get(key, || via_shape(via).map(Keyed::new))
    }

    /// The drill of a via.
    pub fn drill(&mut self, via: &Via) -> Option<Keyed> {
        let key = key_of(&("drill", via.at, via.drill));
        let shape = || Shape::circle(via.at, Nm(via.drill.0 / 2), TOLERANCE).ok();
        self.copper.get(key, || shape().map(Keyed::new))
    }

    /// The pads of a part ([`pad_shapes`]); none while it has no place.
    pub fn pads(&mut self, part: &PartAt<'_>, on: Layers<'_>) -> Arc<[PadShape]> {
        let Some(world) = &part.world else {
            return Arc::default();
        };
        let key = key_of(&(part.footprint_key, world.frame, world.side, on.key));
        self.pads
            .get(key, || pad_shapes(&part.part.footprint, world, on.board).into())
    }

    /// The shape grown by 1 nm, so that touching counts.
    fn grow(&mut self, of: &Keyed) -> Option<Keyed> {
        let grown = || of.shape.offset(Nm(1), Join::Bevel, TOLERANCE).ok();
        self.grown.get(of.key, || grown().map(Keyed::new))
    }

    /// Whether the copper of two pieces overlaps or touches: whether they overlap once both are grown by 1 nm. Growing
    /// takes a boolean over the whole shape, so only what comes closer than [`CLOSE`] without a clear answer pays for it:
    /// of a zone the pads at its edge, not the zone after every edit near it.
    fn meet(&mut self, a: Side<'_>, b: Side<'_>) -> bool {
        let (of_a, of_b) = (a.key_beside(b), b.key_beside(a));
        let key = key_of(&(of_a.min(of_b), of_a.max(of_b)));
        // Taken out for the time of the call, which fills the other tables.
        let mut overlaps = std::mem::take(&mut self.overlaps);
        let meet = overlaps.get(key, || {
            let (edges_a, edges_b) = (a.edges(), b.edges());
            if edges_a.apart(edges_b, Nm(CLOSE)) {
                return false;
            }
            if edges_a.share_a_spot(edges_b) {
                return true;
            }
            let (Some(a), Some(b)) = (self.grow(a.shape), self.grow(b.shape)) else {
                return false;
            };
            touching(&a.shape, &b.shape).unwrap_or_else(|| a.shape.overlaps(&b.shape))
        });
        self.overlaps = overlaps;
        meet
    }

    /// What [`copper_groups_cached`] found when it was asked last, for [`JoinCache::learn`], once the pieces of areas that
    /// `is_gone` says were taken away: the index in [`Board::copper`] and that of the polygon.
    pub fn found_without(&mut self, is_gone: impl Fn(usize, usize) -> bool) -> Found {
        let mut found = Vec::new();
        for (mut elements, roots) in std::mem::take(&mut self.asked) {
            let gone = |e: &Element| matches!(e.of, Of::Area(item, piece) if is_gone(item, piece));
            let gone: Vec<bool> = elements.iter().map(gone).collect();
            if !gone.contains(&true) {
                found.push((key_of_all(&elements), roots));
                continue;
            }
            // Without the piece the others of its group may be apart.
            let theirs: BTreeSet<usize> = roots
                .iter()
                .zip(&gone)
                .filter(|(_, g)| **g)
                .map(|(r, _)| *r)
                .collect();
            let mut stay = gone.iter().map(|g| !g);
            elements.retain(|_| stay.next().unwrap_or(true));
            let mut left: Vec<usize> = roots
                .iter()
                .zip(&gone)
                .filter(|(_, g)| !**g)
                .map(|(r, _)| *r)
                .collect();
            let open: Vec<usize> = (0..left.len()).filter(|i| theirs.contains(&left[*i])).collect();
            let alone: Vec<Element> = open.iter().map(|i| elements[*i].clone()).collect();
            for (i, root) in open.iter().zip(roots_of(&alone, self)) {
                // No other element has a number from there on.
                left[*i] = roots.len() + root;
            }
            let mut first: FastMap<usize, usize> = FastMap::default();
            let left = left.into_iter().enumerate();
            let roots = left.map(|(i, root)| *first.entry(root).or_insert(i)).collect();
            found.push((key_of_all(&elements), roots));
        }
        Found(found.into())
    }
    /// Takes in what another cache found about the same copper.
    pub fn learn(&mut self, found: &Found) {
        for (key, roots) in found.0.iter() {
            self.roots.learn(*key, Arc::clone(roots));
        }
    }

    /// What had to be done anew so far.
    pub fn work(&self) -> JoinWork {
        JoinWork {
            nets: self.nets.made(),
            grown: self.grown.made(),
            pairs: self.overlaps.made(),
            groups: self.roots.made(),
        }
    }

    /// Ends a build.
    pub fn sweep(&mut self) {
        self.copper.sweep();
        self.pieces.sweep();
        self.pads.sweep();
        self.grown.sweep();
        self.overlaps.sweep();
        self.roots.sweep();
        self.asked.clear();
        self.nets.sweep();
    }
}

/// Which pads the board's copper ([`Board::copper`], [`Board::vias`]) joins: pads, tracks, areas and vias of one net that
/// share a copper layer and overlap or touch are connected. Two pads of one pin are not, unless copper joins them, and of
/// an area each piece stands for itself. Each pad of a connected group of two or more is paired with the group's first
/// (path order).
pub fn copper_joins(design: &Design, board: &Board, footprints: &Footprints) -> Vec<(Terminal, Terminal)> {
    let parts = parts_at(design, &board.placements, footprints);
    net_joins(design, board, &parts, &mut JoinCache::default())
        .into_values()
        .flat_map(|net| net.pairs.to_vec())
        .collect()
}

/// Copper of one net that hangs together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// Sorted; none for an island without a pad.
    pub terminals: Vec<Terminal>,
    /// The pieces of areas: the index in [`Board::copper`] and that of the polygon in its shape.
    pub areas: Vec<(usize, usize)>,
    /// Indices in [`Board::copper`].
    pub tracks: Vec<usize>,
    /// Indices in [`Board::vias`].
    pub vias: Vec<usize>,
}

/// The copper of every net as [`copper_joins`] joins it. The groups are in the order of their first pads, those without a
/// pad last; a pad that nothing touches is a group of its own.
pub fn copper_groups(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
) -> BTreeMap<String, Vec<Group>> {
    copper_groups_cached(design, board, footprints, &mut JoinCache::default(), |_| true)
}

/// [`copper_groups`] of the nets `wanted`, whatever `cache` holds.
pub fn copper_groups_cached(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    cache: &mut JoinCache,
    wanted: impl Fn(&str) -> bool,
) -> BTreeMap<String, Vec<Group>> {
    let parts = parts_at(design, &board.placements, footprints);
    cache.asked.clear();
    let mut out = BTreeMap::new();
    for (net, elements) in elements(&design.netlist(), board, &parts, cache, wanted) {
        let roots = roots(&elements, cache);
        let mut by_root: BTreeMap<usize, Group> = BTreeMap::new();
        for (element, root) in elements.iter().zip(roots.iter()) {
            let group = by_root.entry(*root).or_default();
            match &element.of {
                Of::Pad(terminal) => group.terminals.push(terminal.clone()),
                Of::Area(item, piece) => group.areas.push((*item, *piece)),
                Of::Track(item) => group.tracks.push(*item),
                Of::Via(via) => group.vias.push(*via),
            }
        }
        let mut groups: Vec<Group> = by_root.into_values().collect();
        groups.iter_mut().for_each(|g| g.terminals.sort());
        groups.sort_by(|a, b| {
            let key = |g: &Group| (g.terminals.is_empty(), g.terminals.first().cloned());
            key(a).cmp(&key(b))
        });
        out.insert(net.to_owned(), groups);
        cache.asked.push((elements, roots));
    }
    out
}

/// More than two shapes grown by 1 nm come closer to each other, corners rounded to whole nanometers included.
const CLOSE: i64 = 8;
/// A shape with as many is a zone around other copper, looked at only near what may meet it.
const MANY_HOLES: usize = 16;

/// One of two shapes that may meet.
#[derive(Clone, Copy)]
struct Side<'a> {
    shape: &'a Keyed,
    prepared: &'a OnceCell<Prepared>,
    /// The box around the shape.
    area: Area,
}

impl<'a> Side<'a> {
    fn edges(&self) -> &'a Prepared {
        self.prepared.get_or_init(|| Prepared::new(&self.shape.shape))
    }

    /// The key of what of the shape can matter to `other`: of a zone only its edges there, so that a change elsewhere in
    /// it asks nothing anew.
    fn key_beside(&self, other: Side<'_>) -> u128 {
        if self
            .shape
            .shape
            .polygons()
            .iter()
            .map(|p| p.holes().len())
            .sum::<usize>()
            < MANY_HOLES
        {
            return self.shape.key;
        }
        let corner = other
            .shape
            .shape
            .polygons()
            .first()
            .and_then(|p| p.outer().points().first());
        corner
            .and_then(|at| self.edges().key_near(grown(other.area, 2 * CLOSE), *at))
            .unwrap_or(self.shape.key)
    }
}

/// What a piece of copper is of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Of {
    Pad(Terminal),
    /// A polygon of the shape of an item.
    Area(usize, usize),
    Track(usize),
    Via(usize),
}

impl Of {
    fn terminal(&self) -> Option<&Terminal> {
        match self {
            Of::Pad(terminal) => Some(terminal),
            _ => None,
        }
    }
}

/// A piece of copper of a net.
#[derive(Clone, Debug)]
struct Element {
    layers: Arc<[usize]>,
    shape: Keyed,
    of: Of,
}

impl Element {
    /// What decides with which others it hangs together.
    fn hash_into(&self, key: &mut ContentHasher) {
        self.layers.hash(key);
        key.write_u128(self.shape.key);
    }
}

/// The copper of the nets `wanted` with a pin on a pad or copper of their own. `parts` are those of `board`, at least all
/// with a pad on such a net.
fn elements<'d>(
    netlist: &'d Netlist,
    board: &'d Board,
    parts: impl IntoIterator<Item = &'d PartAt<'d>>,
    cache: &mut JoinCache,
    wanted: impl Fn(&str) -> bool,
) -> BTreeMap<&'d str, Vec<Element>> {
    let copper = board.stackup.copper();
    let layers = Layers::of(board);
    let mut by_net: BTreeMap<&str, Vec<Element>> = BTreeMap::new();
    for part in parts {
        let mut terminals = terminals(&part.part);
        for pad in cache.pads(part, layers).iter() {
            let terminal = terminals.get_mut(pad.index).and_then(Option::take);
            let (Some(terminal), Some(shape)) = (terminal, &pad.shape) else {
                continue;
            };
            if let Some(net) = netlist.net_of(&terminal.pin).filter(|net| wanted(&net.name)) {
                by_net.entry(&net.name).or_default().push(Element {
                    layers: Arc::clone(&pad.layers),
                    shape: shape.clone(),
                    of: Of::Pad(terminal),
                });
            }
        }
    }
    for (index, item) in board.copper.iter().enumerate() {
        let Some(net) = item.net.as_deref().filter(|net| wanted(net)) else {
            continue;
        };
        let is_track = matches!(item.geometry, CopperGeometry::Track { .. });
        for (piece, shape) in cache.pieces(item).iter().enumerate() {
            by_net.entry(net).or_default().push(Element {
                layers: [item.layer].into(),
                shape: shape.clone(),
                of: if is_track {
                    Of::Track(index)
                } else {
                    Of::Area(index, piece)
                },
            });
        }
    }
    for (index, via) in board.vias.iter().enumerate() {
        if let Some(net) = via.net.as_deref().filter(|net| wanted(net))
            && let Some(shape) = cache.via(via)
        {
            by_net.entry(net).or_default().push(Element {
                layers: via_layers(via, &copper).into(),
                shape,
                of: Of::Via(index),
            });
        }
    }
    by_net
}

/// [`copper_joins`] by net, for the nets with copper beside their pads or a pin on several pads. `parts` are those of
/// `board`; the result does not depend on what `cache` holds.
pub fn net_joins(
    design: &Design,
    board: &Board,
    parts: &[PartAt<'_>],
    cache: &mut JoinCache,
) -> BTreeMap<String, NetJoins> {
    let mut out = BTreeMap::new();
    for (net, elements) in elements(&design.netlist(), board, parts, cache, |_| true) {
        // The pads of two pins do not meet, or the design rules say so.
        if elements
            .iter()
            .all(|e| e.of.terminal().is_some_and(|t| t.pad.is_none()))
        {
            continue;
        }
        let read: Vec<_> = elements
            .iter()
            .map(|e| (&e.layers, e.shape.key, e.of.terminal()))
            .collect();
        let key = key_of(&read);
        // Taken out for the time of the call: joining a net fills the other tables.
        let mut nets = std::mem::take(&mut cache.nets);
        let joins = nets.get(key, || NetJoins {
            key,
            pairs: joined(&elements, cache).into(),
        });
        cache.nets = nets;
        out.insert(net.to_owned(), joins);
    }
    out
}

/// The joins of a net of [`net_joins`] by what `key` says is on it, which the caller knows without the shapes of its
/// copper. Only of nets whose key is new the copper is looked at.
#[derive(Debug)]
pub struct OnNet<'a> {
    pub net: &'a str,
    /// Of the pads and the copper of the net: their shapes, layers and terminals.
    pub key: u128,
    /// The parts with a pad on the net, by index, in their order.
    pub parts: Vec<usize>,
}

/// [`net_joins`] of the nets `asked`, in their order. `parts` are those of `board`.
pub fn joins_of(
    design: &Design,
    board: &Board,
    parts: &[PartAt<'_>],
    asked: &[OnNet<'_>],
    cache: &mut JoinCache,
) -> Vec<NetJoins> {
    let missing: Vec<&OnNet<'_>> = asked.iter().filter(|on| !cache.nets.has(on.key)).collect();
    if !missing.is_empty() {
        let nets: FastMap<&str, u128> = missing.iter().map(|on| (on.net, on.key)).collect();
        let theirs: BTreeSet<usize> = missing.iter().flat_map(|on| on.parts.iter().copied()).collect();
        let theirs = theirs.into_iter().filter_map(|i| parts.get(i));
        for (net, elements) in elements(&design.netlist(), board, theirs, cache, |net| {
            nets.contains_key(net)
        }) {
            if let Some(key) = nets.get(net) {
                let pairs = joined(&elements, cache).into();
                cache.nets.get(*key, || NetJoins { key: *key, pairs });
            }
        }
    }
    let none = |key| NetJoins {
        key,
        pairs: Arc::default(),
    };
    let known = asked.iter().map(|on| cache.nets.get(on.key, || none(on.key)));
    known.collect()
}

/// For each element the first of those that it hangs together with.
fn roots(elements: &[Element], cache: &mut JoinCache) -> Arc<[usize]> {
    // Taken out for the time of the call, which fills the other tables.
    let mut kept = std::mem::take(&mut cache.roots);
    let roots = kept.get(key_of_all(elements), || roots_of(elements, cache).into());
    cache.roots = kept;
    roots
}

/// The key of what decides which of the elements hang together.
fn key_of_all(elements: &[Element]) -> u128 {
    let mut key = ContentHasher::default();
    for element in elements {
        element.hash_into(&mut key);
    }
    key.key()
}

fn roots_of(elements: &[Element], cache: &mut JoinCache) -> Vec<usize> {
    let areas: Vec<Area> = elements.iter().map(|e| area_of_shape(&e.shape.shape)).collect();
    let near = Near::of(areas.iter().copied());
    // A zone is tested against every pad of its net.
    let prepared: Vec<OnceCell<Prepared>> = elements.iter().map(|_| OnceCell::new()).collect();
    let side = |i: usize| Side {
        shape: &elements[i].shape,
        prepared: &prepared[i],
        area: areas[i],
    };
    let mut parent: Vec<usize> = (0..elements.len()).collect();
    for (i, a) in elements.iter().enumerate() {
        near.any(grown(areas[i], CLOSE), |j| {
            let b = &elements[j];
            if j <= i
                || !a.layers.iter().any(|l| b.layers.contains(l))
                || find(&mut parent, i) == find(&mut parent, j)
            {
                return false;
            }
            if cache.meet(side(i), side(j)) {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                parent[ri.max(rj)] = ri.min(rj);
            }
            false
        });
    }
    (0..elements.len()).map(|i| find(&mut parent, i)).collect()
}

fn joined(elements: &[Element], cache: &mut JoinCache) -> Vec<(Terminal, Terminal)> {
    let mut groups: BTreeMap<usize, Vec<&Terminal>> = BTreeMap::new();
    for (element, root) in elements.iter().zip(roots(elements, cache).iter()) {
        if let Some(terminal) = element.of.terminal() {
            groups.entry(*root).or_default().push(terminal);
        }
    }
    let mut pairs = Vec::new();
    for mut terminals in groups.into_values() {
        terminals.sort();
        if let Some((first, rest)) = terminals.split_first() {
            pairs.extend(rest.iter().map(|t| ((*first).clone(), (*t).clone())));
        }
    }
    pairs
}
