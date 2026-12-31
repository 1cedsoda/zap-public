//! Bodies that a design states (spec section 14.4): solids and imported models with a material and a pose, on a
//! part or as a mechanical module of its own (an enclosure).
//!
//! What a design states names an imported file by its path and content ([`ModelFile`]). [`Mechanics::resolve`] joins it
//! with the models that the application imported ([`Models`]); a file without one is left out, and whoever ran the
//! import says why.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_model::Path;

use crate::board::Board;
use crate::cad::{Model, PlacedModel, Pose};
use crate::footprint::{Axis, Body3d, Material, Solid, standing};
use crate::stack::Folded;
use crate::value::{self, GeomError, ModelFile};

pub mod device;
pub mod exchange;
pub mod meet;

#[cfg(test)]
mod tests;

/// The imported files, each with the key it is cached by ([`crate::cad::key`]).
pub type Models = BTreeMap<ModelFile, (zap_base::world::ContentHash, Arc<Model>)>;

/// One `body(..)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatedBody {
    pub solid: value::Solid,
    pub material: Material,
    pub pose: Pose,
    pub span: Span,
}

/// The bodies of an instance that is no part on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixture {
    /// The instance that states them.
    pub path: Path,
    /// The instance whose place on the board they follow; `None` for the board itself.
    pub on: Option<Path>,
    /// From the frame of the instance into that of `on`.
    pub pose: Pose,
    pub bodies: Vec<StatedBody>,
}

/// Everything the body facet of a design states, seen from its board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mechanics {
    /// The bodies of parts, in place of the generated ones, in the frame of the part.
    pub parts: BTreeMap<Path, Vec<StatedBody>>,
    pub fixtures: Vec<Fixture>,
    /// How the boards of a device stand; none in a design that is one board.
    pub device: Option<device::Device>,
}

/// The bodies of a [`Fixture`] with their models, in the frame of `on`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixtureBody {
    pub path: Path,
    pub on: Option<Path>,
    pub body: Body3d,
}

impl FixtureBody {
    /// From the frame of the body to that of the board, whose lower face lies at z = 0. An instance that has no place
    /// on the board stands in the frame of the board, whose first region stays where it is when the board is `folded`.
    pub fn pose(&self, board: &Board, folded: Option<&Folded>) -> Pose {
        let world = self.on.as_ref().and_then(|on| board.placements.world(on));
        world.map_or_else(Pose::default, |w| board.body_pose(folded, &w))
    }
}

/// Bodies ready to be drawn and exported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolved {
    pub parts: BTreeMap<Path, Body3d>,
    pub fixtures: Vec<FixtureBody>,
}

impl Mechanics {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.fixtures.is_empty()
    }

    pub fn bodies(&self) -> impl Iterator<Item = (&Path, &StatedBody)> {
        let parts = self
            .parts
            .iter()
            .flat_map(|(path, bodies)| bodies.iter().map(move |b| (path, b)));
        let fixtures = self.fixtures.iter();
        parts.chain(fixtures.flat_map(|f| f.bodies.iter().map(move |b| (&f.path, b))))
    }

    /// The files that have to be imported, each with the first body that shows it.
    pub fn files(&self) -> BTreeMap<ModelFile, (Path, Span)> {
        let mut files = BTreeMap::new();
        for (path, body) in self.bodies() {
            let mut of = BTreeSet::new();
            body.solid.files(&mut of);
            for file in of {
                files
                    .entry(file.clone())
                    .or_insert_with(|| (path.clone(), body.span));
            }
        }
        files
    }

    pub fn resolve(&self, models: &Models) -> Result<Resolved, GeomError> {
        let mut out = Resolved::default();
        for (path, bodies) in &self.parts {
            let mut body = Body3d::default();
            for stated in bodies {
                add(&mut body, &stated.solid, stated.material, &stated.pose, models)?;
            }
            // Without its model a part keeps the generated body.
            if !body.parts.is_empty() || !body.models.is_empty() {
                out.parts.insert(path.clone(), body);
            }
        }
        for fixture in &self.fixtures {
            let mut body = Body3d::default();
            for stated in &fixture.bodies {
                let pose = stated.pose.then(&fixture.pose);
                add(&mut body, &stated.solid, stated.material, &pose, models)?;
            }
            out.fixtures.push(FixtureBody {
                path: fixture.path.clone(),
                on: fixture.on.clone(),
                body,
            });
        }
        Ok(out)
    }
}

/// The body of one solid that shows no file.
pub fn posed(solid: &value::Solid, material: Material, pose: &Pose) -> Result<Body3d, GeomError> {
    let mut body = Body3d::default();
    add(&mut body, solid, material, pose, &Models::new())?;
    Ok(body)
}
/// Adds a solid in `pose` to a body.
fn add(
    body: &mut Body3d,
    solid: &value::Solid,
    material: Material,
    pose: &Pose,
    models: &Models,
) -> Result<(), GeomError> {
    match solid {
        value::Solid::Cuboid(a, b) => {
            let (min, max) = ([a.0, a.1, a.2], [b.0, b.1, b.2]);
            if pose.is_upright() {
                let (p, q) = (pose.apply(min), pose.apply(max));
                let low = core::array::from_fn(|k| p[k].min(q[k]));
                let high = core::array::from_fn(|k| p[k].max(q[k]));
                body.push(material, Solid::cuboid(low, high));
            } else {
                let corner = Point2::new;
                let outer = vec![
                    corner(a.0, a.1),
                    corner(b.0, a.1),
                    corner(b.0, b.1),
                    corner(a.0, b.1),
                ];
                body.push(material, swept(outer, Vec::new(), (a.2, b.2), pose));
            }
        }
        value::Solid::Extrude(area, low, high) => {
            extrude(body, area, (*low, *high), material, pose)?;
        }
        value::Solid::Prism(along, area, from, to) => {
            let axis = match along {
                value::Axis::X => Axis::X,
                value::Axis::Y => Axis::Y,
            };
            let (turn, ends) = standing(axis, (*from, *to));
            extrude(body, area, ends, material, &turn.then(pose))?;
        }
        value::Solid::All(parts) => {
            for part in parts {
                add(body, part, material, pose, models)?;
            }
        }
        value::Solid::Model { file, pose: own } => {
            if let Some((source, model)) = models.get(file) {
                let placed = PlacedModel::new(*source, Arc::clone(model), own.then(pose));
                body.models.extend(placed);
            }
        }
    }
    Ok(())
}

fn swept(outer: Vec<Point2>, holes: Vec<Vec<Point2>>, (from, to): (Nm, Nm), pose: &Pose) -> Solid {
    Solid::Swept {
        outer,
        holes,
        from,
        to,
        pose: *pose,
    }
}

fn extrude(
    body: &mut Body3d,
    area: &value::Region,
    ends: (Nm, Nm),
    material: Material,
    pose: &Pose,
) -> Result<(), GeomError> {
    if let Some((center, radius)) = area.as_circle() {
        let (from, to) = ends;
        let disc = Solid::Cylinder {
            center,
            radius,
            from,
            to,
            pose: *pose,
        };
        body.push(material, disc);
        return Ok(());
    }
    for polygon in area.shape()?.polygons() {
        let outer = polygon.outer().points().to_vec();
        let holes = polygon.holes().iter().map(|h| h.points().to_vec()).collect();
        body.push(material, swept(outer, holes, ends, pose));
    }
    Ok(())
}
