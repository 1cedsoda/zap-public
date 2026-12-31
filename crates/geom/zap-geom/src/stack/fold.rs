//! Folding a flat board along its bends. The bent strips cut the board into flat parts ([`Facet`]); going out
//! from the first region, each part's frame is that of the part before it, turned by the bend between them.
//!
//! The strip of a bend is as long as its neutral fibre, taken in the middle of the flexible part's
//! thickness, and keeps that length in every state, so a state between flat and bent has a larger radius.

use std::collections::{BTreeMap, VecDeque};

use crate::cad::Pose;
use crate::poly::{PolyError, Rect, Shape};
use zap_base::diag::Diagnostic;
use zap_base::num::{Angle, Nm, Point2, math};

use super::check::error;
use super::region::{BendStrip, radians, round};
use super::{BoardStack, TOLERANCE, codes};

/// A point in space: `x`, `y` as on the flat board, `z` above the bottom face of the first region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point3 {
    pub x: Nm,
    pub y: Nm,
    pub z: Nm,
}

/// A rigid motion of the flat board's space, for solvers and drawing (floats, in nanometres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The images of the three axes, as rows of the matrix.
    pub rotation: [[f64; 3]; 3],
    pub translation: [f64; 3],
}

impl Frame {
    pub const IDENTITY: Frame = Frame {
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [0.0; 3],
    };

    /// Where a point goes, in nanometres.
    pub fn apply(&self, p: [f64; 3]) -> [f64; 3] {
        let turned = turn(&self.rotation, p);
        [0, 1, 2].map(|i| turned[i] + self.translation[i])
    }

    /// Where a point of the flat board goes; rounded to a nanometre.
    pub fn point(&self, p: Point2, z: Nm) -> Point3 {
        point3(self.apply([p.x.0 as f64, p.y.0 as f64, z.0 as f64]))
    }

    /// As a pose; its angles are rounded to microdegrees.
    pub fn pose(&self) -> Pose {
        Pose::of(&self.rotation, self.translation.map(round))
    }
    /// First `inner`, then this.
    fn after(&self, inner: &Frame) -> Frame {
        let column = |j: usize| turn(&self.rotation, [0, 1, 2].map(|i| inner.rotation[i][j]));
        let columns = [column(0), column(1), column(2)];
        Frame {
            rotation: [0, 1, 2].map(|i| [0, 1, 2].map(|j| columns[j][i])),
            translation: self.apply(inner.translation),
        }
    }
}

fn turn(m: &[[f64; 3]; 3], p: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2])
}

fn point3(p: [f64; 3]) -> Point3 {
    Point3 {
        x: round(p[0]),
        y: round(p[1]),
        z: round(p[2]),
    }
}

/// How far the bends are closed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FoldState {
    Flat,
    /// Every bend at its angle.
    #[default]
    Bent,
    /// The angles of some bends by name; the others are at theirs.
    At(BTreeMap<String, Angle>),
}

impl FoldState {
    fn angle(&self, bend: &super::Bend) -> Angle {
        match self {
            FoldState::Flat => Angle::ZERO,
            FoldState::Bent => bend.angle,
            FoldState::At(angles) => angles.get(&bend.name).copied().unwrap_or(bend.angle),
        }
    }
}

/// A part of the board that stays flat.
#[derive(Clone, Debug, PartialEq)]
pub struct Facet {
    pub area: Shape,
    pub frame: Frame,
}

/// One connected piece of a bent strip.
#[derive(Clone, Debug)]
pub struct Curl {
    /// On the flat board.
    pub area: Shape,
    /// The frame of the part it starts from.
    pub frame: Frame,
    pub arc: BendArc,
}

/// A board in one fold state.
#[derive(Clone, Debug)]
pub struct Folded {
    /// The first is the root.
    pub facets: Vec<Facet>,
    pub curls: Vec<Curl>,
    /// Bends that do not cross the board or close a loop; they are left flat.
    pub faults: Vec<Diagnostic>,
}

impl Folded {
    /// Where the point `p` of the flat board at height `z` above the bottom face of the first region goes;
    /// `None` outside the board.
    pub fn point(&self, p: Point2, z: Nm) -> Option<Point3> {
        if let Some(f) = self.facets.iter().find(|f| f.area.contains(p)) {
            return Some(f.frame.point(p, z));
        }
        let curl = self.curls.iter().find(|c| c.area.contains(p))?;
        let flat = [p.x.0 as f64, p.y.0 as f64, z.0 as f64];
        Some(point3(
            curl.frame.apply(curl.arc.at(curl.arc.travel(flat)).apply(flat)),
        ))
    }

    /// The board cut into its flat parts and into strips of its bends, each turned by at most `step`.
    pub fn pieces(&self, step: Angle) -> Vec<Piece> {
        let flat = self.facets.iter().map(|f| Piece {
            area: f.area.clone(),
            motion: Motion::Rigid(f.frame),
        });
        let bent = self.curls.iter().flat_map(|curl| {
            let step = radians(step).max(1e-3);
            let count = (curl.arc.angle.abs() / step).ceil().clamp(1.0, 360.0) as usize;
            (0..count).filter_map(move |i| {
                let area = curl
                    .area
                    .intersection(&curl.arc.slice(i, count, curl.area.bbox()?)?);
                let motion = Motion::Curl {
                    frame: curl.frame,
                    arc: curl.arc,
                };
                (!area.is_empty()).then_some(Piece { area, motion })
            })
        });
        flat.chain(bent).collect()
    }
    /// The frame of what is placed at a point: that of the flat part, in a bend the one that touches it there; `None`
    /// outside the board.
    pub fn frame_at(&self, p: Point2) -> Option<Frame> {
        if let Some(facet) = self.facets.iter().find(|f| f.area.contains(p)) {
            return Some(facet.frame);
        }
        let curl = self.curls.iter().find(|c| c.area.contains(p))?;
        let into = curl.arc.travel([p.x.0 as f64, p.y.0 as f64, 0.0]);
        Some(curl.frame.after(&curl.arc.at(into)))
    }
}

/// A part of the folded board that moves as one: a flat part, or a strip of a bend so narrow that it may pass for one.
#[derive(Clone, Debug)]
pub struct Piece {
    /// On the flat board.
    pub area: Shape,
    motion: Motion,
}

#[derive(Clone, Copy, Debug)]
enum Motion {
    Rigid(Frame),
    /// Each point as far around the bend as it lies in the strip.
    Curl {
        frame: Frame,
        arc: BendArc,
    },
}

impl Piece {
    pub fn flat(area: Shape) -> Piece {
        let motion = Motion::Rigid(Frame::IDENTITY);
        Piece { area, motion }
    }

    /// The part of it in `area`.
    pub fn within(&self, area: &Shape) -> Piece {
        Piece {
            area: self.area.intersection(area),
            motion: self.motion,
        }
    }

    /// Where a point of the flat board goes, in nanometres.
    pub fn point(&self, flat: [f64; 3]) -> [f64; 3] {
        match &self.motion {
            Motion::Rigid(frame) => frame.apply(flat),
            Motion::Curl { frame, arc } => frame.apply(arc.at(arc.travel(flat)).apply(flat)),
        }
    }

    /// Where on the flat board a point of a flat part comes from; `None` for a strip of a bend.
    pub fn flattened(&self, p: [f64; 3]) -> Option<[f64; 3]> {
        let Motion::Rigid(Frame {
            rotation: m,
            translation: t,
        }) = &self.motion
        else {
            return None;
        };
        let from = [0, 1, 2].map(|i| p[i] - t[i]);
        Some([0, 1, 2].map(|j| m[0][j] * from[0] + m[1][j] * from[1] + m[2][j] * from[2]))
    }
    /// Equal for pieces that move alike.
    pub fn motion_key(&self) -> String {
        format!("{:?}", self.motion)
    }
}
/// A bend seen from the part it starts from, in nanometres and radians.
#[derive(Clone, Copy, Debug)]
pub struct BendArc {
    /// The middle of the strip's near edge.
    pub start: [f64; 2],
    /// Away from the near part, of length one.
    pub out: [f64; 2],
    /// Of the strip, which is that of the neutral fibre.
    pub length: f64,
    /// Signed, positive towards the top.
    pub angle: f64,
    /// The height of the neutral fibre.
    pub neutral: f64,
}

impl BendArc {
    fn new(strip: &BendStrip, outward: f64, angle: f64, neutral: f64) -> BendArc {
        let out = strip.across.map(|c| c * outward);
        BendArc {
            start: [0, 1].map(|i| strip.origin[i] - out[i] * strip.length / 2.0),
            out,
            length: strip.length,
            angle,
            neutral,
        }
    }

    /// The `i`-th of `count` equal slices of the strip, across all of `bounds`.
    fn slice(&self, i: usize, count: usize, bounds: Rect) -> Option<Shape> {
        let slack = 4.0 * TOLERANCE.0 as f64;
        let at = |i: usize| self.length * i as f64 / count as f64;
        let near = if i == 0 { -slack } else { at(i) };
        let far = if i + 1 == count {
            self.length + slack
        } else {
            at(i + 1)
        };
        let reach = [bounds.min, bounds.max].map(|p| {
            let (x, y) = (p.x.0 as f64 - self.start[0], p.y.0 as f64 - self.start[1]);
            x.abs() + y.abs()
        });
        let reach = reach[0].max(reach[1]);
        let corner = |s: f64, along: f64| {
            let [ox, oy] = self.out;
            Point2::new(
                round(self.start[0] + ox * s - oy * along),
                round(self.start[1] + oy * s + ox * along),
            )
        };
        Shape::polygon(&[
            corner(near, -reach),
            corner(far, -reach),
            corner(far, reach),
            corner(near, reach),
        ])
        .ok()
    }
    /// How far into the strip a flat point lies.
    fn travel(&self, p: [f64; 3]) -> f64 {
        ((p[0] - self.start[0]) * self.out[0] + (p[1] - self.start[1]) * self.out[1]).clamp(0.0, self.length)
    }

    /// The motion of the cross-section `s` into the strip; at its full length that of the far part.
    fn at(&self, s: f64) -> Frame {
        let turned = if self.length > 0.0 {
            self.angle * s / self.length
        } else {
            self.angle
        };
        let (sin, cos) = math::sin_cos(turned);
        // Along the arc of the neutral fibre. 1 - cos as a half angle, exact enough near flat.
        let (forward, up) = if turned.abs() > 1e-12 {
            let half = math::sin(turned / 2.0);
            (sin * s / turned, 2.0 * half * half * s / turned)
        } else {
            (s, 0.0)
        };
        let [ox, oy] = self.out;
        // `out` turns towards z by the angle; the axis across it stays.
        let rotation = [
            [1.0 + (cos - 1.0) * ox * ox, (cos - 1.0) * ox * oy, -sin * ox],
            [(cos - 1.0) * ox * oy, 1.0 + (cos - 1.0) * oy * oy, -sin * oy],
            [sin * ox, sin * oy, cos],
        ];
        let flat = [self.start[0] + ox * s, self.start[1] + oy * s, self.neutral];
        let moved = [
            self.start[0] + ox * forward,
            self.start[1] + oy * forward,
            self.neutral + up,
        ];
        let turned = turn(&rotation, flat);
        Frame {
            rotation,
            translation: [0, 1, 2].map(|i| moved[i] - turned[i]),
        }
    }
}

/// A piece of a strip and the flat parts on its two sides.
struct Joint {
    strip: usize,
    area: Shape,
    /// Below and above the line's left normal.
    sides: [Vec<usize>; 2],
}

impl BoardStack {
    /// The board folded into `state`. Bends without a flexible region are ignored here and reported by
    /// [`BoardStack::check`].
    pub fn fold(&self, state: &FoldState) -> Result<Folded, PolyError> {
        let strips: Vec<BendStrip> = (0..self.bends.len())
            .filter_map(|i| self.strip(i).transpose())
            .collect::<Result<_, _>>()?;
        let board = Shape::union_all(self.regions.iter().map(|r| &r.area));
        let bent = Shape::union_all(strips.iter().map(|s| &s.shape));
        let mut parts: Vec<Shape> = board
            .difference(&bent)
            .polygons()
            .iter()
            .map(|p| Shape::from_polygon(p.clone()))
            .collect();
        if let Some(root) = self.regions.first() {
            let shared: Vec<i128> = parts
                .iter()
                .map(|p| p.intersection(&root.area).double_area())
                .collect();
            // The first of the largest.
            let most = shared.iter().max().copied().unwrap_or(0);
            if let Some(first) = shared.iter().position(|s| *s == most) {
                parts[..=first].rotate_right(1);
            }
        }

        let mut faults = Vec::new();
        let joints = self.joints(&strips, &board, &parts, &mut faults)?;
        let mut frames: Vec<Option<Frame>> = vec![None; parts.len()];
        let mut curls: BTreeMap<usize, Curl> = BTreeMap::new();
        // The bend and part each part hangs on, so that a second piece of that bend is not taken for a loop.
        let mut hangs_on: Vec<Option<(usize, usize)>> = vec![None; parts.len()];
        for root in 0..parts.len() {
            if frames[root].is_some() {
                continue;
            }
            frames[root] = Some(Frame::IDENTITY);
            let mut queue = VecDeque::from([root]);
            while let Some(part) = queue.pop_front() {
                let Some(frame) = frames[part] else {
                    continue;
                };
                for (j, joint) in joints.iter().enumerate() {
                    let Some(side) = joint.sides.iter().position(|s| s.contains(&part)) else {
                        continue;
                    };
                    if curls.contains_key(&j) {
                        continue;
                    }
                    let strip = &strips[joint.strip];
                    let bend = &self.bends[strip.bend];
                    let neutral = self.offset(strip.region).0 as f64 + self.middle(strip.region);
                    let arc = BendArc::new(
                        strip,
                        if side == 0 { 1.0 } else { -1.0 },
                        radians(state.angle(bend)),
                        neutral,
                    );
                    curls.insert(
                        j,
                        Curl {
                            area: joint.area.clone(),
                            frame,
                            arc,
                        },
                    );
                    for &next in &joint.sides[1 - side] {
                        // Two pieces of one bend around a cut-out move the far part alike.
                        if hangs_on[next] == Some((joint.strip, part)) {
                            continue;
                        }
                        if frames[next].is_some() {
                            faults.push(error(
                                codes::BEND_CYCLE,
                                &bend.name,
                                "the bend closes a loop of the board, which cannot fold".to_owned(),
                            ));
                            continue;
                        }
                        frames[next] = Some(frame.after(&arc.at(arc.length)));
                        hangs_on[next] = Some((joint.strip, part));
                        queue.push_back(next);
                    }
                }
            }
        }
        Ok(Folded {
            facets: parts
                .into_iter()
                .zip(frames)
                .map(|(area, frame)| Facet {
                    area,
                    frame: frame.unwrap_or(Frame::IDENTITY),
                })
                .collect(),
            curls: curls.into_values().collect(),
            faults,
        })
    }

    /// The middle of a region's thickness above its own bottom face, without the silkscreen.
    fn middle(&self, region: usize) -> f64 {
        use crate::layers::{LayerKind, Side};
        self.regions.get(region).map_or(0.0, |r| {
            let stackup = r.stack.stackup();
            let silk = stackup
                .outer(LayerKind::Silk, Side::Bottom)
                .and_then(|i| stackup.layer(i))
                .map_or(0, |l| l.thickness.0);
            silk as f64 + r.stack.body_thickness().0 as f64 / 2.0
        })
    }

    fn joints(
        &self,
        strips: &[BendStrip],
        board: &Shape,
        parts: &[Shape],
        faults: &mut Vec<Diagnostic>,
    ) -> Result<Vec<Joint>, PolyError> {
        let mut joints = Vec::new();
        for (i, strip) in strips.iter().enumerate() {
            let half = strip.length / 2.0;
            let reach = 2.0 * TOLERANCE.0 as f64;
            let edges = [strip.band(-half - reach, -half)?, strip.band(half, half + reach)?];
            for piece in strip.shape.intersection(board).polygons() {
                let area = Shape::from_polygon(piece.clone());
                let near = area.grow(Nm(3 * TOLERANCE.0), TOLERANCE)?;
                let sides = edges.each_ref().map(|edge| {
                    let probe = edge.intersection(&near);
                    (0..parts.len())
                        .filter(|p| parts[*p].overlaps(&probe))
                        .collect::<Vec<_>>()
                });
                let around = sides[0].iter().any(|p| sides[1].contains(p));
                if around || sides.iter().any(Vec::is_empty) {
                    faults.push(error(
                        codes::BEND_REGION,
                        &self.bends[strip.bend].name,
                        if around {
                            "the bend line ends inside the board, which stays joined around it".to_owned()
                        } else {
                            "there is no board on one side of the bend".to_owned()
                        },
                    ));
                    continue;
                }
                joints.push(Joint {
                    strip: i,
                    area,
                    sides,
                });
            }
        }
        Ok(joints)
    }
}
