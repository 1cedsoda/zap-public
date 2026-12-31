//! The 3D camera of a canvas: fitted to the scene, turned by dragging, moved closer by scrolling.

use zap_base::num::math::sin_cos;
use zap_base::num::{Angle, Nm};
use zap_scene::{OrbitCamera, Projection, Scene};

const DEG: i64 = 1_000_000;

/// Looks at the middle of everything from the front left, 40° above the board, at a distance that shows
/// all of it in a 45° field of view.
pub fn fit(scene: &Scene) -> OrbitCamera {
    fit_from(scene, Angle(-60 * DEG), Angle(40 * DEG))
}

fn fit_from(scene: &Scene, azimuth: Angle, elevation: Angle) -> OrbitCamera {
    let flat = scene
        .bounds_2d()
        .map(|(min, max)| ([min.x, min.y, Nm::ZERO], [max.x, max.y, Nm::ZERO]));
    let around = |(a, b): ([Nm; 3], [Nm; 3]), (c, d): ([Nm; 3], [Nm; 3])| {
        (
            [0, 1, 2].map(|k| a[k].min(c[k])),
            [0, 1, 2].map(|k| b[k].max(d[k])),
        )
    };
    let (target, distance) = match flat.into_iter().chain(scene.bounds_3d()).reduce(around) {
        Some((lo, hi)) => {
            let size = [0, 1, 2].map(|k| hi[k].0.saturating_sub(lo[k].0));
            // About 1.5 times the span fills a 45° view with some margin; what is high needs more.
            let span = size[0].max(size[1]).max(1_000_000);
            (
                [0, 1, 2].map(|k| Nm(lo[k].0.midpoint(hi[k].0))),
                (span.saturating_mul(3) / 2).max(reach(size, azimuth, elevation)),
            )
        }
        None => ([Nm::ZERO; 3], 75_000_000),
    };
    OrbitCamera {
        target,
        distance: Nm(distance),
        azimuth,
        elevation,
        projection: Projection::Perspective {
            fov_y: Angle(45 * DEG),
        },
    }
}

/// How far from the middle of a box of this `size` a square 45° view has all its corners in sight.
fn reach(size: [i64; 3], azimuth: Angle, elevation: Angle) -> i64 {
    // 1 / tan(22.5°), and a little air.
    const PER_SIDE: f64 = 2.414_213_562 * 1.05;
    let half = size.map(|s| s as f64 / 2.0);
    let (sin, cos) = sin_cos(azimuth.to_radians_f64());
    let (up, along) = sin_cos(elevation.to_radians_f64());
    let corners = (0..8usize).map(|i| {
        let [x, y, z] = [0, 1, 2].map(|k| if i >> k & 1 == 0 { -half[k] } else { half[k] });
        let nearer = x * cos + y * sin;
        let right = (y * cos - x * sin).abs();
        let above = (z * along - nearer * up).abs();
        nearer * along + z * up + right.max(above) * PER_SIDE
    });
    corners.fold(0.0, f64::max) as i64
}

/// Looks at the middle of everything from `side`, a word of `view.look_from`.
pub fn look_from(scene: &Scene, side: &str) -> OrbitCamera {
    let (azimuth, elevation) = match side {
        "top" => (-90, 90),
        "bottom" => (-90, -90),
        "front" => (-90, 0),
        "back" => (90, 0),
        "left" => (180, 0),
        "right" => (0, 0),
        _ => return fit(scene),
    };
    fit_from(scene, Angle(azimuth * DEG).normalized(), Angle(elevation * DEG))
}

/// Goes round to the side from which a section across `axis` (0, 1, 2 for x, y, z) shows its face: what lies
/// beyond the cut is gone.
pub fn face_cut(camera: &mut OrbitCamera, axis: usize) {
    let (sin, cos) = sin_cos(camera.azimuth.to_radians_f64());
    let azimuth = match axis {
        0 if cos < 0.0 => 180 * DEG - camera.azimuth.0,
        1 if sin < 0.0 => -camera.azimuth.0,
        _ => camera.azimuth.0,
    };
    camera.azimuth = Angle(azimuth).normalized();
    if axis == 2 {
        camera.elevation = Angle(camera.elevation.0.abs());
    }
}

/// Turns the camera by a pointer drag of `(dx, dy)` pixels: 0.4° per pixel, elevation kept within 89° above and
/// below the board.
pub fn orbit(camera: &mut OrbitCamera, dx: f32, dy: f32) {
    let step = |pixels: f32| (pixels * 0.4 * DEG as f32) as i64;
    camera.azimuth = Angle(camera.azimuth.0.saturating_sub(step(dx))).normalized();
    camera.elevation = Angle(
        camera
            .elevation
            .0
            .saturating_add(step(dy))
            .clamp(-89 * DEG, 89 * DEG),
    );
}

/// Moves closer (`factor` < 1) or away; the distance stays between 1 mm and 10 m.
pub fn zoom(camera: &mut OrbitCamera, factor: f32) {
    let next = (camera.distance.0 as f64 * f64::from(factor)) as i64;
    camera.distance = Nm(next.clamp(1_000_000, 10_000_000_000));
}
