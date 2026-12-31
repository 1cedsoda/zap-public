//! Solids: boxes, extruded areas over the plane z = 0 and the shapes of imported files.

use zap_base::abi;
use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_base::world::{ContentHash, RootedPath};

use crate::cad::Pose;

use super::{Axis, GeomError, Motion, Region, checked};

pub type Point3 = (Nm, Nm, Nm);

/// An imported file: where it is and what is in it, so that a changed file is another value.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModelFile {
    pub path: RootedPath,
    pub content: ContentHash,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Solid {
    /// Between its least and its greatest corner.
    Cuboid(Point3, Point3),
    /// An area from one height up to another.
    Extrude(Region, Nm, Nm),
    /// The shape in a STEP file, which only a CAD kernel can read ([`crate::cad`]).
    Model { file: ModelFile, pose: Pose },
    /// An area across the x axis, in the plane (y, z), or across the y axis, in (x, z), from one place on the axis to
    /// another.
    Prism(Axis, Region, Nm, Nm),
    /// All of them.
    All(Vec<Solid>),
}

impl Solid {
    /// Between two opposite corners, in any order.
    pub fn cuboid(a: Point3, b: Point3) -> Result<Solid, GeomError> {
        let low = (a.0.min(b.0), a.1.min(b.1), a.2.min(b.2));
        let high = (a.0.max(b.0), a.1.max(b.1), a.2.max(b.2));
        if low.0 == high.0 || low.1 == high.1 || low.2 == high.2 {
            return Err(GeomError::not_positive());
        }
        for (x, y, z) in [low, high] {
            checked(Point2::new(x, y))?;
            checked(Point2::new(z, z))?;
        }
        Ok(Solid::Cuboid(low, high))
    }

    /// From z = 0 up, for a negative height down.
    pub fn extrude(area: Region, height: Nm) -> Result<Solid, GeomError> {
        Solid::between(area, Nm::ZERO.min(height), Nm::ZERO.max(height))
    }

    pub fn between(area: Region, low: Nm, high: Nm) -> Result<Solid, GeomError> {
        if low >= high {
            return Err(GeomError::not_positive());
        }
        if area.is_empty() {
            return Err(GeomError::no_area());
        }
        checked(Point2::new(low, high))?;
        Ok(Solid::Extrude(area, low, high))
    }

    /// Swept along an axis of the plane, between two places on it in any order.
    pub fn prism(along: Axis, area: Region, from: Nm, to: Nm) -> Result<Solid, GeomError> {
        match Solid::between(area, from.min(to), from.max(to))? {
            Solid::Extrude(area, from, to) => Ok(Solid::Prism(along, area, from, to)),
            other => Ok(other),
        }
    }

    /// Moves it up, by a negative amount down.
    pub fn raised(&self, by: Nm) -> Result<Solid, GeomError> {
        let up = |z: Nm| z.checked_add(by).ok_or_else(GeomError::out_of_range);
        Ok(match self {
            Solid::Cuboid(a, b) => return Solid::cuboid((a.0, a.1, up(a.2)?), (b.0, b.1, up(b.2)?)),
            Solid::Extrude(area, low, high) => return Solid::between(area.clone(), up(*low)?, up(*high)?),
            Solid::Prism(along, area, from, to) => {
                let area = area.map(&Motion::Translate(Vec2::new(Nm::ZERO, by)))?;
                Solid::Prism(*along, area, *from, *to)
            }
            Solid::All(parts) => Solid::All(parts.iter().map(|s| s.raised(by)).collect::<Result<_, _>>()?),
            Solid::Model { file, pose } => {
                let [x, y, z] = pose.at;
                Solid::Model {
                    file: file.clone(),
                    pose: Pose {
                        at: [x, y, up(z)?],
                        rot: pose.rot,
                    },
                }
            }
        })
    }

    /// Both together.
    pub fn and(self, other: Solid) -> Solid {
        let parts = |s| match s {
            Solid::All(parts) => parts,
            s => vec![s],
        };
        let mut all = parts(self);
        all.extend(parts(other));
        Solid::All(all)
    }

    /// Moves it in the plane.
    pub fn map(&self, motion: &Motion) -> Result<Solid, GeomError> {
        Ok(match self {
            Solid::Cuboid(a, b) => {
                let (p, q) = (Point2::new(a.0, a.1), Point2::new(b.0, b.1));
                if motion.is_exact() {
                    let (p, q) = (motion.point(p)?, motion.point(q)?);
                    return Solid::cuboid((p.x, p.y, a.2), (q.x, q.y, b.2));
                }
                let base = [p, Point2::new(q.x, p.y), q, Point2::new(p.x, q.y)];
                Solid::Extrude(Region::polygon(&base)?.map(motion)?, a.2, b.2)
            }
            Solid::Extrude(area, low, high) => Solid::Extrude(area.map(motion)?, *low, *high),
            Solid::Prism(along, area, from, to) => swept(*along, area, (*from, *to), motion)?,
            Solid::All(parts) => Solid::All(parts.iter().map(|s| s.map(motion)).collect::<Result<_, _>>()?),
            Solid::Model { file, pose } => {
                let origin = Point2::new(Nm::ZERO, Nm::ZERO);
                let turn = match motion {
                    Motion::Translate(_) => Angle::ZERO,
                    Motion::Rotate { turn, .. } => turn.angle(),
                    Motion::Mirror(_) => return Err(GeomError::model_mirrored()),
                };
                let at = motion.point(origin)?;
                let by = Pose {
                    at: [at.x, at.y, Nm::ZERO],
                    rot: [Angle::ZERO, Angle::ZERO, turn],
                };
                Solid::Model {
                    file: file.clone(),
                    pose: pose.then(&by),
                }
            }
        })
    }

    /// Adds every imported file it shows.
    pub fn files<'a>(&'a self, to: &mut std::collections::BTreeSet<&'a ModelFile>) {
        match self {
            Solid::Cuboid(..) | Solid::Extrude(..) | Solid::Prism(..) => {}
            Solid::All(parts) => parts.iter().for_each(|p| p.files(to)),
            Solid::Model { file, .. } => {
                to.insert(file);
            }
        }
    }
}

/// A prism along x or y after a motion of the plane that maps the axes onto axes.
fn swept(along: Axis, area: &Region, (from, to): (Nm, Nm), motion: &Motion) -> Result<Solid, GeomError> {
    if !motion.is_exact() {
        return Err(GeomError::tilted());
    }
    // The ends of the sweep, and the place `1` across it, tell where axis and profile go.
    let place = |on: Nm, across: Nm| match along {
        Axis::X => Point2::new(on, across),
        Axis::Y => Point2::new(across, on),
    };
    let (a, b) = (
        motion.point(place(from, Nm::ZERO))?,
        motion.point(place(to, Nm::ZERO))?,
    );
    let side = motion.point(place(from, Nm(1)))?;
    let (along, ends, zero, one) = if a.y == b.y {
        (Axis::X, (a.x, b.x), a.y, side.y)
    } else {
        (Axis::Y, (a.y, b.y), a.x, side.x)
    };
    let mut area = area.clone();
    if one < zero {
        area = area.map(&Motion::Mirror(Axis::Y))?;
    }
    let area = area.map(&Motion::Translate(Vec2::new(zero, Nm::ZERO)))?;
    Solid::prism(along, area, ends.0, ends.1)
}

/// A precompiled module computes with coordinates; an imported model has none for it.
impl TryFrom<&Solid> for abi::Solid {
    type Error = GeomError;
    fn try_from(solid: &Solid) -> Result<abi::Solid, GeomError> {
        Ok(match solid {
            Solid::Cuboid(a, b) => abi::Solid::Cuboid(*a, *b),
            Solid::Extrude(area, low, high) => abi::Solid::Extrude(area.into(), *low, *high),
            Solid::Prism(along, area, from, to) => {
                let along = match along {
                    Axis::X => abi::Along::X,
                    Axis::Y => abi::Along::Y,
                };
                abi::Solid::Prism(along, area.into(), *from, *to)
            }
            Solid::All(parts) => {
                abi::Solid::All(parts.iter().map(abi::Solid::try_from).collect::<Result<_, _>>()?)
            }
            Solid::Model { .. } => return Err(GeomError::model_without_coordinates()),
        })
    }
}

impl TryFrom<&abi::Solid> for Solid {
    type Error = GeomError;
    fn try_from(solid: &abi::Solid) -> Result<Solid, GeomError> {
        match solid {
            abi::Solid::Cuboid(a, b) => Solid::cuboid(*a, *b),
            abi::Solid::Extrude(area, low, high) => Solid::between(area.try_into()?, *low, *high),
            abi::Solid::Prism(along, area, from, to) => {
                let along = match along {
                    abi::Along::X => Axis::X,
                    abi::Along::Y => Axis::Y,
                };
                Solid::prism(along, area.try_into()?, *from, *to)
            }
            abi::Solid::All(parts) => Ok(Solid::All(
                parts.iter().map(Solid::try_from).collect::<Result<_, _>>()?,
            )),
        }
    }
}
