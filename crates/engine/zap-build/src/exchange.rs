//! The board for a mechanical design tool ([`zap_geom::mech::exchange`]): what `zap export --idx` and `--idf` write, and
//! what a message from the other side is compared with.

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};
use zap_geom::board::zones::placed_shape;
use zap_geom::board::{PartFootprint, WorldPlacement, resolve};
use zap_geom::footprint::{Bounds, PadKind};
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{Contour, Exchange, Hole, Limit, Part, Ring, Station, Subject, Tag};
use zap_geom::poly::Shape;
use zap_lang::facts::StatedFact;
use zap_model::{Path, ZoneLayer};

use crate::Build;

/// The board with the statements behind it.
#[derive(Clone, Debug, Default)]
pub struct Mechanical {
    pub board: Exchange,
    /// What states the outline, if the design does.
    pub outline: Option<StatedFact>,
    /// The statement behind each limit, by the first name of its tag. One may state several limits.
    pub limits: BTreeMap<String, StatedFact>,
}

impl Build {
    /// The board as mechanical design sees it: flat, with parts as boxes. Lays the board out.
    pub fn mechanical(&self) -> Mechanical {
        let e = self.elaborated();
        let board = &self.layout().board;
        // Models from files are larger or smaller than what is generated in their place.
        let footprints = &self.with_models().footprints;
        let designators = &self.designators().assembly;
        let mut out = Mechanical {
            board: Exchange {
                thickness: board.stackup.thickness(),
                outline_sequence: 1,
                ..Exchange::default()
            },
            ..Mechanical::default()
        };
        let mut rings = vec![board.outline.outer.clone()];
        rings.extend(board.outline.holes.iter().cloned());
        let shape = Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty());
        out.board.outline = Contour::of(&shape).into_iter().next();

        let mut paths: Vec<&Path> = e.design.instances().keys().collect();
        paths.sort();
        for path in paths {
            if !e.design.is_on_board(path) {
                continue;
            }
            let Some(world) = board.placements.world(path) else {
                continue;
            };
            let of = resolve(&e.design, path, footprints);
            holes(&mut out.board.holes, path, &world, &of);
            if is_mounting(&of) {
                continue;
            }
            // What one end of the exchange does not place, the other cannot show.
            let is_fitted = e.design.is_fitted(path);
            let (outline, height) = if is_fitted { space(&of) } else { (None, Nm::ZERO) };
            let designator = designators.get(path).map(ToString::to_string);
            out.board.parts.push(Part {
                tag: Tag::new(path.to_string()),
                designator: designator.unwrap_or_else(|| path.to_string()),
                package: of.footprint.name.clone(),
                number: self.bought(path).map_or_else(String::new, |b| b.mpn),
                station: station(&world),
                outline,
                height,
            });
        }
        out.board.parts.retain(|p| p.outline.is_some());
        self.limits(&mut out);
        out
    }

    fn limits(&self, out: &mut Mechanical) {
        let e = self.elaborated();
        let board = &self.layout().board;
        let Some((design, statements)) = self.design().zip(self.board_statements()) else {
            return;
        };
        let program = &self.checked().checked.program;
        out.outline = statements.outline(program, design);
        let mut push = |name: String, stated: &StatedFact, limit: Limit| {
            out.limits.insert(name, stated.clone());
            out.board.limits.push(limit);
        };
        for (index, spec) in e.layout.keepins.iter().enumerate() {
            let Some(stated) = statements.keepin(program, design, index) else {
                continue;
            };
            let area = placed_shape(&spec.shape, &spec.instance, &board.placements);
            for side in [Side::Top, Side::Bottom] {
                let of = if side.is_bottom() { "bottom" } else { "top" };
                for (i, area) in Contour::of(&area).into_iter().enumerate() {
                    let name = tagged(&stated, of, i);
                    // Parts may stand there, so it is no area to stay inside of but one that begins at the height.
                    let limit = Limit {
                        tag: Tag::new(name.clone()),
                        inside: false,
                        of: Subject::Parts,
                        side: Some(side),
                        area,
                        height: Some(spec.height),
                    };
                    push(name, &stated, limit);
                }
            }
        }
        for (index, spec) in e.layout.keepouts.iter().enumerate() {
            let Some(stated) = statements.keepout(program, design, index) else {
                continue;
            };
            let area = placed_shape(&spec.shape, &spec.instance, &board.placements);
            let has = |layer: ZoneLayer| spec.layers.contains(&layer);
            let faces = match (has(ZoneLayer::Top), has(ZoneLayer::Bottom)) {
                (true, false) => Some(Side::Top),
                (false, true) => Some(Side::Bottom),
                _ => None,
            };
            let kinds = [
                (spec.copper, "copper", Subject::Copper, faces),
                (spec.vias, "vias", Subject::Vias, None),
                (spec.parts, "parts", Subject::Parts, faces),
            ];
            for (_, word, of, side) in kinds.into_iter().filter(|(is, ..)| *is) {
                for (i, area) in Contour::of(&area).into_iter().enumerate() {
                    let name = tagged(&stated, word, i);
                    let limit = Limit {
                        tag: Tag::new(name.clone()),
                        inside: false,
                        of,
                        side,
                        area,
                        height: None,
                    };
                    push(name, &stated, limit);
                }
            }
        }
    }
}

/// `antenna/copper`: the statement and what of it; with a number for the further parts of an area in several.
fn tagged(stated: &StatedFact, of: &str, part: usize) -> String {
    let scope = if stated.instance.is_empty() {
        String::new()
    } else {
        format!("{}#", stated.instance)
    };
    let more = if part == 0 {
        String::new()
    } else {
        format!("/{}", part + 1)
    };
    format!("{scope}{}/{of}{more}", stated.fact)
}

fn station(world: &WorldPlacement) -> Station {
    let at = world.frame.translation;
    Station {
        at: Point2::new(at.x, at.y),
        rot: world.frame.rotation.normalized(),
        side: world.side,
    }
}

/// Whether a part is nothing but its holes, plated or not.
fn is_mounting(of: &PartFootprint) -> bool {
    let footprint = &of.footprint;
    let is_bare = footprint.body.bounds().is_none();
    is_bare && !footprint.pads.is_empty() && footprint.pads.iter().all(|p| p.drill().is_some())
}

/// The holes of a part, but not its vias. The one of a mounting hole has the name of the part, so that the other side
/// can move it.
fn holes(out: &mut Vec<Hole>, path: &Path, world: &WorldPlacement, of: &PartFootprint) {
    let footprint = &of.footprint;
    let is_mounting = is_mounting(of);
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for pad in footprint.pads.iter().filter(|p| p.drill().is_some()) {
        let points: Option<Vec<Point2>> = pad
            .drill_outline()
            .into_iter()
            .map(|p| world.frame.apply_point(p))
            .collect();
        let Some(points) = points else { continue };
        let ring = match pad.drill() {
            // Exact, not found again from its chords.
            Some(drill) if drill.size.0 == drill.size.1 => match world.frame.apply_point(pad.center) {
                Some(center) => Ring::circle(center, drill.size.0),
                None => continue,
            },
            _ => Ring::of(&points),
        };
        let base = if is_mounting {
            path.to_string()
        } else {
            format!("{path}.{}", pad.number)
        };
        let count = seen.entry(base.clone()).or_default();
        *count += 1;
        let name = if *count == 1 {
            base
        } else {
            format!("{base}/{count}")
        };
        out.push(Hole {
            tag: Tag::new(name),
            ring,
            plated: matches!(pad.kind, PadKind::Plated(_)),
            part: Some(path.to_string()),
            is_mounting,
        });
    }
}

/// The box of a part: that of its body, or its courtyard where it has none.
fn space(of: &PartFootprint) -> (Option<Ring>, Nm) {
    let footprint = &of.footprint;
    let (bounds, height) = match footprint.body.bounds() {
        Some((lo, hi)) => (
            Bounds {
                min: Point2::new(lo[0], lo[1]),
                max: Point2::new(hi[0], hi[1]),
            },
            hi[2].max(Nm::ZERO),
        ),
        None => (footprint.courtyard_bounds(), Nm::ZERO),
    };
    let has_area = bounds.min.x < bounds.max.x && bounds.min.y < bounds.max.y;
    (has_area.then(|| Ring::of(&bounds.corners())), height)
}
