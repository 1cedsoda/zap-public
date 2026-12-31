//! The populated board as an [`Assembly`]: the bare board ([`crate::step::slab`]) and every placed part whose
//! footprint has a 3D body, one product per distinct body.
//!
//! Frame: millimeters, `x`/`y` as on the flat board, the bottom face of the board (of its first region) at `z = 0`, `+z`
//! up out of the top side. A top part's frame sits on the top face; a bottom part is turned half a turn about its `y`
//! axis onto the bottom face, which is the footprint's mirror followed by `z -> -z` and keeps the frame right-handed.
//! On a folded board both go with the flat part they are on.

use std::collections::BTreeMap;

use zap_base::color::Rgba;
use zap_base::diag::{Diagnostic, Span};
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, Vec2};
use zap_base::world::ContentHash;
use zap_geom::board::{Board, Footprints};
use zap_geom::cad::PlacedModel;
use zap_geom::footprint::{Axis, Body3d, BodyPart, Solid};
use zap_geom::stack::{FoldState, Folded};
use zap_model::{Design, Designators, Path};

use crate::gerber::bom::{BomSupplier, bought_as, named_part};
use crate::step::brep;
use crate::step::brep::{P3, Profile};
use crate::step::codes;
use crate::step::mesh;
use crate::step::slab;
use crate::step::write::{Assembly, Body, Color, Occurrence, Pose, Product};

/// What the STEP export reads.
#[derive(Clone, Copy, Debug)]
pub struct StepInput<'a> {
    /// The project name: the root product, `<name>-pcb` the board's.
    pub name: &'a str,
    pub design: &'a Design,
    /// The laid-out board (outline, stackup, placements, vias).
    pub board: &'a Board,
    pub footprints: &'a Footprints,
    /// Reference designators name the part occurrences; without them, the instance paths do.
    pub designators: Option<&'a Designators>,
    /// How far the bends of a flexible board are closed.
    /// What the parts are bought as, which names their products; without it, what the design names.
    pub supply: Option<&'a dyn BomSupplier>,
    pub fold: &'a FoldState,
}

/// A unit vector's length for the `x` axis of a turned part: one meter in nanometers, so a rounded
/// rotation is off by less than a nanometer per meter.
pub(super) const UNIT: i64 = 1_000_000_000;

pub(super) fn color(c: zap_base::color::Rgba) -> Color {
    Color {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

/// The parts in path order with their world placement; unplaced parts are left out.
fn parts<'a>(
    input: &StepInput<'a>,
) -> Vec<(
    Path,
    zap_geom::board::WorldPlacement,
    zap_geom::board::PartFootprint,
)> {
    let mut out: Vec<_> = input
        .design
        .instances()
        .iter()
        .filter(|(path, _)| input.design.is_on_board(path) && input.design.is_fitted(path))
        .filter_map(|(path, _)| {
            let world = input.board.placements.world(path)?;
            Some((
                path.clone(),
                world,
                zap_geom::board::resolve(input.design, path, input.footprints),
            ))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Whether a solid stands askew. A plane that is tilted by rounding its corners is none any more, so such a solid is
/// written in its own frame and its occurrence is turned.
fn askew(solid: &Solid) -> Option<&zap_geom::cad::Pose> {
    match solid {
        Solid::Swept { pose, .. } | Solid::Cylinder { pose, .. } if !pose.is_upright() => Some(pose),
        _ => None,
    }
}

/// One body solid as a B-rep in the footprint frame, an askew one in its own; `None` for a degenerate one.
pub(crate) fn solid(solid: &Solid) -> Option<brep::Brep> {
    let own = zap_geom::cad::Pose::default();
    let upright = |pose: &zap_geom::cad::Pose| if pose.is_upright() { *pose } else { own };
    let place = |pose: &zap_geom::cad::Pose, p: Point2, z: Nm| pose.apply([p.x, p.y, z]).map(|v| v.0);
    match solid {
        Solid::Box { min, max } => {
            let ring = vec![
                [min[0].0, min[1].0, min[2].0],
                [max[0].0, min[1].0, min[2].0],
                [max[0].0, max[1].0, min[2].0],
                [min[0].0, max[1].0, min[2].0],
            ];
            brep::extrude(&Profile::Polygon(ring), &[], [0, 0, max[2].0 - min[2].0])
        }
        Solid::Swept {
            outer,
            holes,
            from,
            to,
            pose,
        } => {
            let pose = upright(pose);
            let ring = |points: &[Point2]| {
                Profile::Polygon(points.iter().map(|p| place(&pose, *p, *from)).collect())
            };
            let holes: Vec<Profile> = holes.iter().map(|h| ring(h)).collect();
            let along = brep::sub(
                place(&pose, Point2::ORIGIN, *to),
                place(&pose, Point2::ORIGIN, *from),
            );
            brep::extrude(&ring(outer), &holes, along)
        }
        Solid::Cylinder {
            center,
            radius,
            from,
            to,
            pose,
        } => {
            let pose = upright(pose);
            let (a, end) = (place(&pose, *center, *from), place(&pose, *center, *to));
            let round = Profile::Round {
                a,
                b: a,
                radius: radius.0,
            };
            brep::extrude(&round, &[], brep::sub(end, a))
        }
        Solid::Prism {
            axis,
            profile,
            from,
            to,
        } => {
            let map = |u: Nm, v: Nm, w: Nm| -> P3 {
                match axis {
                    Axis::X => [w.0, u.0, v.0],
                    Axis::Y => [u.0, w.0, v.0],
                    Axis::Z => [u.0, v.0, w.0],
                }
            };
            let ring: Vec<P3> = profile.iter().map(|p| map(p.x, p.y, *from)).collect();
            let d = map(Nm::ZERO, Nm::ZERO, Nm(to.0 - from.0));
            brep::extrude(&Profile::Polygon(ring), &[], d)
        }
    }
}

/// A pose as an origin and two axes.
fn frame_of(pose: &zap_geom::cad::Pose) -> Pose {
    let m = pose.matrix();
    let axis = |k: usize| core::array::from_fn(|r| round_f64_to_i64(m[r][k] * UNIT as f64).unwrap_or(0));
    Pose {
        origin: pose.at.map(|v| v.0),
        z: axis(2),
        x: axis(0),
    }
}

/// The bodies written so far, each once.
struct Products<'a> {
    assembly: Assembly,
    diagnostics: Vec<Diagnostic>,
    by_body: BTreeMap<(String, Vec<&'a BodyPart>), usize>,
    /// An imported model lies in the coordinates of its file, so every pose of it shares one product per part number.
    by_model: BTreeMap<(String, ContentHash), usize>,
    names: BTreeMap<String, usize>,
}

impl<'a> Products<'a> {
    /// Adds what an instance looks like. `frame` and `pose` both say where it stands: the frame is exact for the
    /// solids, the pose takes in the turn of a tilted solid or a model.
    fn place(
        &mut self,
        path: &Path,
        name: &str,
        reference: &str,
        body: &'a Body3d,
        frame: Pose,
        pose: zap_geom::cad::Pose,
    ) {
        let (tilted, upright): (Vec<&BodyPart>, Vec<&BodyPart>) =
            body.parts.iter().partition(|p| askew(&p.solid).is_some());
        let mut placed = Vec::new();
        if !upright.is_empty() {
            placed.push((self.solids(path, name, upright), frame));
        }
        for part in tilted {
            if let Some(own) = askew(&part.solid) {
                placed.push((self.solids(path, name, vec![part]), frame_of(&own.then(&pose))));
            }
        }
        for model in &body.models {
            if let Some(product) = self.model(path, name, model) {
                placed.push((product, frame_of(&model.pose.then(&pose))));
            }
        }
        for (k, (product, pose)) in placed.into_iter().enumerate() {
            let name = if k == 0 {
                reference.to_owned()
            } else {
                format!("{reference}-{}", k + 1)
            };
            self.assembly.occurrences.push(Occurrence { name, product, pose });
        }
    }

    fn add(&mut self, name: &str, bodies: Vec<Body>) -> usize {
        // Two bodies under one name (a part with its own height) get distinct product names.
        let seen = self.names.entry(name.to_owned()).or_insert(0);
        *seen += 1;
        let name = if *seen == 1 {
            name.to_owned()
        } else {
            format!("{name}-{seen}")
        };
        self.assembly.products.push(Product {
            name,
            bodies,
            parts: Vec::new(),
        });
        self.assembly.products.len() - 1
    }

    fn solids(&mut self, path: &Path, name: &str, parts: Vec<&'a BodyPart>) -> usize {
        let key = (name.to_owned(), parts);
        if let Some(&product) = self.by_body.get(&key) {
            return product;
        }
        let mut bodies = Vec::new();
        for (k, part) in key.1.iter().enumerate() {
            match solid(&part.solid) {
                Some(solid) => bodies.push(Body::solid(
                    format!("{name}-{}", k + 1),
                    solid,
                    color(zap_geom::board::material_color(part.material)),
                )),
                None => self.diagnostics.push(
                    Diagnostic::info(
                        codes::SOLID_SKIPPED,
                        Span::DETACHED,
                        format!(
                            "solid {} of the body of {name} has no volume; it is left out",
                            k + 1
                        ),
                    )
                    .with_path(path.to_string()),
                ),
            }
        }
        let product = self.add(name, bodies);
        self.by_body.insert(key, product);
        product
    }

    fn model(&mut self, path: &Path, name: &str, placed: &PlacedModel) -> Option<usize> {
        let key = (name.to_owned(), placed.source);
        if let Some(&product) = self.by_model.get(&key) {
            return Some(product);
        }
        let shown = |c: Option<[u8; 4]>| {
            color(c.map_or(zap_geom::board::MODEL_COLOR, |[r, g, b, a]| Rgba::new(r, g, b, a)))
        };
        let shells = mesh::shells(&placed.model);
        let bodies = shells.into_iter().enumerate().map(|(k, shell)| {
            let mut count: BTreeMap<Color, usize> = BTreeMap::new();
            let colors: Vec<Color> = shell.colors.into_iter().map(shown).collect();
            for c in &colors {
                *count.entry(*c).or_insert(0) += 1;
            }
            let most = count.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c);
            let main = most.unwrap_or_else(|| shown(None));
            let painted = colors.into_iter().enumerate().filter(|(_, c)| *c != main);
            Body {
                name: if shell.name.is_empty() {
                    format!("{name}-{}", k + 1)
                } else {
                    shell.name
                },
                solid: shell.brep,
                color: main,
                open: !shell.closed,
                painted: painted.collect(),
            }
        });
        let bodies: Vec<Body> = bodies.collect();
        if bodies.is_empty() {
            let message =
                format!("the imported 3D model of `{path}` has no face with an area; it is left out");
            let found = Diagnostic::warning(codes::MODEL_SKIPPED, Span::DETACHED, message);
            self.diagnostics.push(found.with_path(path.to_string()));
            return None;
        }
        let product = self.add(name, bodies);
        self.by_model.insert(key, product);
        Some(product)
    }
}
/// The product name of a part: the number it is bought as where the design names a part. A generic one (a resistor of some
/// value) has the body of its footprint, whatever is bought, and all that look so share that product.
fn product_name(input: &StepInput<'_>, path: &Path, footprint: &str) -> String {
    let is_named = named_part(input.design, path).is_some();
    let bought = bought_as(input.design, path, input.supply).filter(|b| is_named && !b.mpn.is_empty());
    bought.map_or_else(|| footprint.to_owned(), |b| b.mpn)
}

/// The board in the state asked for; `None` where it stays flat.
fn folded(input: &StepInput<'_>, diagnostics: &mut Vec<Diagnostic>) -> Option<Folded> {
    let stack = &input.board.regions;
    if stack.bends.is_empty() || *input.fold == FoldState::Flat {
        return None;
    }
    match stack.fold(input.fold) {
        Ok(folded) => {
            diagnostics.extend(folded.faults.iter().cloned());
            Some(folded)
        }
        Err(error) => {
            diagnostics.push(Diagnostic::error(
                codes::NOT_FOLDED,
                Span::DETACHED,
                format!("the board is written flat, it cannot be folded: {error}"),
            ));
            None
        }
    }
}

/// The board as an assembly, and what the export left out (`step.*` diagnostics).
pub fn assembly(input: &StepInput<'_>) -> (Assembly, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();
    let mut assembly = Assembly {
        name: input.name.to_owned(),
        ..Assembly::default()
    };
    let parts = parts(input);
    let folded = folded(input, &mut diagnostics);

    diagnostics.extend(slab::add(&mut assembly, input.board, &parts, folded.as_ref()));

    let mut products = Products {
        assembly,
        diagnostics,
        by_body: BTreeMap::new(),
        by_model: BTreeMap::new(),
        names: BTreeMap::new(),
    };
    for (path, world, part) in &parts {
        let name = product_name(input, path, &part.footprint.name);
        let reference = input
            .designators
            .map_or_else(|| path.to_string(), |d| d.reference(path));
        let frame = world.frame;
        let at = frame.apply_point(Point2::ORIGIN).unwrap_or(Point2::ORIGIN);
        let x = frame
            .apply_vec(Vec2::new(Nm(UNIT), Nm::ZERO))
            .unwrap_or(Vec2::new(Nm(UNIT), Nm::ZERO));
        let (low, high) = input.board.faces_at(at);
        let mut pose = if frame.mirror {
            Pose {
                origin: [at.x.0, at.y.0, low.0],
                z: [0, 0, -1],
                x: [x.x.0, x.y.0, 0],
            }
        } else {
            Pose {
                origin: [at.x.0, at.y.0, high.0],
                z: [0, 0, 1],
                x: [x.x.0, x.y.0, 0],
            }
        };
        if let Some(frame) = folded.as_ref().and_then(|f| f.frame_at(at)) {
            pose = slab::moved(&pose, &frame);
        }
        let body = &part.footprint.body;
        let stands = input.board.body_pose(folded.as_ref(), world);
        products.place(path, &name, &reference, body, pose, stands);
    }
    for fixture in &input.footprints.fixtures {
        let instance = input.design.instance(&fixture.path);
        let def = instance.map_or("", |i| i.def.split('#').next().unwrap_or(&i.def));
        let name = product_name(input, &fixture.path, def);
        let reference = match input.designators {
            Some(d) if instance.is_some_and(|i| input.design.component(&i.def).is_some_and(|c| c.part)) => {
                d.reference(&fixture.path)
            }
            _ if fixture.path.is_root() => input.name.to_owned(),
            _ => fixture.path.to_string(),
        };
        let pose = fixture.pose(input.board, folded.as_ref());
        products.place(
            &fixture.path,
            &name,
            &reference,
            &fixture.body,
            frame_of(&pose),
            pose,
        );
    }
    (products.assembly, products.diagnostics)
}
