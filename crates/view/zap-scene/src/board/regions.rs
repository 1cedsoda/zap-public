//! The board in 3D where its stackup differs from place to place: each region with the layers and the height of its own
//! stackup, its stiffeners, and in a fold state the whole bent along its bend lines. The solids are those of
//! [`crate::board::solids`], cut at the regions and along the bends.

use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::content::key_of;
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::board::{Board, WorldPlacement, slab_color, stiffener_color};
use zap_geom::cad::Pose;
use zap_geom::layers::{LayerKind, Side};
use zap_geom::poly::Shape;
use zap_geom::stack::{BoardStack, Folded, Piece, StackKind};

use crate::board::Pick;
use crate::board::mesh;
use crate::board::solids::{
    COPPER_COLOR, MASKED_COPPER_COLOR, SceneCache, Solid, Solids, core_range, plating, z_range,
};
use crate::{LayerId, LayerRole, Mesh, Scene, Shape as Drawn, Source};

#[cfg(test)]
mod tests;

/// Copper under coverlay.
pub const COVERED_COPPER_COLOR: Rgba = Rgba::opaque(206, 134, 48);
/// How thick the silkscreen of a folded board is drawn.
const SILK: Nm = Nm(8_000);
/// The turn between two flat strips that stand for a bend.
const STEP: Angle = Angle(6_000_000);

/// The heights of one region: `z` counts from the lower face of the first region.
struct Level {
    offset: Nm,
    thickness: Nm,
}

fn level(stack: &BoardStack, region: usize) -> Level {
    let thickness = stack
        .regions
        .get(region)
        .map_or(Nm::ZERO, |r| r.stack.stackup().thickness());
    Level {
        offset: stack.offset(region),
        thickness,
    }
}

/// Whether the board is drawn region by region.
pub(crate) fn by_region(board: &Board, folded: Option<&Folded>) -> bool {
    board.is_divided() || (folded.is_some() && !board.regions.regions.is_empty())
}
/// The copper layers of the board that are an outer layer of some region.
pub(crate) fn outer_layers(board: &Board) -> Vec<usize> {
    let regions = board.regions.regions.iter().enumerate();
    let mut out: Vec<usize> = regions
        .flat_map(|(i, r)| {
            let last = r.stack.copper_count().saturating_sub(1);
            [board.region_copper(i, 0), board.region_copper(i, last)]
        })
        .flatten()
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Where a body placed at `world` stands: on the face of its region, and folded with it.
pub(crate) fn pose(board: &Board, folded: Option<&Folded>, world: &WorldPlacement) -> Pose {
    board.body_pose(folded, world)
}

/// The shapes on the silkscreen of `scene`, by side.
fn silk(scene: &Scene, board: &Board) -> [Vec<Shape>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    for (index, physical) in board.stackup.layers().iter().enumerate() {
        if physical.kind != LayerKind::Silk {
            continue;
        }
        let id = crate::board::layer_id(&zap_geom::layers::Target::Physical(index));
        let Some(layer) = id.and_then(|id: LayerId| scene.layers.get(&id)) else {
            continue;
        };
        let side = usize::from(board.stackup.side_of(index).is_some_and(Side::is_bottom));
        out[side].extend(layer.items.iter().filter_map(|item| match &item.shape {
            Drawn::Polyline(line) => {
                let mut points = line.points.clone();
                if line.closed {
                    points.extend(line.points.first().copied());
                }
                zap_geom::poly::stroke_track(&points, line.width, zap_geom::board::zones::TOLERANCE).ok()
            }
            Drawn::Polygon(area) => {
                let rings: Vec<Vec<Point2>> = std::iter::once(&area.outer)
                    .chain(&area.holes)
                    .map(|ring| ring.to_vec())
                    .collect();
                Shape::from_contours(&rings).ok()
            }
            Drawn::Circle(_) | Drawn::Arc(_) | Drawn::Text(_) => None,
        }));
    }
    out
}

/// Only the bodies of a folded board are drawn: the flat layers would stay where the board was.
pub(crate) fn hide_flat_layers(scene: &mut Scene) {
    for layer in scene.layers.values_mut() {
        layer.visible = false;
    }
}

struct Cutter<'a> {
    cache: &'a mut SceneCache,
    solids: Vec<Solid>,
}

/// What a solid is drawn as.
type Look<'a> = (Rgba, &'a Pick, &'a Source);

impl Cutter<'_> {
    /// `shape` between two heights, in every piece of the board.
    fn cut(&mut self, shape: &Shape, pieces: &[Piece], (lo, hi): (Nm, Nm), look: Look<'_>) {
        for piece in pieces {
            let mut fp = Fingerprint::new();
            fp.part(b"piece")
                .write(&lo.0.to_le_bytes())
                .write(&hi.0.to_le_bytes())
                .write(&key_of(shape).to_le_bytes())
                .write(&key_of(&piece.area).to_le_bytes())
                .write(&key_of(&piece.motion_key()).to_le_bytes());
            let mesh = self.cache.solid(fp.finish(), || {
                // Bent, the upper face is no longer straight above the lower one.
                let mut mesh = mesh::extrude_shape(&shape.intersection(&piece.area), lo, hi)?
                    .whole()
                    .into_owned();
                bend(&mut mesh, piece);
                Some(mesh)
            });
            if let Some((mesh, id)) = mesh {
                let (color, pick, source) = look;
                self.solids.push(Solid {
                    mesh,
                    id,
                    color,
                    pick: pick.clone(),
                    source: source.clone(),
                    ids: (pick.id(), source.id()),
                });
            }
        }
    }
}

/// Moves the vertices, in millimetres, to where the piece is.
fn bend(mesh: &mut Mesh, piece: &Piece) {
    for p in &mut mesh.positions {
        let flat = p.map(|v| f64::from(v) * 1e6);
        *p = piece.point(flat).map(|v| (v / 1e6) as f32);
    }
}

/// The slabs, the copper that is outside in its region, barrels, stiffeners and, folded, the silkscreen.
pub(crate) fn build(
    collected: &Solids,
    board: &Board,
    folded: Option<&Folded>,
    scene: &Scene,
    cache: &mut SceneCache,
) -> Vec<Solid> {
    let stack = &board.regions;
    let mut rings = vec![board.outline.outer.clone()];
    rings.extend(board.outline.holes.iter().cloned());
    let outline = Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty());
    let drills = Shape::union_all(collected.drills.iter().map(|(s, _)| &*s.shape));
    let moved = folded.map(|f| f.pieces(STEP));
    let silk = folded.map(|_| silk(scene, board));
    let mut cutter = Cutter {
        cache,
        solids: Vec::new(),
    };
    let on_board = (&Pick::Board, &Source::Board);
    for (index, region) in stack.regions.iter().enumerate() {
        let level = level(stack, index);
        let raised = |(lo, hi): (Nm, Nm)| (Nm(lo.0 + level.offset.0), Nm(hi.0 + level.offset.0));
        let area = region.area.intersection(&outline);
        let pieces: Vec<Piece> = match &moved {
            None => vec![Piece::flat(area.clone())],
            Some(all) => {
                let own = all.iter().map(|p| p.within(&area));
                own.filter(|p| !p.area.is_empty()).collect()
            }
        };
        let flex = region.stack.kind == StackKind::Flex;
        let slab = slab_color(region.stack.kind);
        let covered = if flex {
            COVERED_COPPER_COLOR
        } else {
            MASKED_COPPER_COLOR
        };
        let stackup = region.stack.stackup();
        let look = |color| (color, on_board.0, on_board.1);
        cutter.cut(
            &area.difference(&drills),
            &pieces,
            raised(core_range(stackup)),
            look(slab),
        );

        let copper = stackup.copper();
        let outer = [copper.first(), copper.last()].map(|l| l.copied().and_then(|l| z_range(stackup, l)));
        let last = copper.len().saturating_sub(1);
        for (key, shapes) in collected.groups() {
            let Some(position) = [0, last]
                .into_iter()
                .find(|p| board.region_copper(index, *p) == Some(key.layer))
            else {
                continue;
            };
            let Some(z) = outer[usize::from(position != 0)] else {
                continue;
            };
            let color = if key.pad { COPPER_COLOR } else { covered };
            let shape = Shape::union_all(shapes.iter().map(|(_, s)| &*s.shape)).difference(&drills);
            cutter.cut(&shape, &pieces, raised(z), (color, &key.pick, &key.source));
        }
        if let [Some((_, hi)), Some((lo, _))] = outer {
            for (shape, made) in &collected.drills {
                if let (Some((pick, source)), Some(ring)) = (made, plating(&shape.shape)) {
                    cutter.cut(&ring, &pieces, raised((lo, hi)), (COPPER_COLOR, pick, source));
                }
            }
        }
        for plate in &region.stiffeners {
            let z = match plate.side {
                Side::Top => (level.thickness, Nm(level.thickness.0 + plate.thickness.0)),
                Side::Bottom => (Nm(-plate.thickness.0), Nm::ZERO),
            };
            let color = stiffener_color(plate.material);
            cutter.cut(&plate.area.difference(&drills), &pieces, raised(z), look(color));
        }
        for (side, shapes) in silk.iter().flatten().enumerate() {
            let z = if side == 0 {
                (level.thickness, Nm(level.thickness.0 + SILK.0))
            } else {
                (Nm(-SILK.0), Nm::ZERO)
            };
            let white = scene.layers.values().find(|l| l.role == LayerRole::Silk);
            let color = white.map_or(Rgba::opaque(240, 240, 240), |l| l.color);
            cutter.cut(&Shape::union_all(shapes), &pieces, raised(z), look(color));
        }
    }
    cutter.solids
}
