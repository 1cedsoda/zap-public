//! Shapes of [`crate::value`] as the parts of a footprint: pads, drawings and bodies that a `package` module states.

use zap_base::num::{Angle, Nm, Point2};

use crate::cad::Pose;
use crate::footprint::geom::rounded_rect;
use crate::footprint::model::{Axis, PadShape, Solid};
use crate::value::{self, GeomError, Region};

const QUARTER: Angle = Angle(90_000_000);
/// The copper of a pad around its centre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadCopper {
    pub size: (Nm, Nm),
    pub shape: PadShape,
    /// The outline, for a shape that is no [`PadShape`] around the centre.
    pub outline: Option<Vec<Point2>>,
}

/// The shape of a pad; an area of several parts or with holes is none.
pub fn pad_copper(area: &Region) -> Result<PadCopper, GeomError> {
    if let Some((center, (w, h), radius)) = area.rounded_rect()
        && center == Point2::ORIGIN
    {
        return Ok(PadCopper {
            size: (Nm(2 * w.0), Nm(2 * h.0)),
            shape: PadShape::rounded(Nm(2 * w.0.min(h.0)), radius),
            outline: None,
        });
    }
    let bounds = area.bbox()?;
    Ok(PadCopper {
        size: (
            Nm(bounds.max.x.0 - bounds.min.x.0),
            Nm(bounds.max.y.0 - bounds.min.y.0),
        ),
        shape: PadShape::Rect,
        outline: Some(polygon(area)?),
    })
}

/// The one outline of an area, counterclockwise, in chords. Round corners get the four chords per quarter that pads have.
pub fn polygon(area: &Region) -> Result<Vec<Point2>, GeomError> {
    if let Some((center, (w, h), radius)) = area.rounded_rect() {
        return Ok(rounded_rect(center, w, h, radius));
    }
    let [outline] = area.outlines() else {
        return Err(GeomError::no_area());
    };
    let mut points = outline.flatten()?;
    points.pop();
    Ok(points)
}

/// How an extrusion along z has to be turned, and between which ends it runs, to be one along `axis` with its area in the
/// plane that [`Axis`] names.
pub(crate) fn standing(axis: Axis, (from, to): (Nm, Nm)) -> (Pose, (Nm, Nm)) {
    let turned = |rot| Pose {
        at: [Nm::ZERO; 3],
        rot,
    };
    match axis {
        Axis::X => (turned([QUARTER, Angle::ZERO, QUARTER]), (from, to)),
        // Up points along -y then.
        Axis::Y => (
            turned([QUARTER, Angle::ZERO, Angle::ZERO]),
            (Nm(-to.0), Nm(-from.0)),
        ),
        Axis::Z => (Pose::default(), (from, to)),
    }
}
/// The solids of a body.
pub fn solids(of: &value::Solid) -> Result<Vec<Solid>, GeomError> {
    let prism = |axis, area: &Region, from: Nm, to: Nm| {
        if let Some((center, radius)) = area.as_circle() {
            let (pose, (from, to)) = standing(axis, (from, to));
            return Ok(vec![Solid::Cylinder {
                center,
                radius,
                from,
                to,
                pose,
            }]);
        }
        let profile = polygon(area)?;
        Ok(vec![Solid::Prism {
            axis,
            profile,
            from,
            to,
        }])
    };
    match of {
        value::Solid::Cuboid(a, b) => Ok(vec![Solid::cuboid([a.0, a.1, a.2], [b.0, b.1, b.2])]),
        value::Solid::Extrude(area, low, high) => prism(Axis::Z, area, *low, *high),
        value::Solid::Prism(value::Axis::X, area, from, to) => prism(Axis::X, area, *from, *to),
        value::Solid::Prism(value::Axis::Y, area, from, to) => prism(Axis::Y, area, *from, *to),
        value::Solid::All(parts) => {
            let parts = parts.iter().map(solids).collect::<Result<Vec<_>, _>>()?;
            Ok(parts.concat())
        }
        // What a CAD kernel reads comes with the bodies of the board ([`crate::mech`]).
        value::Solid::Model { .. } => Ok(Vec::new()),
    }
}
