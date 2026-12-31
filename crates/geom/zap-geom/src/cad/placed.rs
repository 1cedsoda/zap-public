use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, math};
use zap_base::world::ContentHash;

use crate::cad::{Model, bounds};

/// Where a model sits: turned about x, then y, then z (axes that do not turn along), then moved. The order of
/// the scene's `Transform3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pose {
    pub at: [Nm; 3],
    pub rot: [Angle; 3],
}

impl Pose {
    /// `p` turned and moved; exact for multiples of 90°, else rounded once per axis. Saturates far outside
    /// [`crate::cad::MAX_COORDINATE`].
    pub fn apply(&self, p: [Nm; 3]) -> [Nm; 3] {
        let [x, y, z] = p;
        let (y, z) = turn(self.rot[0], y, z);
        let (z, x) = turn(self.rot[1], z, x);
        let (x, y) = turn(self.rot[2], x, y);
        let [ax, ay, az] = self.at;
        [
            Nm(x.0.saturating_add(ax.0)),
            Nm(y.0.saturating_add(ay.0)),
            Nm(z.0.saturating_add(az.0)),
        ]
    }

    /// The pose of a turn, given by the rows of its matrix, and a move.
    pub fn of(turn: &[[f64; 3]; 3], at: [Nm; 3]) -> Pose {
        Pose {
            at,
            rot: angles(turn),
        }
    }
    /// Whether the axes only trade places: a box stays a box along the axes.
    pub fn is_upright(&self) -> bool {
        self.rot.iter().all(|a| a.0 % 90_000_000 == 0)
    }

    /// This pose seen from outside a frame that itself sits at `outer`. The angles are rounded to microdegrees, which
    /// moves a point 100 mm away by less than 2 nm.
    pub fn then(&self, outer: &Pose) -> Pose {
        Pose {
            at: outer.apply(self.at),
            rot: angles(&product(&outer.matrix(), &self.matrix())),
        }
    }

    /// The pose that undoes this one.
    pub fn inverse(&self) -> Pose {
        let m = self.matrix();
        let back = Pose {
            at: [Nm::ZERO; 3],
            rot: angles(&core::array::from_fn(|r| core::array::from_fn(|c| m[c][r]))),
        };
        Pose {
            at: back.apply(self.at).map(|v| Nm(v.0.saturating_neg())),
            ..back
        }
    }

    /// The turn as a matrix, by rows.
    pub fn matrix(&self) -> [[f64; 3]; 3] {
        let [(sx, cx), (sy, cy), (sz, cz)] = self.rot.map(sin_cos);
        [
            [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
            [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
            [-sy, cy * sx, cy * cx],
        ]
    }
}

/// Sine and cosine, exact for quarter turns.
fn sin_cos(angle: Angle) -> (f64, f64) {
    match angle.normalized().0 {
        0 => (0.0, 1.0),
        90_000_000 => (1.0, 0.0),
        180_000_000 => (0.0, -1.0),
        270_000_000 => (-1.0, 0.0),
        _ => math::sin_cos(angle.to_radians_f64()),
    }
}

type Matrix = [[f64; 3]; 3];

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    core::array::from_fn(|r| core::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

/// The angles about x, y and z of a turn.
fn angles(m: &Matrix) -> [Angle; 3] {
    let flat = math::hypot(m[2][1], m[2][2]);
    let y = math::atan2(-m[2][0], flat);
    // Turned a quarter about y, the x and z axes coincide: x takes the whole turn.
    let (x, z) = if flat < 1e-9 {
        let sign = if y > 0.0 { 1.0 } else { -1.0 };
        (math::atan2(sign * m[0][1], m[1][1]), 0.0)
    } else {
        (math::atan2(m[2][1], m[2][2]), math::atan2(m[1][0], m[0][0]))
    };
    [x, y, z].map(|a| {
        let micro = round_f64_to_i64(a * (180.0 / core::f64::consts::PI) * 1e6);
        Angle(micro.unwrap_or(0)).normalized()
    })
}
/// `(u, v)` turned counterclockwise by `angle`.
fn turn(angle: Angle, u: Nm, v: Nm) -> (Nm, Nm) {
    match angle.normalized().0 {
        0 => (u, v),
        90_000_000 => (Nm(-v.0), u),
        180_000_000 => (Nm(-u.0), Nm(-v.0)),
        270_000_000 => (v, Nm(-u.0)),
        _ => {
            let (sin, cos) = math::sin_cos(angle.to_radians_f64());
            let (a, b) = (u.0 as f64, v.0 as f64);
            let round = |w: f64| Nm(round_f64_to_i64(w).unwrap_or(0));
            (round(a * cos - b * sin), round(a * sin + b * cos))
        }
    }
}

/// An imported model as part of a body: shared, not copied, and compared by where it came from.
#[derive(Clone, Debug)]
pub struct PlacedModel {
    /// The cache key of the model ([`crate::cad::key`]): equal sources have equal models.
    pub source: ContentHash,
    pub model: Arc<Model>,
    /// From the file's coordinates to the footprint's.
    pub pose: Pose,
    bounds: ([Nm; 3], [Nm; 3]),
}

impl PlacedModel {
    /// `None` for a model without a vertex.
    pub fn new(source: ContentHash, model: Arc<Model>, pose: Pose) -> Option<PlacedModel> {
        let bounds = bounds(model.vertices().map(|p| pose.apply(p)))?;
        Some(PlacedModel {
            source,
            model,
            pose,
            bounds,
        })
    }

    /// The box around the placed model, as `(min, max)`.
    pub fn bounds(&self) -> ([Nm; 3], [Nm; 3]) {
        self.bounds
    }
}

impl PartialEq for PlacedModel {
    fn eq(&self, other: &PlacedModel) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for PlacedModel {}

impl PartialOrd for PlacedModel {
    fn partial_cmp(&self, other: &PlacedModel) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PlacedModel {
    fn cmp(&self, other: &PlacedModel) -> Ordering {
        (self.source, self.pose).cmp(&(other.source, other.pose))
    }
}

impl Hash for PlacedModel {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.source, self.pose).hash(state);
    }
}
