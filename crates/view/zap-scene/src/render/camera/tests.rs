use crate::{Camera, Grid, OrbitCamera, PlanCamera, Projection};
use glam::{DVec3, DVec4};
use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};

use super::{
    CAMERA_UNIFORM_SIZE, Frame, anchor, grid_floats, light_direction, mm_per_pixel, relative_view_projection,
    uniform_bytes, view_projection,
};
use crate::render::Viewport;

const MM: i64 = 1_000_000;
const VIEWPORT: Viewport = Viewport {
    width: 200,
    height: 100,
};

/// Normalized device coordinates of a world point in millimeters.
fn ndc(camera: &Camera, x: f64, y: f64, z: f64) -> DVec3 {
    let clip = view_projection(camera, VIEWPORT) * DVec4::new(x, y, z, 1.0);
    DVec3::new(clip.x / clip.w, clip.y / clip.w, clip.z / clip.w)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn plan(rotation: Angle, mirror: bool) -> Camera {
    Camera::Plan(PlanCamera {
        center: Point2 {
            x: Nm(10 * MM),
            y: Nm(5 * MM),
        },
        // 0.1 mm per pixel: the 200 px wide viewport shows 20 mm.
        nm_per_pixel: Nm(MM / 10),
        rotation,
        mirror,
    })
}

#[test]
fn plan_maps_center_to_origin_and_pixels_to_ndc() {
    let camera = plan(Angle::ZERO, false);
    let center = ndc(&camera, 10.0, 5.0, 0.0);
    assert!(near(center.x, 0.0) && near(center.y, 0.0) && near(center.z, 0.5));
    // 5 mm right is 50 px, half of the half-width.
    let right = ndc(&camera, 15.0, 5.0, 0.0);
    assert!(near(right.x, 0.5) && near(right.y, 0.0));
    // 2.5 mm up is 25 px, half of the half-height.
    let up = ndc(&camera, 10.0, 7.5, 0.0);
    assert!(near(up.x, 0.0) && near(up.y, 0.5));
    // z does not matter in 2D.
    assert!(near(ndc(&camera, 15.0, 5.0, 123.0).z, 0.5));
}

#[test]
fn plan_rotation_is_counterclockwise_and_mirror_flips_x() {
    let rotated = plan(Angle::RIGHT, false);
    let p = ndc(&rotated, 15.0, 5.0, 0.0);
    assert!(near(p.x, 0.0) && near(p.y, 1.0), "{p:?}");
    let mirrored = plan(Angle::ZERO, true);
    let q = ndc(&mirrored, 15.0, 7.5, 0.0);
    assert!(near(q.x, -0.5) && near(q.y, 0.5), "{q:?}");
}

fn orbit(projection: Projection) -> Camera {
    Camera::Orbit(OrbitCamera {
        target: [Nm(10 * MM), Nm(5 * MM), Nm(0)],
        distance: Nm(100 * MM),
        azimuth: Angle(-90_000_000),
        elevation: Angle(90_000_000),
        projection,
    })
}

#[test]
fn orbit_from_straight_above_matches_the_plan_orientation() {
    for projection in [
        Projection::Orthographic,
        Projection::Perspective {
            fov_y: Angle(45_000_000),
        },
    ] {
        let camera = orbit(projection);
        let center = ndc(&camera, 10.0, 5.0, 0.0);
        assert!(center.x.abs() < 1e-9 && center.y.abs() < 1e-9, "{center:?}");
        assert!(center.z > 0.0 && center.z < 1.0, "{center:?}");
        let right = ndc(&camera, 15.0, 5.0, 0.0);
        assert!(right.x > 0.01 && right.y.abs() < 1e-9, "{right:?}");
        let up = ndc(&camera, 10.0, 10.0, 0.0);
        assert!(up.y > 0.01 && up.x.abs() < 1e-9, "{up:?}");
        // Closer to the eye is smaller depth.
        assert!(ndc(&camera, 10.0, 5.0, 10.0).z < center.z);
    }
}

#[test]
fn orthographic_scale_matches_a_45_degree_perspective_at_the_target() {
    let ortho = ndc(&orbit(Projection::Orthographic), 10.0, 15.0, 0.0);
    let perspective = ndc(
        &orbit(Projection::Perspective {
            fov_y: Angle(45_000_000),
        }),
        10.0,
        15.0,
        0.0,
    );
    assert!(
        (ortho.y - perspective.y).abs() < 1e-9,
        "{ortho:?} {perspective:?}"
    );
}

#[test]
fn light_comes_from_the_viewer_side() {
    let light = light_direction(&orbit(Projection::Orthographic));
    // Straight above, the light travels down.
    assert!(light.z < -0.5);
    assert_eq!(
        uniform_bytes(&frame(&orbit(Projection::Orthographic), None)).len() as u64,
        CAMERA_UNIFORM_SIZE
    );
}

/// What `flat.wgsl` computes, in `f32` as the GPU does: origin minus anchor (high and low parts apart),
/// plus the relative position, through the anchor-relative matrix. Returns pixel coordinates.
fn shader_pixel(camera: &Camera, origin_nm: (i64, i64), relative_mm: (f32, f32)) -> (f64, f64) {
    use crate::render::tess::split_f32;
    let a = anchor(camera);
    let (ahx, alx) = split_f32(a.x);
    let (ahy, aly) = split_f32(a.y);
    let (ohx, olx) = split_f32(origin_nm.0 as f64 / 1e6);
    let (ohy, oly) = split_f32(origin_nm.1 as f64 / 1e6);
    let x = ((ohx - ahx) + (olx - alx)) + relative_mm.0;
    let y = ((ohy - ahy) + (oly - aly)) + relative_mm.1;
    let m = relative_view_projection(camera, VIEWPORT).as_mat4();
    let clip = m * glam::Vec4::new(x, y, 0.0, 1.0);
    let (nx, ny) = (f64::from(clip.x / clip.w), f64::from(clip.y / clip.w));
    (
        (nx + 1.0) / 2.0 * f64::from(VIEWPORT.width),
        (1.0 - ny) / 2.0 * f64::from(VIEWPORT.height),
    )
}

#[test]
fn one_nanometer_is_one_pixel_at_deep_zoom_half_a_meter_from_the_origin() {
    let center = Point2 {
        x: Nm(500 * MM),
        y: Nm(-300 * MM),
    };
    let camera = Camera::Plan(PlanCamera {
        center,
        nm_per_pixel: Nm(1),
        rotation: Angle::ZERO,
        mirror: false,
    });
    // Two items one nanometer apart, each its own origin, both at the centre of the view.
    let a = shader_pixel(&camera, (500 * MM, -300 * MM), (0.0, 0.0));
    let b = shader_pixel(&camera, (500 * MM + 1, -300 * MM), (0.0, 0.0));
    assert!(
        (b.0 - a.0 - 1.0).abs() < 0.01 && (b.1 - a.1).abs() < 0.01,
        "{a:?} {b:?}"
    );
    assert!((a.0 - 100.0).abs() < 0.01 && (a.1 - 50.0).abs() < 0.01, "{a:?}");
    // One item, a vertex one nanometer from its origin.
    let c = shader_pixel(&camera, (500 * MM, -300 * MM), (1e-6, 0.0));
    assert!((c.0 - a.0 - 1.0).abs() < 0.01, "{a:?} {c:?}");
    // Moving the camera by one nanometer moves the picture by one pixel.
    let moved = Camera::Plan(PlanCamera {
        center: Point2 {
            x: Nm(500 * MM + 1),
            y: center.y,
        },
        nm_per_pixel: Nm(1),
        rotation: Angle::ZERO,
        mirror: false,
    });
    let d = shader_pixel(&moved, (500 * MM, -300 * MM), (0.0, 0.0));
    assert!((a.0 - d.0 - 1.0).abs() < 0.01, "{a:?} {d:?}");
}

fn frame<'a>(camera: &'a Camera, grid: Option<&'a Grid>) -> Frame<'a> {
    Frame {
        camera,
        viewport: VIEWPORT,
        pixel_ratio: 1.0,
        linearize: true,
        pick: false,
        grid,
        mark_origin: true,
        section: None,
    }
}

/// The step on the GPU's `line_distance`: how far a world point's pixel is from the nearest grid line.
#[test]
fn grid_lines_stay_on_their_points_a_kilometer_from_the_origin() {
    let grid = Grid {
        pitch: Nm(100_000),
        origin: Point2 {
            x: Nm(30_000),
            y: Nm(-20_000),
        },
        color: Rgba::WHITE,
        width: Nm(1),
        dots: false,
    };
    for far in [0i64, 1_000_000_000_000] {
        // 10 px per 0.1 mm; the view's center lies 3 px right of and 4 px above a line.
        let center = Point2 {
            x: Nm(far + 60_000),
            y: Nm(-far + 20_000),
        };
        let plan = PlanCamera::new(center, Nm(10_000));
        let camera = Camera::Plan(plan);
        let f = grid_floats(&plan, &grid, &frame(&camera, Some(&grid)));
        assert_eq!(&f[..4], &[10.0, 50.0, 100.0, 2.0]);
        assert_eq!(&f[4..6], &[3.0, 4.0]);
        assert_eq!(
            uniform_bytes(&frame(&camera, Some(&grid))).len() as u64,
            CAMERA_UNIFORM_SIZE
        );
    }
    let plan = PlanCamera::new(Point2::ORIGIN, Nm(10_000));
    let camera = Camera::Plan(plan);
    let f = grid_floats(&plan, &grid, &frame(&camera, Some(&grid)));
    let (cx, cy) = (VIEWPORT.width as f32 / 2.0, VIEWPORT.height as f32 / 2.0);
    assert_eq!(&f[10..12], &[cx + 3.0, cy + 2.0], "the origin on screen");
}

#[test]
fn a_pixel_covers_the_same_length_the_projection_says() {
    for projection in [
        Projection::Orthographic,
        Projection::Perspective {
            fov_y: Angle(40_000_000),
        },
    ] {
        let camera = orbit(projection);
        let Camera::Orbit(o) = camera else { unreachable!() };
        // One pixel along the screen's horizontal at the target.
        let azimuth = o.azimuth.to_radians_f64();
        let target = DVec3::new(
            o.target[0].to_mm_f64(),
            o.target[1].to_mm_f64(),
            o.target[2].to_mm_f64(),
        );
        let matrix = view_projection(&camera, VIEWPORT);
        let w = (matrix * target.extend(1.0)).w;
        let step = mm_per_pixel(&camera, VIEWPORT) * w;
        let there = target + DVec3::new(-azimuth.sin(), azimuth.cos(), 0.0) * step;
        let pixels = (matrix.project_point3(there) - matrix.project_point3(target)).length()
            * f64::from(VIEWPORT.width)
            / 2.0;
        assert!((pixels - 1.0).abs() < 1e-3, "{pixels}");
    }
}
