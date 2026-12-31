//! Bodies in each other's way (spec section 14.4): parts against parts, against the bodies beside the board such as an
//! enclosure, and against the board folded over them, in every fold state; and parts that are too high for a `keepin`.
//!
//! The bodies beside the board are not compared with each other: a screw reaches into its thread and a lid into its
//! case, and nobody draws that as it is. A stated clearance between two of them is measured.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::measure::{Item, Owner, Spot};
use zap_geom::board::zones::placed_shape;
use zap_geom::board::{Board, Footprints, WorldPlacement, resolve};
use zap_geom::cad::Pose;
use zap_geom::footprint::Body3d;
use zap_geom::layers::Side;
use zap_geom::mech::FixtureBody;
use zap_geom::mech::meet::{Meeting, Shell, highest_over, meet};
use zap_geom::poly::{Rect, Shape};
use zap_geom::stack::{FoldState, Folded, Piece};
use zap_model::{BoardLayout, Design, Path};

use super::elements::Elements;
use super::measure::{dot, spot};

pub mod device;

/// A bend is taken for strips that turn by this much: of a radius of 5 mm their chords stay within 0.02 mm.
const STEP: Angle = Angle(10_000_000);

/// The answers to the measures about bodies.
#[derive(Clone, Debug, Default)]
pub(super) struct Bodies {
    pub collisions: Vec<Spot>,
    pub gaps: Vec<Spot>,
    pub tall: Vec<Spot>,
}

enum Kind<'a> {
    Part(WorldPlacement),
    Beside(&'a FixtureBody),
}

struct Thing<'a> {
    path: Path,
    kind: Kind<'a>,
    body: Body3d,
    /// Every pose it was asked in: most bodies stand alike in several fold states.
    shells: Vec<(Pose, Rc<Shell>)>,
}

impl Thing<'_> {
    fn owner(&self) -> Owner {
        match self.kind {
            Kind::Part(_) => Owner::Part {
                part: self.path.clone(),
            },
            Kind::Beside(_) => Owner::Body {
                path: self.path.clone(),
            },
        }
    }

    fn pose(&self, board: &Board, folded: Option<&Folded>) -> Pose {
        match &self.kind {
            Kind::Part(world) => board.body_pose(folded, world),
            Kind::Beside(fixture) => fixture.pose(board, folded),
        }
    }

    fn shell(&mut self, pose: Pose) -> Rc<Shell> {
        if let Some((_, shell)) = self.shells.iter().find(|(p, _)| *p == pose) {
            return Rc::clone(shell);
        }
        let shell = Rc::new(Shell::of(&self.body, &pose));
        self.shells.push((pose, Rc::clone(&shell)));
        shell
    }

    /// The box around the body in a pose, a little too large where it is turned.
    fn extent(&self, pose: &Pose) -> Option<Extent> {
        let (lo, hi) = self.body.bounds()?;
        let corners = (0..8usize).map(|i| {
            let side = |k: usize| if i >> k & 1 == 0 { lo[k] } else { hi[k] };
            pose.apply([side(0), side(1), side(2)])
        });
        corners.map(|c| (c, c)).reduce(|a, b| {
            (
                [0, 1, 2].map(|k| a.0[k].min(b.0[k])),
                [0, 1, 2].map(|k| a.1[k].max(b.1[k])),
            )
        })
    }
}

type Extent = ([Nm; 3], [Nm; 3]);

fn is_near(a: &Extent, b: &Extent, within: Nm) -> bool {
    (0..3).all(|k| {
        a.0[k].0.saturating_sub(within.0) <= b.1[k].0 && b.0[k].0.saturating_sub(within.0) <= a.1[k].0
    })
}

fn area_of(extent: &Extent) -> Rect {
    Rect {
        min: Point2::new(extent.0[0], extent.0[1]),
        max: Point2::new(extent.1[0], extent.1[1]),
    }
}

fn common(a: Rect, b: Rect) -> Option<Rect> {
    let min = Point2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    let max = Point2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y));
    (min.x <= max.x && min.y <= max.y).then_some(Rect { min, max })
}

/// A part of the board that lies between two heights on the flat board.
struct Plate {
    area: Shape,
    heights: (Nm, Nm),
}

fn plates(board: &Board, e: &Elements) -> Vec<Plate> {
    let mut rings = vec![board.outline.outer.clone()];
    rings.extend(board.outline.holes.iter().cloned());
    let whole = Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty());
    // Nothing that has a body reaches into a via.
    let holes = e.holes.iter().filter(|h| !matches!(h.owner, Owner::Via { .. }));
    let whole = whole.difference(&Shape::union_all(holes.map(|h| &h.shape)));
    let stack = board.stack();
    let mut out = Vec::new();
    for (index, region) in stack.regions.iter().enumerate() {
        let low = stack.offset(index);
        let high = Nm(low.0.saturating_add(region.stack.stackup().thickness().0));
        let area = if board.is_divided() {
            region.area.intersection(&whole)
        } else {
            whole.clone()
        };
        out.push(Plate {
            area,
            heights: (low, high),
        });
        for plate in &region.stiffeners {
            let heights = match plate.side {
                Side::Top => (high, Nm(high.0.saturating_add(plate.thickness.0))),
                Side::Bottom => (Nm(low.0.saturating_sub(plate.thickness.0)), low),
            };
            let area = plate.area.intersection(&whole);
            out.push(Plate { area, heights });
        }
    }
    out.retain(|p| !p.area.is_empty());
    out
}

/// A plate, or the part of it in one piece of the folded board.
struct Slab {
    piece: Piece,
    /// Which piece of the folded board it is.
    of: usize,
    heights: (Nm, Nm),
    shell: Shell,
}

impl Slab {
    /// Where on the flat board a point on it is; in a bend the strip that it is on.
    fn flat(&self, at: [f64; 3]) -> Option<Rect> {
        match self.piece.flattened(at) {
            Some([x, y, _]) => Some(dot(Point2::new(rounded(x), rounded(y)))),
            None => self.piece.area.bbox(),
        }
    }
}

fn rounded(v: f64) -> Nm {
    Nm(round_f64_to_i64(v).unwrap_or(0))
}

fn above(top: Nm, face: Nm) -> Nm {
    Nm(top.0.saturating_sub(face.0))
}
/// The board in a fold state. `None` is the flat board.
fn slabs(plates: &[Plate], folded: Option<&Folded>) -> Vec<Slab> {
    let pieces = folded.map(|f| f.pieces(STEP));
    let mut out = Vec::new();
    for plate in plates {
        let parts = match &pieces {
            Some(pieces) => pieces.iter().map(|p| p.within(&plate.area)).collect(),
            None => vec![Piece::flat(plate.area.clone())],
        };
        for (of, piece) in parts.into_iter().enumerate() {
            if !piece.area.is_empty() {
                let shell = Shell::plate(&piece.area, plate.heights, |p| piece.point(p));
                out.push(Slab {
                    piece,
                    of,
                    heights: plate.heights,
                    shell,
                });
            }
        }
    }
    out
}

/// The positions of the board by name; one without a name where nothing bends.
fn states(board: &Board) -> Vec<(String, Option<Folded>)> {
    let stack = &board.regions;
    if stack.bends.is_empty() {
        return vec![(String::new(), None)];
    }
    let bent = ("bent".to_owned(), FoldState::Bent);
    let turned = std::iter::once(&bent).chain(&stack.states);
    // One that cannot fold has a finding of the stackup.
    let turned = turned.filter_map(|(name, state)| Some((name.clone(), Some(stack.fold(state).ok()?))));
    std::iter::once(("flat".to_owned(), None)).chain(turned).collect()
}

/// Two things in each other's way, in the first of the states where that is worst.
struct Hit {
    pair: (usize, usize),
    gap: Nm,
    at: Option<Rect>,
    states: Vec<String>,
}

/// What came of one pair, for each two poses it was asked in.
type Asked = Vec<([Pose; 2], Option<Meeting>)>;

struct Judge<'a> {
    board: &'a Board,
    layout: &'a BoardLayout,
    /// Parts in path order, then what stands beside the board. The board itself has the index after them.
    things: Vec<Thing<'a>>,
    /// Of each thing on the flat board.
    flat: Vec<Option<Extent>>,
    met: BTreeMap<(usize, usize), Asked>,
    collisions: BTreeMap<(usize, usize), Hit>,
    /// By the stated clearance.
    gaps: BTreeMap<usize, Hit>,
}

impl Judge<'_> {
    fn is_part(&self, i: usize) -> bool {
        matches!(self.things.get(i).map(|t| &t.kind), Some(Kind::Part(_)))
    }

    /// The clearances stated between two things; the board belongs to the module that has it.
    fn stated(&self, i: usize, j: usize) -> Vec<usize> {
        let within = |k: usize, path: &Path, board: &Path| match self.things.get(k) {
            Some(thing) => thing.path.starts_with(path),
            None => board.starts_with(path),
        };
        let specs = self.layout.body_gaps.iter().enumerate();
        specs
            .filter(|(_, s)| {
                let is = |a, b| within(a, &s.a, &s.board) && within(b, &s.b, &s.board);
                is(i, j) || is(j, i)
            })
            .map(|(k, _)| k)
            .collect()
    }

    fn may_collide(&self, i: usize, j: usize) -> bool {
        match (self.things.get(i), self.things.get(j)) {
            (Some(a), Some(b)) => match (&a.kind, &b.kind) {
                (Kind::Part(_), Kind::Part(_)) => true,
                // What a part carries is made to fit it.
                (Kind::Part(_), Kind::Beside(_)) => !b.path.starts_with(&a.path),
                _ => false,
            },
            _ => true,
        }
    }

    /// The largest clearance asked for between two things.
    fn below(&self, stated: &[usize]) -> Nm {
        let asked = stated.iter().filter_map(|k| self.layout.body_gaps.get(*k));
        asked.map(|s| s.min).max().unwrap_or(Nm::ZERO)
    }

    fn place(&self, i: usize, j: usize) -> Option<Rect> {
        let of = |k: usize| {
            let extent = self.flat.get(k)?.as_ref()?;
            self.is_part(k).then(|| area_of(extent))
        };
        match (of(i), of(j)) {
            (Some(a), Some(b)) => common(a, b).or(Some(a)),
            (a, b) => a.or(b),
        }
    }

    fn take(&mut self, pair: (usize, usize), stated: &[usize], met: Meeting, at: Option<Rect>, state: &str) {
        let may_collide = self.may_collide(pair.0, pair.1);
        let gap = match met {
            Meeting::Overlap { .. } if may_collide => {
                let new = || Hit {
                    pair,
                    gap: Nm::ZERO,
                    at,
                    states: Vec::new(),
                };
                add(&mut self.collisions.entry(pair).or_insert_with(new).states, state);
                return;
            }
            Meeting::Overlap { .. } => Nm::ZERO,
            Meeting::Near { gap, .. } => gap,
        };
        for k in stated {
            if self.layout.body_gaps.get(*k).is_none_or(|s| gap >= s.min) {
                continue;
            }
            let hit = self.gaps.entry(*k).or_insert_with(|| Hit {
                pair,
                gap,
                at,
                states: Vec::new(),
            });
            add(&mut hit.states, state);
            if gap < hit.gap {
                (hit.pair, hit.gap, hit.at) = (pair, gap, at);
            }
        }
    }

    fn state(&mut self, name: &str, folded: Option<&Folded>, plates: &[Plate]) {
        let poses: Vec<Pose> = self.things.iter().map(|t| t.pose(self.board, folded)).collect();
        let extents: Vec<Option<Extent>> = self
            .things
            .iter()
            .zip(&poses)
            .map(|(t, pose)| t.extent(pose))
            .collect();
        for i in 0..self.things.len() {
            for j in i + 1..self.things.len() {
                let (Some(a), Some(b)) = (&extents[i], &extents[j]) else {
                    continue;
                };
                let stated = self.stated(i, j);
                let below = self.below(&stated);
                if (stated.is_empty() && !self.may_collide(i, j)) || !is_near(a, b, below) {
                    continue;
                }
                let at = [poses[i], poses[j]];
                let known = self
                    .met
                    .get(&(i, j))
                    .and_then(|m| m.iter().find(|(p, _)| *p == at));
                let met = if let Some((_, met)) = known {
                    *met
                } else {
                    let (a, b) = (self.things[i].shell(at[0]), self.things[j].shell(at[1]));
                    let met = meet(&a, &b, below);
                    self.met.entry((i, j)).or_default().push((at, met));
                    met
                };
                if let Some(met) = met {
                    self.take((i, j), &stated, met, self.place(i, j), name);
                }
            }
        }
        // Nothing can be in the way of a flat board but what stands beside it.
        if folded.is_none() && self.things.iter().all(|t| matches!(t.kind, Kind::Part(_))) {
            return;
        }
        let slabs = slabs(plates, folded);
        let board = self.things.len();
        for i in 0..board {
            let home = match &self.things[i].kind {
                Kind::Part(_) if folded.is_none() => continue,
                Kind::Part(world) => {
                    let at = Point2::new(world.frame.translation.x, world.frame.translation.y);
                    let home = slabs.iter().find(|s| s.piece.area.contains(at));
                    // One that sits in a bend has the finding `bend.keepout`.
                    if home.is_some_and(|s| s.piece.flattened([0.0; 3]).is_none()) {
                        continue;
                    }
                    home.map(|s| s.of)
                }
                Kind::Beside(_) => None,
            };
            let Some(extent) = extents[i] else { continue };
            let stated = self.stated(i, board);
            let below = self.below(&stated);
            for slab in slabs.iter().filter(|s| home != Some(s.of)) {
                let around = slab
                    .shell
                    .extent()
                    .map(|e| (e.min.map(rounded), e.max.map(rounded)));
                if !around.is_some_and(|e| is_near(&extent, &e, below)) {
                    continue;
                }
                let shell = self.things[i].shell(poses[i]);
                if let Some(met) = meet(&shell, &slab.shell, below) {
                    let (Meeting::Overlap { at } | Meeting::Near { at, .. }) = met;
                    let place = self.place(i, board).or_else(|| slab.flat(at));
                    self.take((i, board), &stated, met, place, name);
                }
            }
        }
    }

    fn item(&self, i: usize) -> Item {
        let owner = self.things.get(i).map_or(Owner::Board, Thing::owner);
        of(owner)
    }

    fn tall(&mut self) -> Vec<Spot> {
        let mut out = Vec::new();
        for (index, keepin) in self.layout.keepins.iter().enumerate() {
            let area = placed_shape(&keepin.shape, &keepin.instance, &self.board.placements);
            // Seen from below.
            let under = area.polygons().iter().flat_map(|p| {
                let rings = std::iter::once(p.outer()).chain(p.holes());
                rings.map(|r| {
                    r.points()
                        .iter()
                        .map(|p| Point2::new(p.x, Nm(-p.y.0)))
                        .collect::<Vec<_>>()
                })
            });
            let under = Shape::from_contours(&under.collect::<Vec<_>>()).unwrap_or_else(|_| Shape::empty());
            for i in 0..self.things.len() {
                let Kind::Part(world) = &self.things[i].kind else {
                    continue;
                };
                let is_bottom = world.side.is_bottom();
                let at = Point2::new(world.frame.translation.x, world.frame.translation.y);
                let (low, high) = self.board.faces_at(at);
                let mut pose = self.board.body_pose(None, world);
                if is_bottom {
                    pose = pose.then(&Pose {
                        rot: [Angle(180_000_000), Angle::ZERO, Angle::ZERO],
                        ..Pose::default()
                    });
                }
                let (area, face) = if is_bottom {
                    (&under, Nm(-low.0))
                } else {
                    (&area, high)
                };
                let around = self.things[i].extent(&pose);
                let is_over = around.zip(area.bbox()).is_some_and(|(e, b)| {
                    above(e.1[2], face) > keepin.height && common(area_of(&e), b).is_some()
                });
                if !is_over {
                    continue;
                }
                let Some((top, at)) = highest_over(&self.things[i].shell(pose), area) else {
                    continue;
                };
                let height = above(top, face);
                if height <= keepin.height {
                    continue;
                }
                let at = Point2::new(at.x, if is_bottom { Nm(-at.y.0) } else { at.y });
                let items = vec![self.item(i), of(Owner::Keepin { index })];
                out.push(Spot {
                    measured: false,
                    ..spot(items, Some(dot(at)), None, height, keepin.height)
                });
            }
        }
        out
    }
}

fn of(owner: Owner) -> Item {
    Item {
        owner,
        net: None,
        source: None,
    }
}

fn add(states: &mut Vec<String>, state: &str) {
    if !state.is_empty() && !states.iter().any(|s| s == state) {
        states.push(state.to_owned());
    }
}

/// Everything that has a body, not compared yet.
fn judge_of<'a>(
    design: &Design,
    board: &'a Board,
    layout: &'a BoardLayout,
    footprints: &'a Footprints,
) -> Judge<'a> {
    let parts = design.instances().keys().filter(|p| design.is_on_board(p));
    let parts = parts.filter_map(|path| {
        Some(Thing {
            path: path.clone(),
            kind: Kind::Part(board.placements.world(path)?),
            body: resolve(design, path, footprints).footprint.body.clone(),
            shells: Vec::new(),
        })
    });
    let beside = footprints.fixtures.iter().map(|fixture| Thing {
        path: fixture.path.clone(),
        kind: Kind::Beside(fixture),
        body: fixture.body.clone(),
        shells: Vec::new(),
    });
    let things: Vec<Thing<'_>> = parts.chain(beside).collect();
    Judge {
        board,
        layout,
        flat: things.iter().map(|t| t.extent(&t.pose(board, None))).collect(),
        things,
        met: BTreeMap::new(),
        collisions: BTreeMap::new(),
        gaps: BTreeMap::new(),
    }
}

/// What collides in one fold state: the paths of two things, or of one that is in the way of the board.
pub(super) fn colliding(
    design: &Design,
    board: &Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    (e, state): (&Elements, &FoldState),
) -> BTreeSet<(Path, Option<Path>)> {
    let folded = match state {
        FoldState::Flat => None,
        state => board.regions.fold(state).ok(),
    };
    let folded = folded.filter(|_| !board.regions.bends.is_empty());
    let mut judge = judge_of(design, board, layout, footprints);
    judge.state("", folded.as_ref(), &plates(board, e));
    let path = |i: usize| judge.things.get(i).map(|t| t.path.clone());
    let pairs = judge.collisions.keys();
    pairs.filter_map(|(a, b)| Some((path(*a)?, path(*b)))).collect()
}

pub(super) fn judge(
    design: &Design,
    board: &Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    e: &Elements,
) -> Bodies {
    let mut judge = judge_of(design, board, layout, footprints);
    let plates = plates(board, e);
    for (name, folded) in states(board) {
        judge.state(&name, folded.as_ref(), &plates);
    }
    let tall = judge.tall();
    let collisions = judge.collisions.values().map(|hit| Spot {
        overlap: true,
        states: hit.states.clone(),
        ..spot(
            vec![judge.item(hit.pair.0), judge.item(hit.pair.1)],
            hit.at,
            None,
            Nm::ZERO,
            Nm::ZERO,
        )
    });
    let gaps = judge.gaps.iter().filter_map(|(index, hit)| {
        let limit = layout.body_gaps.get(*index)?.min;
        let statement = of(Owner::BodyGap { index: *index });
        let items = vec![judge.item(hit.pair.0), judge.item(hit.pair.1), statement];
        Some(Spot {
            states: hit.states.clone(),
            ..spot(items, hit.at, None, hit.gap, limit)
        })
    });
    Bodies {
        collisions: collisions.collect(),
        gaps: gaps.collect(),
        tall,
    }
}
