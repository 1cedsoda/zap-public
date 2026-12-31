//! Puts an imported model where a footprint expects its part: the origin in the middle, the board at `z = 0`,
//! the body on `+z`. Files keep to no convention, so a model may point anywhere.
//!
//! - [`by_seating_plane`] needs the direction that is up and finds the plane the part rests on ([`seat`]).
//! - [`by_pins`] needs the footprint and finds the direction, the turn and the position too, by laying the
//!   model's contacts and pins onto the pads.
//!
//! Both turn by multiples of 90° only, so the result is exact.

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm, Point2};

use crate::cad::{Model, Pose, bounds};
use crate::footprint::{Bounds, Pad, PadKind};

#[cfg(test)]
mod tests;

/// Faces this close in height are one plane.
const LEVEL: Nm = Nm(10_000);
/// How far contacts may be out of plane: the usual coplanarity limit of leads is 0.1 mm.
const COPLANAR: Nm = Nm(50_000);
/// The farthest contacts reach below the housing. What reaches farther goes through the board.
const STANDOFF: Nm = Nm(600_000);
/// More pieces than this at one plane are no contacts; the largest are looked at.
const MAX_PIECES: usize = 2048;

/// The direction of the model's coordinates that points away from the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Up {
    PosZ,
    PosY,
    PosX,
    NegZ,
    NegY,
    NegX,
}

impl Up {
    /// In the order ties are decided: files are mostly drawn with `+z` or `+y` up.
    pub const ALL: [Up; 6] = [Up::PosZ, Up::PosY, Up::PosX, Up::NegZ, Up::NegY, Up::NegX];

    /// `+z` as in [`Up::name`]; the sign may be left out.
    pub fn parse(text: &str) -> Option<Up> {
        Up::ALL
            .into_iter()
            .find(|up| up.name() == text || up.name().strip_prefix('+') == Some(text))
    }

    pub fn name(self) -> &'static str {
        match self {
            Up::PosZ => "+z",
            Up::PosY => "+y",
            Up::PosX => "+x",
            Up::NegZ => "-z",
            Up::NegY => "-y",
            Up::NegX => "-x",
        }
    }

    /// The rotation that turns this direction to `+z`, then `turns` quarter turns counterclockwise.
    fn pose(self, turns: u8) -> Pose {
        let quarter = |n: i64| Angle(n * 90_000_000);
        let (x, y) = match self {
            Up::PosZ => (0, 0),
            Up::PosY => (1, 0),
            Up::PosX => (0, 3),
            Up::NegZ => (2, 0),
            Up::NegY => (3, 0),
            Up::NegX => (0, 1),
        };
        Pose {
            at: [Nm::ZERO; 3],
            rot: [quarter(x), quarter(y), quarter(i64::from(turns % 4))],
        }
    }
}

/// The plane a part rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    /// Its height along the up direction, in the model's coordinates.
    pub height: Nm,
    pub rule: SeatRule,
}

/// What a part rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatRule {
    /// Leads or terminals a little below the housing (a surface-mounted part).
    Contacts,
    /// The underside of the housing; what is below goes through the board, if anything.
    Housing,
    /// The lowest point: there is no flat underside (solder balls, round leads).
    Lowest,
}

/// A model turned and moved onto its seating plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aligned {
    pub pose: Pose,
    pub up: Up,
    pub seat: Seat,
}

/// The model with `up` turned to `+z`.
struct Upright {
    /// The faces that look down: height, area in µm², box.
    down: Vec<(Nm, i64, Bounds)>,
    min: [Nm; 3],
    max: [Nm; 3],
}

impl Upright {
    fn new(model: &Model, up: Up) -> Option<Upright> {
        let pose = up.pose(0);
        let (min, max) = bounds(model.vertices().map(|p| pose.apply(p)))?;
        let mut down: Vec<(Nm, i64, Bounds)> = model
            .planes
            .iter()
            // Within a degree of straight down.
            .filter(|f| pose.apply(f.normal.map(Nm))[2].0 < -999_800_000)
            .filter_map(|f| {
                let (lo, hi) = bounds([f.min, f.max].into_iter().map(|p| pose.apply(p)))?;
                Some((lo[2], f.area, plan(lo, hi)))
            })
            .collect();
        down.sort_by_key(|(z, area, b)| (*z, *area, *b));
        Some(Upright { down, min, max })
    }

    /// The heights at which faces look down, from below, with their area together.
    fn levels(&self) -> Vec<(Nm, i64)> {
        let mut levels: Vec<(Nm, i64)> = Vec::new();
        for (z, area, _) in &self.down {
            match levels.last_mut() {
                Some((level, sum)) if z.0 - level.0 <= LEVEL.0 => *sum = sum.saturating_add(*area),
                _ => levels.push((*z, *area)),
            }
        }
        levels
    }

    fn seat(&self) -> Seat {
        let side = |k: usize| i128::from(self.max[k].0 - self.min[k].0);
        // The area of the box seen from above, in µm² like the faces.
        let plan = side(0) * side(1) / 1_000_000;
        let levels = self.levels();
        let covers = |area: i64, percent: i128| i128::from(area) * 100 >= plan * percent;
        let lowest = Seat {
            height: self.min[2],
            rule: SeatRule::Lowest,
        };
        let Some((housing, _)) = levels.iter().find(|(_, area)| covers(*area, 10)) else {
            return lowest;
        };
        let near = |z: Nm| housing.0 - z.0 <= STANDOFF.0;
        // Below one percent it is the end of a peg or a tab, not a row of contacts.
        if let Some((z, _)) = levels
            .iter()
            .find(|(z, area)| z < housing && near(*z) && covers(*area, 1))
        {
            return Seat {
                height: *z,
                rule: SeatRule::Contacts,
            };
        }
        if near(self.min[2]) && housing.0 - self.min[2].0 > LEVEL.0 {
            return lowest;
        }
        Seat {
            height: *housing,
            rule: SeatRule::Housing,
        }
    }

    /// The contacts in the seating plane, as separate boxes.
    fn contacts(&self, seat: Seat) -> Vec<Bounds> {
        let mut faces: Vec<(i64, Bounds)> = self
            .down
            .iter()
            .filter(|(z, ..)| (z.0 - seat.height.0).abs() <= COPLANAR.0)
            .map(|(_, area, b)| (*area, *b))
            .collect();
        faces.sort_by_key(|(area, b)| (std::cmp::Reverse(*area), *b));
        faces.truncate(MAX_PIECES);
        join(faces.into_iter().map(|(_, b)| b).collect())
    }
}

fn plan(lo: [Nm; 3], hi: [Nm; 3]) -> Bounds {
    Bounds {
        min: Point2::new(lo[0], lo[1]),
        max: Point2::new(hi[0], hi[1]),
    }
}

/// The boxes with those that touch joined into one, sorted.
fn join(mut boxes: Vec<Bounds>) -> Vec<Bounds> {
    loop {
        let mut out: Vec<Bounds> = Vec::with_capacity(boxes.len());
        let before = boxes.len();
        for b in boxes {
            match out.iter_mut().find(|o| o.grow(LEVEL).overlaps(&b)) {
                Some(o) => *o = o.union(b),
                None => out.push(b),
            }
        }
        // A grown box may touch one it did not touch before.
        if out.len() == before {
            out.sort_unstable();
            return out;
        }
        boxes = out;
    }
}

/// What reaches through the board: the pieces of the model more than [`STANDOFF`] below the seat.
fn pins(model: &Model, up: Up, seat: Seat) -> Vec<Bounds> {
    let pose = up.pose(0);
    let limit = Nm(seat.height.0 - STANDOFF.0);
    let mut boxes = Vec::new();
    for part in &model.parts {
        let points: Vec<[Nm; 3]> = part.positions.iter().map(|p| pose.apply(*p)).collect();
        // Union-find over the vertices below the limit, joined by the triangles they share.
        let mut parent: Vec<usize> = (0..points.len()).collect();
        for t in part.indices.as_chunks::<3>().0 {
            let mut below = t
                .iter()
                .map(|i| *i as usize)
                .filter(|i| points.get(*i).is_some_and(|p| p[2] < limit));
            let Some(first) = below.next() else { continue };
            for other in below {
                let (a, b) = (root(&mut parent, first), root(&mut parent, other));
                parent[a.max(b)] = a.min(b);
            }
        }
        let mut pieces: BTreeMap<usize, Bounds> = BTreeMap::new();
        for (i, p) in points.iter().enumerate().filter(|(_, p)| p[2] < limit) {
            let at = plan(*p, *p);
            let r = root(&mut parent, i);
            pieces.entry(r).and_modify(|b| *b = b.union(at)).or_insert(at);
        }
        boxes.extend(pieces.into_values());
    }
    boxes.sort_by_key(|b| (std::cmp::Reverse(b.width().0.max(b.height().0)), *b));
    boxes.truncate(MAX_PIECES);
    join(boxes)
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// The plane the part rests on when `up` points away from the board; `None` for a model without a vertex.
///
/// The housing's underside is the lowest plane that covers a tenth of the part seen from above. Contacts up to
/// 0.6 mm below it carry the part; what reaches lower are pins, tabs and pegs that go through the board.
pub fn seat(model: &Model, up: Up) -> Option<Seat> {
    Some(Upright::new(model, up)?.seat())
}

/// Turns `up` to `+z`, moves the seating plane to `z = 0` and the middle of the part to the origin.
pub fn by_seating_plane(model: &Model, up: Up) -> Option<Aligned> {
    let upright = Upright::new(model, up)?;
    let seat = upright.seat();
    let middle = plan(upright.min, upright.max).center();
    let mut pose = up.pose(0);
    pose.at = [Nm(-middle.x.0), Nm(-middle.y.0), Nm(-seat.height.0)];
    Some(Aligned { pose, up, seat })
}

/// A model laid onto the pads of a footprint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fit {
    pub aligned: Aligned,
    /// The pads with a contact or pin on them, of [`Fit::pads`].
    pub matched: usize,
    /// The pads that expect one: surface pads on the near side and plated holes.
    pub pads: usize,
    /// Pins on no pad, and contacts on no pad where the footprint has surface pads.
    pub extra: usize,
    /// The other poses that fit as well: a part with symmetric pins does not show where pin 1 is.
    pub alternatives: Vec<Pose>,
}

/// How well a pose fits, better ones first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Score {
    missing: usize,
    extra: usize,
    /// How far the part reaches below the board, in steps of 0.1 mm: a header fits both ways round, and its
    /// short ends go into the board.
    below: i64,
    /// The mean square distance between pads and what is on them, in steps of (50 µm)².
    distance: i64,
}

/// Finds the direction, quarter turn and position that put the most contacts and pins of the model on `pads`;
/// `None` when no pad gets one.
pub fn by_pins(model: &Model, pads: &[Pad]) -> Option<Fit> {
    let targets: Vec<Target> = pads.iter().filter_map(Target::of).collect();
    let expected = targets.iter().filter(|t| t.counts).count();
    // The underside of a through-hole part touches the board without being a contact.
    let surface = targets.iter().any(|t| !t.through);
    let mut found: Vec<(Score, Aligned)> = Vec::new();
    for up in Up::ALL {
        let upright = Upright::new(model, up)?;
        let seat = upright.seat();
        let pieces: Vec<Piece> = [
            (
                false,
                if surface {
                    upright.contacts(seat)
                } else {
                    Vec::new()
                },
            ),
            (true, pins(model, up, seat)),
        ]
        .into_iter()
        .flat_map(|(through, boxes)| boxes.into_iter().map(move |at| Piece { through, at }))
        .collect();
        for turns in 0..4 {
            let mut pose = up.pose(turns);
            let turn = Pose {
                rot: [Angle::ZERO, Angle::ZERO, pose.rot[2]],
                ..Pose::default()
            };
            let centers: Vec<(bool, Point2)> = pieces
                .iter()
                .map(|p| {
                    let c = p.at.center();
                    let [x, y, _] = turn.apply([c.x, c.y, Nm::ZERO]);
                    (p.through, Point2::new(x, y))
                })
                .collect();
            let Some((fit, x, y)) = lay(&centers, &targets) else {
                continue;
            };
            pose.at = [x, y, Nm(-seat.height.0)];
            let score = Score {
                missing: expected - fit.matched,
                extra: fit.extra,
                below: (seat.height.0 - upright.min[2].0) / 100_000,
                distance: fit.distance / 2500,
            };
            found.push((score, Aligned { pose, up, seat }));
        }
    }
    // Stable: equal scores keep the order of `Up::ALL` and the smaller turn.
    found.sort_by_key(|(score, _)| *score);
    let (best, aligned) = *found.first()?;
    Some(Fit {
        aligned,
        matched: expected - best.missing,
        pads: expected,
        extra: best.extra,
        alternatives: found
            .iter()
            .skip(1)
            .take_while(|(score, _)| *score == best)
            .map(|(_, a)| a.pose)
            .collect(),
    })
}

/// Something of the model that meets the board.
struct Piece {
    through: bool,
    at: Bounds,
}

/// A pad as a place for a piece.
struct Target {
    at: Bounds,
    through: bool,
    /// A locating hole takes a peg but does not ask for one.
    counts: bool,
}

impl Target {
    fn of(pad: &Pad) -> Option<Target> {
        let (through, counts) = match pad.kind {
            PadKind::Smd => (false, true),
            PadKind::Plated(_) => (true, true),
            PadKind::Hole(_) => (true, false),
            PadKind::SmdFar => return None,
        };
        Some(Target {
            at: pad.bounds(),
            through,
            counts,
        })
    }
}

struct Laid {
    matched: usize,
    extra: usize,
    /// The mean square distance of matched pads to their piece, in µm²: squares prefer leads that are all a little
    /// off their pads to a row in the middle and the other row at the edge.
    distance: i64,
    /// The mean way from the pieces to their pads.
    rest: (i64, i64),
}

/// The best move of `pieces` onto `targets`.
fn lay(pieces: &[(bool, Point2)], targets: &[Target]) -> Option<(Laid, Nm, Nm)> {
    let mut anchors: Vec<&Target> = targets.iter().filter(|t| t.counts).collect();
    // The outermost pads: one of them is taken unless the model lacks a pin at both ends.
    anchors.sort_by_key(|t| (t.at.min.x.0 + t.at.min.y.0, t.at));
    let ends = [anchors.first().copied()?, anchors.last().copied()?];
    let mut best: Option<(Laid, Nm, Nm)> = None;
    let mut consider = |x: Nm, y: Nm| {
        let laid = measure(pieces, targets, x, y);
        let better = best.as_ref().is_none_or(|(b, ..)| {
            (std::cmp::Reverse(laid.matched), laid.extra, laid.distance)
                < (std::cmp::Reverse(b.matched), b.extra, b.distance)
        });
        let rest = laid.rest;
        if better && laid.matched > 0 {
            best = Some((laid, x, y));
        }
        rest
    };
    for end in ends {
        let to = end.at.center();
        for (_, from) in pieces.iter().filter(|(through, _)| *through == end.through) {
            let (x, y) = (Nm(to.x.0 - from.x.0), Nm(to.y.0 - from.y.0));
            // One piece in the middle of its pad, then all of them on the average.
            let (dx, dy) = consider(x, y);
            consider(Nm(x.0 + dx), Nm(y.0 + dy));
        }
    }
    best
}

fn measure(pieces: &[(bool, Point2)], targets: &[Target], x: Nm, y: Nm) -> Laid {
    let mut used = vec![false; pieces.len()];
    let (mut matched, mut distance, mut rest) = (0_usize, 0_i64, (0_i64, 0_i64));
    for target in targets {
        let middle = target.at.center();
        let mut nearest: Option<(i64, i64, i64)> = None;
        for (used, (through, p)) in used.iter_mut().zip(pieces) {
            let (px, py) = (p.x.0 + x.0, p.y.0 + y.0);
            let inside = *through == target.through
                && (target.at.min.x.0..=target.at.max.x.0).contains(&px)
                && (target.at.min.y.0..=target.at.max.y.0).contains(&py);
            if !inside {
                continue;
            }
            *used = true;
            let (dx, dy) = (middle.x.0 - px, middle.y.0 - py);
            let d = (dx / 1000) * (dx / 1000) + (dy / 1000) * (dy / 1000);
            if nearest.is_none_or(|(n, ..)| d < n) {
                nearest = Some((d, dx, dy));
            }
        }
        if let Some((d, dx, dy)) = nearest.filter(|_| target.counts) {
            matched += 1;
            distance += d;
            rest = (rest.0 + dx, rest.1 + dy);
        }
    }
    let n = i64::try_from(matched.max(1)).unwrap_or(i64::MAX);
    Laid {
        matched,
        extra: used.iter().filter(|u| !**u).count(),
        distance: distance / n,
        rest: (rest.0 / n, rest.1 / n),
    }
}
