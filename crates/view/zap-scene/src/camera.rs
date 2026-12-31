use zap_base::num::{Angle, Nm, Point2};

#[cfg(test)]
mod tests;

/// How the scene is looked at. 2D and 3D are two cameras on the same scene (docs/11-architecture.typ,
/// "Canvas").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Camera {
    Plan(PlanCamera),
    Orbit(OrbitCamera),
}

impl Camera {
    /// A camera that shows the box `a..b` (corners in any order) with 5 % room around it in a viewport of
    /// `width` x `height` pixels: from above ([`PlanCamera::fit`]), or for `three_d` from the front right
    /// and 40° above in a 30° perspective, far enough that the whole box is in view.
    pub fn overview(a: Point2, b: Point2, width: u32, height: u32, three_d: bool) -> Camera {
        let (min_x, max_x) = (a.x.0.min(b.x.0), a.x.0.max(b.x.0));
        let (min_y, max_y) = (a.y.0.min(b.y.0), a.y.0.max(b.y.0));
        let (pad_x, pad_y) = (max_x.saturating_sub(min_x) / 20, max_y.saturating_sub(min_y) / 20);
        let lo = Point2::new(Nm(min_x.saturating_sub(pad_x)), Nm(min_y.saturating_sub(pad_y)));
        let hi = Point2::new(Nm(max_x.saturating_add(pad_x)), Nm(max_y.saturating_add(pad_y)));
        if !three_d {
            return Camera::Plan(PlanCamera::fit(lo, hi, width, height));
        }
        let span =
            hi.x.0
                .saturating_sub(lo.x.0)
                .max(hi.y.0.saturating_sub(lo.y.0))
                .max(1_000_000);
        // A 30° field of view sees about half the distance across; tilted, the box needs a little more.
        Camera::Orbit(OrbitCamera {
            target: [lo.midpoint(hi).x, lo.midpoint(hi).y, Nm::ZERO],
            distance: Nm(span.saturating_mul(3) / 2),
            azimuth: Angle(-65_000_000),
            elevation: Angle(40_000_000),
            projection: Projection::Perspective {
                fov_y: Angle(30_000_000),
            },
        })
    }
}

impl Camera {
    /// A camera as [`Camera::overview`] has it in 3D that shows all of the box `lo..hi`, however high it is.
    pub fn around(lo: [Nm; 3], hi: [Nm; 3], width: u32, height: u32) -> Camera {
        let size = [0, 1, 2].map(|k| hi[k].0.saturating_sub(lo[k].0) as f64);
        let half = zap_base::num::math::sqrt(size.iter().map(|s| s * s).sum()) / 2.0;
        // The sphere around the box touches the edges of a 30° view at this distance; a tall viewport sees less across.
        let narrow = f64::from(height.max(1)) / f64::from(width.max(1));
        let distance = half / 0.2588 * narrow.max(1.0);
        Camera::Orbit(OrbitCamera {
            target: [0, 1, 2].map(|k| Nm(lo[k].0.midpoint(hi[k].0))),
            distance: Nm((distance as i64).max(1_500_000)),
            azimuth: Angle(-65_000_000),
            elevation: Angle(40_000_000),
            projection: Projection::Perspective {
                fov_y: Angle(30_000_000),
            },
        })
    }
}
/// The 2D view from above: x to the right and y up on screen at rotation zero. Layers are drawn by z order;
/// bodies are not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlanCamera {
    /// The world point at the center of the viewport.
    pub center: Point2,
    /// Zoom as the world length one pixel covers; [`PlanCamera::new`] and [`PlanCamera::fit`] keep it at
    /// least 1 nm.
    pub nm_per_pixel: Nm,
    /// Counterclockwise rotation of the world on screen.
    pub rotation: Angle,
    /// Seen from below (bottom side): x is mirrored on screen after the rotation.
    pub mirror: bool,
}

impl PlanCamera {
    /// A camera at `center`; a zoom below 1 nm per pixel (zero, negative) becomes 1 nm.
    pub const fn new(center: Point2, nm_per_pixel: Nm) -> PlanCamera {
        PlanCamera {
            center,
            nm_per_pixel: Nm(if nm_per_pixel.0 < 1 { 1 } else { nm_per_pixel.0 }),
            rotation: Angle::ZERO,
            mirror: false,
        }
    }

    /// Centers `min..max` in a viewport of `width` x `height` pixels with the largest zoom that shows all of
    /// it, keeping rotation zero and no mirroring. The corners may come in any order.
    pub fn fit(a: Point2, b: Point2, width: u32, height: u32) -> PlanCamera {
        let min = Point2::new(a.x.min(b.x), a.y.min(b.y));
        let max = Point2::new(a.x.max(b.x), a.y.max(b.y));
        let span_x = max.x.0.saturating_sub(min.x.0);
        let span_y = max.y.0.saturating_sub(min.y.0);
        let per_x = div_ceil(span_x, i64::from(width.max(1)));
        let per_y = div_ceil(span_y, i64::from(height.max(1)));
        let center = min.midpoint(max);
        PlanCamera::new(center, Nm(per_x.max(per_y).max(1)))
    }
}

fn div_ceil(a: i64, b: i64) -> i64 {
    let q = a / b;
    if a % b > 0 { q + 1 } else { q }
}

/// The 3D view: a camera on a sphere around `target`, z up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OrbitCamera {
    pub target: [Nm; 3],
    pub distance: Nm,
    /// Direction from the target to the eye, counterclockwise from +x in the board plane. -90° with
    /// `elevation` 90° looks straight down with +y up on screen, the same picture as the plan view.
    pub azimuth: Angle,
    /// Angle of the eye above the board plane; 90° is straight above.
    pub elevation: Angle,
    pub projection: Projection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Projection {
    /// Vertical field of view.
    Perspective { fov_y: Angle },
    /// Shows at the target the height a 45° perspective camera at the same distance would show, so switching
    /// projections keeps the picture's scale.
    Orthographic,
}

/// Where a 3D view cuts the board: what lies beyond `at` along `axis` is not drawn and not picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Section {
    /// 0, 1 and 2 for x, y and z.
    pub axis: usize,
    pub at: Nm,
}
