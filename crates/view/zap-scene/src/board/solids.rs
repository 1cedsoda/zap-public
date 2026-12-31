//! The board's copper in 3D: the slab between the outer copper layers with the drill holes cut out, the
//! outer copper (tracks, zones, via and part pads) as thin extrusions at the stackup's copper heights, and
//! plated barrels through the holes. Inner copper is left out: the slab hides it.
//!
//! Each mesh's id is a hash of its content ([`crate::board::mesh::content_id`]), so a renderer that caches meshes
//! by id uploads a changed slab or zone again. Meshes are cached in the [`SceneCache`] by the content of
//! their inputs: a build that changed one part re-extrudes only the copper that part touches.

use std::collections::BTreeMap;
use std::hash::{Hash as _, Hasher as _};
use std::sync::Arc;

use crate::{Item, Mesh, MeshId, PickId, Source, SourceId};
use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_geom::layers::{LayerKind, Side, Stackup};
use zap_geom::poly::Shape;

use crate::board::Pick;
use crate::board::mesh;
use crate::board::piece::Piece;
use crate::board::solids::tiles::{Cut, Tile};
use zap_geom::board::BOARD_COLOR;
use zap_geom::board::content::{ContentHasher, key_of};
use zap_geom::board::joins::{Found, JoinCache, JoinWork, Keyed};
use zap_geom::board::memo::Memo;
use zap_geom::board::near::{Area, Near, area_of, area_of_shape};

#[cfg(test)]
mod tests;
mod tiles;

/// Bare copper: pads, barrels and copper on a side without solder mask.
pub const COPPER_COLOR: Rgba = Rgba::opaque(200, 140, 70);
/// Copper under solder mask (tracks, zones and via pads on a masked side): the mask's green, lighter
/// where copper lies beneath, as on a real board.
pub const MASKED_COPPER_COLOR: Rgba = Rgba::opaque(52, 128, 58);
/// The plating of a barrel, inside the drill.
pub const PLATING: Nm = Nm(25_000);

/// Where a piece of copper goes in 3D.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct GroupKey {
    /// The stackup index of an outer copper layer.
    pub layer: usize,
    pub pick: Pick,
    /// A pad: always bare copper (the mask opens over it).
    pub pad: bool,
    /// What laid it: tracks of one net are bodies of their own.
    pub source: Source,
    /// The ids of `pick` and `source`, so that nobody makes them again for every scene.
    pub ids: (PickId, SourceId),
}

/// What earlier scene builds keep for later ones, by the content of their inputs: the copper connectivity
/// of the ratsnest and the board's 3D meshes. A scene built with a cache equals one built without.
#[derive(Clone, Debug, Default)]
pub struct SceneCache {
    pub(crate) joins: JoinCache,
    meshes: Memo<Option<(Arc<Mesh>, MeshId)>>,
    pub(crate) ratsnest: Memo<Arc<Vec<Item>>>,
    pub(crate) pieces: Memo<Arc<Piece>>,
    /// How many of the meshes are tiles.
    tiles: usize,
}

impl SceneCache {
    /// The mesh under `key` from an earlier build, or `build`'s, kept for the next, with its content id
    /// ([`mesh::content_id`]).
    pub(crate) fn solid(
        &mut self,
        key: u128,
        build: impl FnOnce() -> Option<Mesh>,
    ) -> Option<(Arc<Mesh>, MeshId)> {
        self.meshes.get(key, || build().map(finished))
    }

    /// Takes in what laying out the board that is drawn next found ([`JoinCache::found`]).
    pub fn learn(&mut self, joins: &Found) {
        self.joins.learn(joins);
    }

    /// What joining the nets had to do so far, and how many meshes were made.
    pub fn work(&self) -> (JoinWork, usize) {
        (self.joins.work(), self.meshes.made())
    }

    /// How many tiles of large solids were made so far.
    pub fn tiles(&self) -> usize {
        self.tiles
    }

    /// How many parts and runs of copper were drawn so far: those of the build before that did not change are not.
    pub fn drawn(&self) -> usize {
        self.pieces.made()
    }
    /// Ends a build: forgets the entries neither this build nor the one before used.
    pub(crate) fn sweep(&mut self) {
        self.joins.sweep();
        self.meshes.sweep();
        self.ratsnest.sweep();
        self.pieces.sweep();
    }
}

fn finished(mesh: Mesh) -> (Arc<Mesh>, MeshId) {
    let id = mesh::content_id(b's', &mesh);
    (Arc::new(mesh), id)
}

/// A mesh to be made, with the heights it reaches from and to. On opening a board there are thousands, and they are most
/// of the time until it is seen: they are made on several threads.
enum Job<'a> {
    /// The board without its holes and drills.
    Slab(Nm, Nm),
    /// Copper without the drills with these numbers.
    Copper(Nm, Nm, &'a [(Arc<GroupKey>, Keyed)], Vec<usize>),
    /// A part of either, where they are large, without the drills with these numbers.
    Tile(Nm, Nm, Arc<Cut<'a>>, Tile, Vec<usize>),
    Barrel(Nm, Nm, Vec<&'a Keyed>),
}

/// What the scene builder collects for the 3D board while it draws the 2D layers.
#[derive(Debug, Default)]
pub(crate) struct Solids {
    /// In the order it was laid; [`Solids::sort`] brings together what is of one group.
    pub laid: Vec<(Arc<GroupKey>, Keyed)>,
    /// Drill holes in board coordinates; plated ones carry the pick of their pad or via and what made it.
    pub drills: Vec<(Keyed, Option<(Pick, Source)>)>,
}

/// One finished solid: its mesh, colour and pick.
#[derive(Debug)]
pub(crate) struct Solid {
    pub mesh: Arc<Mesh>,
    pub id: MeshId,
    pub color: Rgba,
    pub pick: Pick,
    pub source: Source,
    pub ids: (PickId, SourceId),
}

/// The z range of stackup layer `index` (its lower and upper face).
pub fn z_range(stackup: &Stackup, index: usize) -> Option<(Nm, Nm)> {
    let layer = stackup.layers().get(index)?;
    let mid = stackup.elevation(index)?;
    let lo = Nm(mid.0.saturating_sub(layer.thickness.0 / 2));
    Some((lo, Nm(lo.0.saturating_add(layer.thickness.0))))
}

/// The outer copper layers (top, bottom), equal on a one-layer board; `None` without copper.
pub fn outer_copper(stackup: &Stackup) -> Option<(usize, usize)> {
    let copper = stackup.copper();
    Some((*copper.first()?, *copper.last()?))
}

/// The z range of the slab: between the inner faces of the outer copper layers (the whole board without
/// copper; below the copper on a one-layer board).
pub fn core_range(stackup: &Stackup) -> (Nm, Nm) {
    let thickness = stackup.thickness();
    match outer_copper(stackup) {
        None => (Nm::ZERO, thickness),
        Some((top, bottom)) => {
            let hi = z_range(stackup, top).map_or(thickness, |r| r.0);
            let lo = if top == bottom {
                Nm::ZERO
            } else {
                z_range(stackup, bottom).map_or(Nm::ZERO, |r| r.1)
            };
            (lo.min(hi), hi)
        }
    }
}

fn masked(stackup: &Stackup, side: Side) -> bool {
    stackup
        .layers()
        .iter()
        .enumerate()
        .any(|(i, l)| l.kind == LayerKind::Mask && stackup.side_of(i) == Some(side))
}

/// The plated ring inside a drill hole.
pub(crate) fn plating(drill: &Shape) -> Option<Shape> {
    let inner = drill.shrink(PLATING, zap_geom::board::zones::TOLERANCE).ok()?;
    Some(drill.difference(&inner))
}

/// The board without its holes, before it is drilled.
fn blank(outer: &[Point2], holes: &[Vec<Point2>]) -> Option<Shape> {
    let mut board = Shape::polygon(outer).ok()?;
    for hole in holes {
        if let Ok(hole) = Shape::polygon(hole) {
            board = board.difference(&hole);
        }
    }
    Some(board)
}

/// The color, the pick and the source of a solid, and the ids of these.
type Look<'a> = (Rgba, &'a Pick, &'a Source, (PickId, SourceId));

/// The meshes of a build with the keys of what goes into them.
struct Wanted<'a> {
    drill_keys: Vec<u128>,
    drills_near: Near,
    jobs: Vec<(u128, Job<'a>)>,
    looks: Vec<Look<'a>>,
}

impl<'a> Wanted<'a> {
    fn of(drills: &[(Keyed, Option<(Pick, Source)>)]) -> Wanted<'a> {
        Wanted {
            drill_keys: drills.iter().map(|(s, _)| s.key).collect(),
            drills_near: Near::of(drills.iter().map(|(s, _)| area_of_shape(&s.shape))),
            jobs: Vec::new(),
            looks: Vec::new(),
        }
    }

    fn push(&mut self, key: u128, job: Job<'a>, look: Look<'a>) {
        self.jobs.push((key, job));
        self.looks.push(look);
    }

    /// The numbers of the drills in `area`, whose keys go into `of`.
    fn drills_in(&self, area: Area, of: &mut ContentHasher) -> Vec<usize> {
        let near = self.drills_near.all(area);
        near.iter()
            .filter_map(|&i| self.drill_keys.get(i))
            .for_each(|k| of.write_u128(*k));
        near
    }

    fn tiles(&mut self, cut: Cut<'a>, (lo, hi): (Nm, Nm), look: Look<'a>) {
        let cut = Arc::new(cut);
        for (tile, around, key) in cut.keys() {
            let mut of = ContentHasher::default();
            ("tile", lo, hi, key).hash(&mut of);
            let near = self.drills_in(around, &mut of);
            self.push(of.key(), Job::Tile(lo, hi, Arc::clone(&cut), tile, near), look);
        }
    }
}

impl Solids {
    /// By group, each in the order it was laid.
    pub fn sort(&mut self) {
        // The parts come in path order, so their pads are sorted but for the layers and the kinds between them. Bringing
        // those together first leaves little to compare paths for.
        self.laid.sort_by_key(|(key, _)| (key.layer, key.pick.kind()));
        self.laid.sort_by(|a, b| a.0.cmp(&b.0));
    }

    /// The groups, once they are sorted.
    pub fn groups(&self) -> impl Iterator<Item = (&GroupKey, &[(Arc<GroupKey>, Keyed)])> {
        let groups = self.laid.chunk_by(|a, b| a.0 == b.0);
        groups.filter_map(|group| Some((&*group.first()?.0, group)))
    }
    /// The slab, the outer copper and the barrels, in a fixed order (slab, copper by layer, pick and pad,
    /// barrels by pick). `None` for the slab when the board has no usable outline.
    pub fn build(
        &self,
        stackup: &Stackup,
        outer: &[Point2],
        holes: &[Vec<Point2>],
        cache: &mut SceneCache,
    ) -> Vec<Solid> {
        let mut wanted = Wanted::of(&self.drills);
        let core = core_range(stackup);
        let corners = self.drills.iter().flat_map(|(s, _)| s.shape.rings());
        let corners = corners.map(|ring| ring.points().len()).sum();
        let blank = (tiles::is_large(area_of(outer)))
            .then(|| blank(outer, holes))
            .flatten();
        let on_board = (
            BOARD_COLOR,
            &Pick::Board,
            &Source::Board,
            (Pick::Board.id(), Source::Board.id()),
        );
        match blank.as_ref().and_then(|blank| Cut::of(vec![blank], corners)) {
            Some(cut) => wanted.tiles(cut, core, on_board),
            None => {
                let key = key_of(&("slab", core, outer, holes, &wanted.drill_keys));
                wanted.push(key, Job::Slab(core.0, core.1), on_board);
            }
        }

        for (key, shapes) in self.groups() {
            let Some((lo, hi)) = z_range(stackup, key.layer) else {
                continue;
            };
            let side = if outer_copper(stackup).is_some_and(|(top, _)| top == key.layer) {
                Side::Top
            } else {
                Side::Bottom
            };
            let color = if key.pad || !masked(stackup, side) {
                COPPER_COLOR
            } else {
                MASKED_COPPER_COLOR
            };
            let look = (color, &key.pick, &key.source, key.ids);
            if let Some(cut) = Cut::of(shapes.iter().map(|(_, s)| &*s.shape).collect(), 0) {
                wanted.tiles(cut, (lo, hi), look);
                continue;
            }
            // The key comes from the inputs, so a cache hit skips the union as well.
            let around = area_of(
                shapes
                    .iter()
                    .flat_map(|(_, s)| s.shape.polygons())
                    .flat_map(|p| p.outer().points()),
            );
            let mut of = ContentHasher::default();
            ("copper", lo, hi, shapes.len()).hash(&mut of);
            shapes.iter().for_each(|(_, shape)| of.write_u128(shape.key));
            let near = wanted.drills_in(around, &mut of);
            wanted.push(of.key(), Job::Copper(lo, hi, shapes, near), look);
        }

        // Barrels: from the bottom face of the bottom copper to the top face of the top copper.
        if let Some((top, bottom)) = outer_copper(stackup)
            && let (Some((_, hi)), Some((lo, _))) = (z_range(stackup, top), z_range(stackup, bottom))
        {
            let mut by_pick: BTreeMap<&(Pick, Source), Vec<&Keyed>> = BTreeMap::new();
            for (shape, pick) in &self.drills {
                if let Some(pick) = pick {
                    by_pick.entry(pick).or_default().push(shape);
                }
            }
            for ((pick, source), drills) in by_pick {
                let mut of = ContentHasher::default();
                ("barrel", lo, hi).hash(&mut of);
                drills.iter().for_each(|drill| of.write_u128(drill.key));
                let look = (COPPER_COLOR, pick, source, (pick.id(), source.id()));
                wanted.push(of.key(), Job::Barrel(lo, hi, drills), look);
            }
        }
        let Wanted { jobs, looks, .. } = wanted;
        let is_new_tile =
            |(key, job): &&(u128, Job<'_>)| matches!(job, Job::Tile(..)) && !cache.meshes.has(*key);
        cache.tiles += jobs.iter().filter(is_new_tile).count();
        let made = cache
            .meshes
            .get_all(&jobs, |job| self.mesh(job, outer, holes).map(finished));
        let solids = made
            .into_iter()
            .zip(looks)
            .filter_map(|(mesh, (color, pick, source, ids))| {
                let (mesh, id) = mesh?;
                Some(Solid {
                    mesh,
                    id,
                    color,
                    pick: pick.clone(),
                    source: source.clone(),
                    ids,
                })
            });
        solids.collect()
    }

    fn mesh(&self, job: &Job<'_>, outer: &[Point2], holes: &[Vec<Point2>]) -> Option<Mesh> {
        match job {
            Job::Slab(lo, hi) => {
                let board = blank(outer, holes)?;
                let drills = Shape::union_all(self.drills.iter().map(|(s, _)| &*s.shape));
                mesh::extrude_shape(&board.difference(&drills), *lo, *hi)
                    .or_else(|| mesh::prism(outer, *lo, *hi))
            }
            Job::Copper(lo, hi, shapes, near) => {
                let drills = near.iter().filter_map(|&i| self.drills.get(i));
                let drills = Shape::union_all(drills.map(|(s, _)| &*s.shape));
                let area = Shape::union_all(shapes.iter().map(|(_, s)| &*s.shape));
                mesh::extrude_shape(&area.difference(&drills), *lo, *hi)
            }
            Job::Tile(lo, hi, cut, tile, near) => {
                let drills = near.iter().filter_map(|&i| self.drills.get(i));
                let drills: Vec<&Shape> = drills.map(|(s, _)| &*s.shape).collect();
                cut.mesh(*tile, &drills, *lo, *hi)
            }
            Job::Barrel(lo, hi, drills) => {
                let rings: Vec<Shape> = drills.iter().filter_map(|d| plating(&d.shape)).collect();
                mesh::extrude_shape(&Shape::union_all(&rings), *lo, *hi)
            }
        }
    }
}
