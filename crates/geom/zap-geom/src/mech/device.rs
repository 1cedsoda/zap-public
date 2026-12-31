//! Several boards in one device (spec section 14.4): where each stands follows from the `place`s of the mechanics and from
//! the connectors that are mated, and cables run between the plugs.
//!
//! A connector says where it meets its other half with a frame of its own: the origin in the middle of the face, z towards
//! the other half, x from contact 1 to the last one. In a mate the two frames share the origin and x, and look at each other.

use std::collections::{BTreeMap, VecDeque};

use zap_base::diag::Span;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, Point2, math};
use zap_model::Path;

use super::{StatedBody, add};
use crate::cad::Pose;
use crate::footprint::{Body3d, Material, Solid};
use crate::mech::Models;
use crate::value::GeomError;

#[cfg(test)]
mod tests;

/// Mates that disagree by no more are the play of real connectors.
pub const PLAY: Nm = Nm(100_000);
/// The same for the angle between them.
pub const PLAY_TURN: Angle = Angle(500_000);
/// Between two groups of boards that nothing relates.
const APART: Nm = Nm(10_000_000);
/// The straight pieces a cable is drawn with.
const PIECES: usize = 32;

/// From the frame of one half into that of the other.
const FACING: Pose = Pose {
    at: [Nm::ZERO; 3],
    rot: [Angle(180_000_000), Angle::ZERO, Angle::ZERO],
};

/// A plug in its socket, both by the paths of their components.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mate {
    pub path: Path,
    pub plug: Path,
    pub socket: Path,
    pub span: Span,
}

/// A cable between two connectors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cable {
    pub path: Path,
    pub ends: [Path; 2],
    /// The shortest and the longest it may be; `None` where the design leaves it open.
    pub length: Option<(Nm, Nm)>,
    pub diameter: Nm,
    pub span: Span,
}

/// The bodies of an instance on none of the boards, in its own frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beside {
    pub path: Path,
    pub bodies: Vec<StatedBody>,
}

/// What a device says about how its boards stand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// In the order of the statements.
    pub boards: Vec<Path>,
    /// Each stated pose of a child, in the frame of the module around it.
    pub mounts: BTreeMap<Path, Pose>,
    /// Where each connector meets its other half, in the frame of the part.
    pub faces: BTreeMap<Path, Pose>,
    pub mates: Vec<Mate>,
    pub cables: Vec<Cable>,
    pub beside: Vec<Beside>,
    /// The mates and cables whose connectors are not known, and why.
    pub unclear: Vec<(Path, Span, String)>,
}

/// Where a board or a loose connector stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    /// In the frame of the device; in that of the first of its group where nothing relates the group to the device.
    pub pose: Pose,
    /// 0 for what stands in the frame of the device.
    pub group: usize,
}

/// Two halves that cannot both be where the design has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misfit {
    /// Position in [`Device::mates`].
    pub mate: usize,
    pub gap: Nm,
    pub turn: Angle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assembled {
    pub standing: BTreeMap<Path, Standing>,
    pub misfits: Vec<Misfit>,
    /// The mates, by position, of which a connector has no mating face or no place on its board.
    pub faceless: Vec<(usize, Path)>,
}

/// Answers where a part sits on a board, seen from the board.
pub type OnBoard<'a> = &'a dyn Fn(&Path, &Path) -> Option<Pose>;

impl Device {
    /// The board a path is on, by the longest name.
    pub fn board_of(&self, path: &Path) -> Option<&Path> {
        let around = self.boards.iter().filter(|b| path.starts_with(b));
        around.max_by_key(|b| b.segments().len())
    }

    /// The pose of an instance that `place`s alone put somewhere, in the frame of the device.
    pub fn frame(&self, path: &Path) -> Pose {
        let mut here = Some(path.clone());
        let mut pose = Pose::default();
        while let Some(at) = here {
            if let Some(mount) = self.mounts.get(&at) {
                pose = pose.then(mount);
            }
            here = at.parent();
        }
        pose
    }

    /// Whether a mate decides where a connector beside the boards stands: nothing else does.
    pub fn is_loose(&self, part: &Path) -> bool {
        self.board_of(part).is_none() && !self.mounts.contains_key(part)
    }

    /// The thing that moves as one with a part: its board, or the part itself.
    fn unit(&self, part: &Path) -> Path {
        self.board_of(part).unwrap_or(part).clone()
    }

    /// Puts everything where the `place`s and the mates have it. The first board stands in the frame of the device where
    /// no `place` is about any of them.
    pub fn assemble(&self, on_board: OnBoard<'_>) -> Assembled {
        let mut out = Assembled::default();
        // Of each mate: the moving things and the face of each half in the frame of its own.
        let mut joints: Vec<(usize, [(Path, Pose); 2])> = Vec::new();
        for (index, mate) in self.mates.iter().enumerate() {
            let half = |part: &Path| {
                let face = self.faces.get(part)?;
                let unit = self.unit(part);
                let within = match self.board_of(part) {
                    Some(board) => on_board(board, &part.below(board)?)?,
                    None => Pose::default(),
                };
                Some((unit, face.then(&within)))
            };
            match (half(&mate.plug), half(&mate.socket)) {
                (Some(a), Some(b)) => joints.push((index, [a, b])),
                (None, _) => out.faceless.push((index, mate.plug.clone())),
                (_, None) => out.faceless.push((index, mate.socket.clone())),
            }
        }

        let connectors = joints
            .iter()
            .flat_map(|(_, halves)| halves.iter().map(|(unit, _)| unit));
        let mut units: Vec<Path> = self.boards.clone();
        for unit in connectors {
            if !units.contains(unit) {
                units.push(unit.clone());
            }
        }
        let is_stated = |unit: &Path| match self.boards.contains(unit) {
            true => self.mounts.contains_key(unit),
            false => !self.is_loose(unit),
        };
        let mut open: VecDeque<Path> = VecDeque::new();
        for unit in units.iter().filter(|u| is_stated(u)) {
            let pose = self.frame(unit);
            out.standing.insert(unit.clone(), Standing { pose, group: 0 });
            open.push_back(unit.clone());
        }
        let mut group = 0;
        let mut rest = units.iter();
        loop {
            while let Some(from) = open.pop_front() {
                let Some(standing) = out.standing.get(&from).copied() else {
                    continue;
                };
                for (_, [a, b]) in &joints {
                    for ((unit, face), (other, other_face)) in [(a, b), (b, a)] {
                        if *unit != from || out.standing.contains_key(other) {
                            continue;
                        }
                        let there = FACING.then(&face.then(&standing.pose));
                        let pose = other_face.inverse().then(&there);
                        out.standing.insert(other.clone(), Standing { pose, ..standing });
                        open.push_back(other.clone());
                    }
                }
            }
            let Some(next) = rest.find(|u| !out.standing.contains_key(*u)) else {
                break;
            };
            // Without any stated place the first board gives the frame.
            if !out.standing.is_empty() {
                group += 1;
            }
            let pose = match group {
                0 => self.frame(next),
                _ => Pose::default(),
            };
            out.standing.insert(next.clone(), Standing { pose, group });
            open.push_back(next.clone());
        }

        for (mate, [a, b]) in &joints {
            let at = |(unit, face): &(Path, Pose)| Some(face.then(&out.standing.get(unit)?.pose));
            let (Some(plug), Some(socket)) = (at(a), at(b)) else {
                continue;
            };
            let (gap, turn) = between(&plug, &FACING.then(&socket));
            if gap > PLAY || turn > PLAY_TURN {
                out.misfits.push(Misfit {
                    mate: *mate,
                    gap,
                    turn,
                });
            }
        }
        out
    }
}

/// How far two poses are from each other, and by how much one is turned against the other.
fn between(a: &Pose, b: &Pose) -> (Nm, Angle) {
    let d = [0, 1, 2].map(|k| (a.at[k].0 - b.at[k].0) as f64);
    let gap = length(d);
    let (m, n) = (a.matrix(), b.matrix());
    let trace: f64 = (0..3)
        .flat_map(|r| (0..3).map(move |c| (r, c)))
        .map(|(r, c)| m[r][c] * n[r][c])
        .sum();
    let cos = ((trace - 1.0) / 2.0).clamp(-1.0, 1.0);
    let turn = math::atan2(math::sqrt((1.0 - cos * cos).max(0.0)), cos);
    (
        Nm(round_f64_to_i64(gap).unwrap_or(i64::MAX)),
        Angle::from_radians_f64(turn).unwrap_or(Angle::ZERO),
    )
}

/// The bodies of `beside` in its own frame.
pub fn body_of(beside: &Beside, models: &Models) -> Result<Body3d, GeomError> {
    let mut body = Body3d::default();
    for stated in &beside.bodies {
        add(&mut body, &stated.solid, stated.material, &stated.pose, models)?;
    }
    Ok(body)
}

/// Where to move the groups that nothing relates to the device: each beside the one before it, along x. `extents` has the
/// least and the greatest x of each group, the device first.
pub fn beside_each_other(extents: &[Option<(Nm, Nm)>]) -> Vec<Nm> {
    let mut end: Option<Nm> = None;
    let shift = |extent: &Option<(Nm, Nm)>| {
        let Some((low, high)) = *extent else {
            return Nm::ZERO;
        };
        let by = end.map_or(Nm::ZERO, |end| {
            Nm(end.0.saturating_add(APART.0).saturating_sub(low.0))
        });
        end = Some(Nm(high.0.saturating_add(by.0)));
        by
    };
    extents.iter().map(shift).collect()
}

type V = [f64; 3];

fn length(v: V) -> f64 {
    math::sqrt(v.iter().map(|c| c * c).sum())
}

fn along(a: V, d: V, t: f64) -> V {
    [0, 1, 2].map(|k| a[k] + d[k] * t)
}

fn sub(a: V, b: V) -> V {
    [0, 1, 2].map(|k| a[k] - b[k])
}

/// Where a cable leaves a connector and in which direction: the back of its body, away from the other half. `face` is the
/// mating frame and `pose` the place of the part.
pub fn exit(body: &Body3d, face: &Pose, pose: &Pose) -> (V, V) {
    let to_face = face.inverse();
    let back = body.bounds().map_or(Nm::ZERO, |(lo, hi)| {
        let corners = (0..8usize).map(|i| {
            let side = |k: usize| if i >> k & 1 == 0 { lo[k] } else { hi[k] };
            to_face.apply([side(0), side(1), side(2)])[2]
        });
        corners.min().unwrap_or(Nm::ZERO)
    });
    let face = face.then(pose);
    let m = face.matrix();
    let out = [0, 1, 2].map(|k| -m[k][2]);
    (face.apply([Nm::ZERO, Nm::ZERO, back]).map(|v| v.0 as f64), out)
}

/// The shortest way between two ends.
pub fn reach(a: &(V, V), b: &(V, V)) -> Nm {
    Nm(round_f64_to_i64(length(sub(b.0, a.0))).unwrap_or(i64::MAX))
}

/// A cable from `a` to `b` that is about `long`, as cylinders in the frame of the device: one curve that bulges by what
/// the cable is longer than the way. It is a picture: nobody computes how a real one lies.
pub fn hang(a: &(V, V), b: &(V, V), long: Nm, diameter: Nm) -> Body3d {
    let way = length(sub(b.0, a.0)).max(1.0);
    // What is left over goes up, where a device is open, or aside where the cable goes up itself.
    let is_upright = a.1[2].abs() > 0.9 && b.1[2].abs() > 0.9;
    let over = if is_upright {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let course = |pull: f64| {
        let end = |of: &(V, V)| along(along(of.0, of.1, way / 3.0 + pull / 4.0), over, pull);
        let (p, q) = (end(a), end(b));
        let at = |i: usize| {
            let t = i as f64 / PIECES as f64;
            let s = 1.0 - t;
            let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            [0, 1, 2]
                .map(|k| a.0[k] * weights[0] + p[k] * weights[1] + q[k] * weights[2] + b.0[k] * weights[3])
        };
        (0..=PIECES).map(at).collect::<Vec<V>>()
    };
    let size = |points: &[V]| points.windows(2).map(|w| length(sub(w[1], w[0]))).sum::<f64>();
    // The further it bulges, the longer the curve.
    let (mut low, mut high) = (0.0, 2.0 * long.0 as f64);
    for _ in 0..40 {
        let middle = (low + high) / 2.0;
        match size(&course(middle)) < long.0 as f64 {
            true => low = middle,
            false => high = middle,
        }
    }
    let mut body = Body3d::default();
    let rounded = |v: f64| Nm(round_f64_to_i64(v).unwrap_or(0));
    for w in course(low).windows(2) {
        let d = sub(w[1], w[0]);
        let size = length(d);
        if size < 1.0 {
            continue;
        }
        let z = d.map(|c| c / size);
        // Any axis that is not along z.
        let other = if z[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let x = unit(cross(other, z));
        let y = cross(z, x);
        let turn = [0, 1, 2].map(|k| [x[k], y[k], z[k]]);
        body.push(
            Material::Plastic,
            Solid::Cylinder {
                center: Point2::ORIGIN,
                radius: Nm(diameter.0 / 2),
                from: Nm::ZERO,
                to: rounded(size),
                pose: Pose::of(&turn, w[0].map(rounded)),
            },
        );
    }
    body
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(v: V) -> V {
    let size = length(v);
    v.map(|c| c / size)
}
