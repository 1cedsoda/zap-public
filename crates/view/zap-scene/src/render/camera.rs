//! One camera abstraction for 2D and 3D: both become a view-projection matrix over millimeter world
//! coordinates (wgpu clip space, depth 0..1). Computed in f64, handed to the GPU as f32.
//!
//! Layers are drawn relative to the camera's anchor (the plan centre or the orbit target): the uniform
//! carries the anchor split into a high and a low `f32` and a matrix that expects anchor-relative
//! coordinates, so no large coordinate or translation is ever rounded to `f32` (see `tess::FlatVertex`).
//! Bodies use the absolute matrix; their placements are already `f32` model matrices.

use crate::{Camera, Grid, OrbitCamera, PlanCamera, Projection, Section};
use glam::{DMat4, DVec3, DVec4};
use zap_base::num::math::{cos, sin};

use crate::render::Viewport;
use crate::render::tess::split_f32;
use crate::render::units::{push_f32s, rgba_f32};

/// Bytes of the `Camera` uniform in `common.wgsl`.
pub(crate) const CAMERA_UNIFORM_SIZE: u64 = 304;

fn mm(value: zap_base::num::Nm) -> f64 {
    value.to_mm_f64()
}

fn radians(angle: zap_base::num::Angle) -> f64 {
    angle.to_radians_f64()
}

/// The point layers are drawn relative to, in mm: the plan centre, or the orbit target.
pub(crate) fn anchor(camera: &Camera) -> DVec3 {
    match camera {
        Camera::Plan(plan) => DVec3::new(mm(plan.center.x), mm(plan.center.y), 0.0),
        Camera::Orbit(orbit) => DVec3::new(mm(orbit.target[0]), mm(orbit.target[1]), mm(orbit.target[2])),
    }
}

/// The matrix for coordinates relative to [`anchor`]: `view_projection · translate(anchor)`, taken in
/// f64, where the large translations cancel before anything is rounded to `f32`.
pub(crate) fn relative_view_projection(camera: &Camera, viewport: Viewport) -> DMat4 {
    view_projection(camera, viewport) * DMat4::from_translation(anchor(camera))
}

/// Clip-space matrix for `camera` on a viewport of the given size (at least 1x1).
pub(crate) fn view_projection(camera: &Camera, viewport: Viewport) -> DMat4 {
    let width = f64::from(viewport.width.max(1));
    let height = f64::from(viewport.height.max(1));
    match camera {
        Camera::Plan(plan) => plan_matrix(plan, width, height),
        Camera::Orbit(orbit) => orbit_matrix(orbit, width / height),
    }
}

/// Direction the light travels, in world space: from over the viewer's upper left shoulder.
pub(crate) fn light_direction(camera: &Camera) -> DVec3 {
    match camera {
        Camera::Plan(_) => DVec3::new(0.0, 0.0, -1.0),
        Camera::Orbit(orbit) => {
            let frame = orbit_frame(orbit);
            (frame.forward + frame.right * 0.4 - frame.up * 0.6).normalize()
        }
    }
}

/// What one pass draws with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame<'a> {
    pub camera: &'a Camera,
    pub viewport: Viewport,
    /// Device pixels per logical pixel.
    pub pixel_ratio: f32,
    /// Colors must be linearized for the target.
    pub linearize: bool,
    /// Pick indices are drawn, not colors.
    pub pick: bool,
    pub grid: Option<&'a Grid>,
    pub mark_origin: bool,
    pub section: Option<Section>,
}

/// The uniform as `common.wgsl` declares it.
pub(crate) fn uniform_bytes(frame: &Frame<'_>) -> Vec<u8> {
    let Frame { camera, viewport, .. } = *frame;
    let mut bytes = Vec::with_capacity(CAMERA_UNIFORM_SIZE as usize);
    push_f32s(
        &mut bytes,
        &view_projection(camera, viewport).as_mat4().to_cols_array(),
    );
    push_f32s(
        &mut bytes,
        &relative_view_projection(camera, viewport)
            .as_mat4()
            .to_cols_array(),
    );
    let a = anchor(camera);
    let ((hx, lx), (hy, ly)) = (split_f32(a.x), split_f32(a.y));
    push_f32s(&mut bytes, &[hx, hy, lx, ly]);
    push_f32s(&mut bytes, &[a.z as f32, 0.0, 0.0, 0.0]);
    let light = light_direction(camera);
    push_f32s(&mut bytes, &[light.x as f32, light.y as f32, light.z as f32, 0.0]);
    for value in [u32::from(frame.linearize), u32::from(frame.pick), 0, 0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let pixel = mm_per_pixel(camera, viewport) as f32;
    let (width, height) = (viewport.width as f32, viewport.height as f32);
    push_f32s(&mut bytes, &[pixel, frame.pixel_ratio, width, height]);
    match (camera, frame.grid) {
        (Camera::Plan(plan), Some(grid)) => push_f32s(&mut bytes, &grid_floats(plan, grid, frame)),
        _ => push_f32s(&mut bytes, &[0.0; 20]),
    }
    push_f32s(&mut bytes, &section_floats(camera, frame.section));
    bytes
}

/// The plane of a section: its normal, and how far along it the cut is. No normal without one.
fn section_floats(camera: &Camera, section: Option<Section>) -> [f32; 4] {
    let mut plane = [0.0; 4];
    if let (Camera::Orbit(_), Some(section)) = (camera, section)
        && let Some(axis) = plane[..3].get_mut(section.axis)
    {
        *axis = 1.0;
        plane[3] = mm(section.at) as f32;
    }
    plane
}

/// Millimeters one pixel covers in the plane at clip `w` = 1; in perspective `w` is the distance along the
/// view, and a pixel covers in proportion to it.
pub(crate) fn mm_per_pixel(camera: &Camera, viewport: Viewport) -> f64 {
    let height = f64::from(viewport.height.max(1));
    match camera {
        Camera::Plan(plan) => mm(plan.nm_per_pixel).max(1e-6),
        Camera::Orbit(orbit) => {
            let (half_angle, distance) = match orbit.projection {
                Projection::Perspective { fov_y } => (clamped_fov(fov_y) / 2.0, 1.0),
                Projection::Orthographic => (core::f64::consts::PI / 8.0, mm(orbit.distance).max(1e-6)),
            };
            2.0 * distance * sin(half_angle) / cos(half_angle) / height
        }
    }
}

/// Logical pixels between the finest lines of a grid, at least.
const GRID_SPACING: f64 = 7.0;

/// The grid's part of the uniform. Phases are taken in integers and f64, where a step is exact however far
/// the view is from the grid's origin.
fn grid_floats(plan: &PlanCamera, grid: &Grid, frame: &Frame<'_>) -> [f32; 20] {
    let pixel = plan.nm_per_pixel.0.max(1) as f64;
    let Some(steps) = grid.steps(pixel, GRID_SPACING * f64::from(frame.pixel_ratio)) else {
        return [0.0; 20];
    };
    let apart = |a: i64, b: i64| i128::from(a) - i128::from(b);
    let x = apart(plan.center.x.0, grid.origin.x.0);
    let y = apart(plan.center.y.0, grid.origin.y.0);
    let phase = |d: i128, step: i64| (d.rem_euclid(i128::from(step)) as f64 / pixel) as f32;
    let [a, b, c] = steps.map(|s| s.0);
    // The origin on screen: `plan_matrix` in pixels. Far away is far enough.
    let angle = radians(plan.rotation);
    let (s, co) = (sin(angle), cos(angle));
    let mirror = if plan.mirror { -1.0 } else { 1.0 };
    let (dx, dy) = (-(x as f64) / pixel, -(y as f64) / pixel);
    let far = |v: f64| v.clamp(-1e5, 1e5) as f32;
    let origin_x = f64::from(frame.viewport.width) / 2.0 + mirror * (co * dx - s * dy);
    let origin_y = f64::from(frame.viewport.height) / 2.0 - (s * dx + co * dy);
    let [r, g, bl, alpha] = rgba_f32(grid.color);
    [
        (a as f64 / pixel) as f32,
        (b as f64 / pixel) as f32,
        (c as f64 / pixel) as f32,
        if grid.dots { 1.0 } else { 2.0 },
        phase(x, a),
        phase(y, a),
        phase(x, b),
        phase(y, b),
        phase(x, c),
        phase(y, c),
        far(origin_x),
        far(origin_y),
        r,
        g,
        bl,
        alpha,
        co as f32,
        s as f32,
        mirror as f32,
        f32::from(u8::from(frame.mark_origin)),
    ]
}
fn plan_matrix(plan: &PlanCamera, width: f64, height: f64) -> DMat4 {
    let mm_per_pixel = mm(plan.nm_per_pixel).max(1e-6);
    let sx = 2.0 / (width * mm_per_pixel) * if plan.mirror { -1.0 } else { 1.0 };
    let sy = 2.0 / (height * mm_per_pixel);
    let angle = radians(plan.rotation);
    let (s, c) = (sin(angle), cos(angle));
    let (cx, cy) = (mm(plan.center.x), mm(plan.center.y));
    // screen = scale * R(angle) * (p - center); z is constant, so layers never clip on depth in 2D.
    DMat4::from_cols(
        DVec4::new(sx * c, sy * s, 0.0, 0.0),
        DVec4::new(-sx * s, sy * c, 0.0, 0.0),
        DVec4::ZERO,
        DVec4::new(sx * (-c * cx + s * cy), sy * (-s * cx - c * cy), 0.5, 1.0),
    )
}

struct Pose {
    eye: DVec3,
    forward: DVec3,
    right: DVec3,
    up: DVec3,
}

fn clamped_fov(fov_y: zap_base::num::Angle) -> f64 {
    radians(fov_y).clamp(1e-3, core::f64::consts::PI - 1e-3)
}

fn orbit_frame(orbit: &OrbitCamera) -> Pose {
    let target = DVec3::new(mm(orbit.target[0]), mm(orbit.target[1]), mm(orbit.target[2]));
    let distance = mm(orbit.distance).max(1e-6);
    let (az, el) = (radians(orbit.azimuth), radians(orbit.elevation));
    let toward_eye = DVec3::new(cos(el) * cos(az), cos(el) * sin(az), sin(el));
    // The camera's own up vector: perpendicular to the view direction and defined even straight above.
    let up = DVec3::new(-sin(el) * cos(az), -sin(el) * sin(az), cos(el));
    let forward = -toward_eye;
    let right = forward.cross(up);
    Pose {
        eye: target + toward_eye * distance,
        forward,
        right,
        up,
    }
}

fn orbit_matrix(orbit: &OrbitCamera, aspect: f64) -> DMat4 {
    let frame = orbit_frame(orbit);
    let distance = mm(orbit.distance).max(1e-6);
    let view = look(&frame);
    let projection = match orbit.projection {
        Projection::Perspective { fov_y } => {
            let fov = clamped_fov(fov_y);
            perspective(fov, aspect, distance * 1e-3, distance * 1e3)
        }
        Projection::Orthographic => {
            let half_fov = core::f64::consts::PI / 8.0;
            let half_height = distance * sin(half_fov) / cos(half_fov);
            let half_width = half_height * aspect;
            orthographic(half_width, half_height, -distance * 1e3, distance * 1e3)
        }
    };
    projection * view
}

/// Right-handed view matrix: the camera looks along -z with `up` as +y.
fn look(frame: &Pose) -> DMat4 {
    let (s, u, f) = (frame.right, frame.up, frame.forward);
    DMat4::from_cols(
        DVec4::new(s.x, u.x, -f.x, 0.0),
        DVec4::new(s.y, u.y, -f.y, 0.0),
        DVec4::new(s.z, u.z, -f.z, 0.0),
        DVec4::new(-s.dot(frame.eye), -u.dot(frame.eye), f.dot(frame.eye), 1.0),
    )
}

/// Right-handed perspective with depth 0 at `near` and 1 at `far`.
fn perspective(fov_y: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    let h = cos(fov_y / 2.0) / sin(fov_y / 2.0);
    let w = h / aspect;
    let r = far / (near - far);
    DMat4::from_cols(
        DVec4::new(w, 0.0, 0.0, 0.0),
        DVec4::new(0.0, h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, r, -1.0),
        DVec4::new(0.0, 0.0, r * near, 0.0),
    )
}

/// Right-handed symmetric orthographic projection with depth 0 at `near` and 1 at `far`.
fn orthographic(half_width: f64, half_height: f64, near: f64, far: f64) -> DMat4 {
    let r = 1.0 / (near - far);
    DMat4::from_cols(
        DVec4::new(1.0 / half_width, 0.0, 0.0, 0.0),
        DVec4::new(0.0, 1.0 / half_height, 0.0, 0.0),
        DVec4::new(0.0, 0.0, r, 0.0),
        DVec4::new(0.0, 0.0, r * near, 1.0),
    )
}

#[cfg(test)]
mod tests;
