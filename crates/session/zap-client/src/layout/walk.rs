//! Copper from one to the next, for a hand without a mouse: the tracks, nets and pads around a place, the nearest first.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_protocol::command::CommandId;
use zap_protocol::scene::{Pick, PickKind};
use zap_protocol::{SceneSnapshot, ViewKey};
use zap_scene::{LayerRole, PickId, Shape};

use super::routing::{nearest_on, route_tool};
use super::{dist2, pad_center};
use crate::focus::NetIndex;
use crate::view::{Shown, pick_kind_at};
use crate::{Client, Connection, Tool};

/// What a walk stops at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copper {
    /// The lines of a net that meet end to end, also through a via.
    Track,
    /// A net once, where its copper is nearest.
    Net,
    Pad,
}

impl Copper {
    /// What `command` walks along, and whether forward.
    pub fn of(command: CommandId) -> Option<(Copper, bool)> {
        Some(match command {
            CommandId::NextTrack => (Copper::Track, true),
            CommandId::PreviousTrack => (Copper::Track, false),
            CommandId::NextNet => (Copper::Net, true),
            CommandId::PreviousNet => (Copper::Net, false),
            CommandId::NextPad => (Copper::Pad, true),
            CommandId::PreviousPad => (Copper::Pad, false),
            _ => return None,
        })
    }
}

/// A place on copper that a click there takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub pick: Pick,
    pub at: Point2,
    /// Its place in the order of the walk.
    rank: usize,
}

/// Copper that is one stop, by the places on it where one could stand.
struct Piece {
    pick: PickId,
    /// The square of how far the nearest place is.
    away: i128,
    /// The nearest first.
    places: Vec<Point2>,
}

impl Piece {
    fn queued(self, board: &SceneSnapshot) -> Queued {
        Queued {
            away: self.away,
            name: board.pick(self.pick).map(|p| p.name.clone()).unwrap_or_default(),
            at: self.places.first().map_or((0, 0), |p| (p.x.0, p.y.0)),
            pick: self.pick,
            places: self.places,
            stands: false,
        }
    }
}

/// A piece on the way, in the order of a walk: by distance, then by what never changes between two runs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Queued {
    away: i128,
    name: String,
    at: (i64, i64),
    pick: PickId,
    places: Vec<Point2>,
    /// A click at `at` takes it.
    stands: bool,
}

/// The stops of a walk in their order, found as far as they are asked for: whether a click takes the copper at a place
/// costs a look at the whole board.
struct Walk<'a, C: Connection> {
    client: &'a Client<C>,
    board: &'a SceneSnapshot,
    from: Point2,
    ahead: BTreeSet<Queued>,
    passed: Vec<Stop>,
}

impl<C: Connection> Walk<'_, C> {
    fn get(&mut self, rank: usize) -> Option<Stop> {
        while self.passed.len() <= rank {
            let next = self.next()?;
            self.passed.push(next);
        }
        self.passed.get(rank).cloned()
    }

    fn last(&mut self) -> Option<Stop> {
        while let Some(next) = self.next() {
            self.passed.push(next);
        }
        self.passed.last().cloned()
    }

    fn next(&mut self) -> Option<Stop> {
        while let Some(mut piece) = self.ahead.pop_first() {
            let Some(pick) = self.board.pick(piece.pick) else {
                continue;
            };
            if piece.stands || pick.kind == PickKind::Pad {
                return Some(Stop {
                    pick: pick.clone(),
                    at: Point2::new(Nm(piece.at.0), Nm(piece.at.1)),
                    rank: self.passed.len(),
                });
            }
            let taken = |at: &&Point2| self.client.copper_at(**at, Nm::ZERO).as_ref() == Some(pick);
            let everything = Shown::default();
            let pad = |at| pick_kind_at(self.board, at, Nm::ZERO, &[PickKind::Pad], everything);
            let beside = |at: &&Point2| pad(**at).is_none();
            // Where other copper lies over the nearest place the stop is farther, and others may come before it.
            let mut places = piece.places.iter().filter(taken);
            let Some(first) = places.clone().next().copied() else {
                continue;
            };
            // Beside a pad: the end of a track on it cannot be dragged, and the tools that draw take the pad. From a pad
            // its own track is still the nearest.
            let at = places.find(beside).copied().unwrap_or(first);
            (piece.at, piece.away, piece.stands) = ((at.x.0, at.y.0), dist2(self.from, first), true);
            self.ahead.insert(piece);
        }
        None
    }
}

fn middle(a: Point2, b: Point2) -> Point2 {
    let half = |a: Nm, b: Nm| Nm(a.0 + (b.0 - a.0) / 2);
    Point2::new(half(a.x, b.x), half(a.y, b.y))
}

/// The first of the pieces that `i` was joined with.
fn root(joined: &[usize], mut i: usize) -> usize {
    while joined[i] != i {
        i = joined[i];
    }
    i
}

impl<C: Connection> Client<C> {
    /// The stop after `now` (before it, backwards), around the ends, on a walk that began at `from`. Without `now` the
    /// nearest one, which can be where the person is. Copper that lies wholly under that of another net is left out: a
    /// click would take the other.
    pub fn next_copper(&self, kind: Copper, from: Point2, now: Option<&Stop>, forward: bool) -> Option<Stop> {
        let mut walk = self.walk(self.board()?, kind, from);
        match (now.map(|s| s.rank), forward) {
            (Some(rank), true) => walk.get(rank + 1).or_else(|| walk.get(0)),
            (None, true) => walk.get(0),
            (Some(rank @ 1..), false) => walk.get(rank - 1),
            (Some(0) | None, false) => walk.last(),
        }
    }

    /// The place to take the net `name` at, as near to `from` as its copper comes; on one of its pads while it has none.
    pub fn copper_of_net(&self, name: &str, from: Point2) -> Option<Stop> {
        let board = self.board()?;
        let index = NetIndex::new(&board.nets);
        let net = index.at(name)?;
        [Copper::Net, Copper::Pad].into_iter().find_map(|kind| {
            let mut walk = self.walk(board, kind, from);
            walk.ahead
                .retain(|p| board.pick(p.pick).and_then(|pick| index.of_pick(pick)) == Some(net));
            walk.get(0)
        })
    }

    pub fn copper_of_pad(&self, name: &str) -> Option<Stop> {
        let at = pad_center(self.replica.scenes.get(&ViewKey::Board)?, name)?;
        let pick = Pick {
            kind: PickKind::Pad,
            name: name.to_owned(),
        };
        Some(Stop { pick, at, rank: 0 })
    }

    /// The nets of the board and the pads on them.
    pub fn copper_names(&self) -> (Vec<String>, Vec<String>) {
        let Some(board) = self.board() else {
            return Default::default();
        };
        let index = NetIndex::new(&board.nets);
        let nets = board.nets.nets.iter().map(|n| n.name.clone()).collect();
        let pads = board.picks.iter().map(|(_, pick)| pick);
        let pads = pads.filter(|p| p.kind == PickKind::Pad && index.of_pick(p).is_some());
        (nets, pads.map(|p| p.name.clone()).collect())
    }

    /// The walk over the copper of a kind on the layers that are shown.
    fn walk<'a>(&'a self, board: &'a SceneSnapshot, kind: Copper, from: Point2) -> Walk<'a, C> {
        let ahead = match kind {
            Copper::Pad => self.pad_pieces(board, from, |_| true),
            Copper::Track => self.line_pieces(board, from, false),
            Copper::Net => {
                let mut nets = self.line_pieces(board, from, true);
                if !self.takes_copper_only() {
                    let index = NetIndex::new(&board.nets);
                    let net_of = |id: PickId| board.pick(id).and_then(|p| index.of_pick(p));
                    let mut bare: BTreeMap<usize, Piece> = BTreeMap::new();
                    let drawn: BTreeSet<Option<usize>> = nets.iter().map(|p| net_of(p.pick)).collect();
                    for pad in self.pad_pieces(board, from, |net| !drawn.contains(&Some(net))) {
                        if let Some(net) = net_of(pad.pick)
                            && bare.get(&net).is_none_or(|p| pad.away < p.away)
                        {
                            bare.insert(net, pad);
                        }
                    }
                    nets.extend(bare.into_values());
                }
                nets
            }
        };
        Walk {
            client: self,
            board,
            from,
            ahead: ahead.into_iter().map(|p| p.queued(board)).collect(),
            passed: Vec::new(),
        }
    }
    /// The pads on nets that `wanted` takes, by their middle.
    fn pad_pieces(&self, board: &SceneSnapshot, from: Point2, wanted: impl Fn(usize) -> bool) -> Vec<Piece> {
        let index = NetIndex::new(&board.nets);
        let mut boxes: BTreeMap<PickId, (Point2, Point2)> = BTreeMap::new();
        let layers = board.layers.iter();
        let front = crate::look::copper_layer(board, self.layout.layer);
        let takes = self.view.shown(&ViewKey::Board, front);
        let shown = layers.filter(|l| l.info.role == LayerRole::Copper && !takes.hides(l));
        for item in shown.flat_map(|l| &l.groups).flat_map(|g| g.items.iter()) {
            let pad = item.pick.filter(|id| {
                let pick = board.pick(*id).filter(|p| p.kind == PickKind::Pad);
                pick.and_then(|p| index.of_pick(p)).is_some_and(&wanted)
            });
            let Some(id) = pad else { continue };
            let mut include = |p: Point2| {
                let (min, max) = boxes.entry(id).or_insert((p, p));
                (min.x, min.y) = (min.x.min(p.x), min.y.min(p.y));
                (max.x, max.y) = (max.x.max(p.x), max.y.max(p.y));
            };
            match &item.shape {
                Shape::Polyline(l) => l.points.iter().copied().for_each(&mut include),
                Shape::Polygon(p) => p.outer.iter().copied().for_each(&mut include),
                Shape::Circle(c) => include(c.center),
                Shape::Arc(a) => include(a.center),
                Shape::Text(_) => {}
            }
        }
        let piece = |(pick, (min, max)): (PickId, (Point2, Point2))| {
            let at = middle(min, max);
            Piece {
                pick,
                away: dist2(from, at),
                places: vec![at],
            }
        };
        boxes.into_iter().map(piece).collect()
    }

    /// Lines, and with `whole` also vias, joined where they meet; `whole` makes one piece of all that is on a net.
    fn line_pieces(&self, board: &SceneSnapshot, from: Point2, whole: bool) -> Vec<Piece> {
        let layers = board.layers.iter();
        let front = crate::look::copper_layer(board, self.layout.layer);
        let takes = self.view.shown(&ViewKey::Board, front);
        let shown = layers.filter(|l| l.info.role == LayerRole::Copper && !takes.hides(l));
        let mut pieces: Vec<Piece> = Vec::new();
        let mut joined: Vec<usize> = Vec::new();
        let mut ends: BTreeMap<(PickId, Option<(Nm, Nm)>), usize> = BTreeMap::new();
        for item in shown.flat_map(|l| &l.groups).flat_map(|g| g.items.iter()) {
            let net = item
                .pick
                .filter(|id| board.pick(*id).is_some_and(|p| p.kind == PickKind::Net));
            let Some(pick) = net else { continue };
            let (mut places, meets) = match &item.shape {
                Shape::Polyline(line) => {
                    let segments = line.points.windows(2);
                    let mut places: Vec<Point2> = segments.map(|w| nearest_on(from, w[0], w[1])).collect();
                    places.extend(line.points.iter().copied());
                    places.extend(line.points.windows(2).map(|w| middle(w[0], w[1])));
                    let ends = [line.points.first(), line.points.last()];
                    (places, ends.into_iter().flatten().copied().collect())
                }
                Shape::Circle(via) if whole => (vec![via.center], vec![via.center]),
                _ => continue,
            };
            places.sort_by_key(|p| dist2(from, *p));
            let Some(away) = places.first().map(|p| dist2(from, *p)) else {
                continue;
            };
            let this = pieces.len();
            joined.push(this);
            pieces.push(Piece { pick, away, places });
            for end in meets {
                let key = (pick, (!whole).then_some((end.x, end.y)));
                let other = *ends.entry(key).or_insert(this);
                let (a, b) = (root(&joined, this), root(&joined, other));
                joined[a.max(b)] = a.min(b);
            }
        }
        let mut whole: BTreeMap<usize, Piece> = BTreeMap::new();
        for (i, piece) in pieces.into_iter().enumerate() {
            match whole.entry(root(&joined, i)) {
                Entry::Vacant(e) => {
                    e.insert(piece);
                }
                Entry::Occupied(mut e) => {
                    let all = e.get_mut();
                    all.away = all.away.min(piece.away);
                    all.places.extend(piece.places);
                }
            }
        }
        let mut pieces: Vec<Piece> = whole.into_values().collect();
        for piece in &mut pieces {
            piece.places.sort_by_key(|p| (dist2(from, *p), p.x, p.y));
            piece.places.dedup();
        }
        pieces
    }

    /// Whether the tool in hand changes copper that is there, so that a net without any is no place to go.
    fn takes_copper_only(&self) -> bool {
        route_tool(self.view.tool).is_some() && !matches!(self.view.tool, Tool::Route | Tool::MultiRoute)
    }
}

#[cfg(test)]
mod tests;
