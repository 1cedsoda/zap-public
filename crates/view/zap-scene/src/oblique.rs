//! The bodies of a scene as a small SVG picture, seen from above at an angle, without a GPU: how a part looks, for a page
//! about it. Each face is shaded by how it lies to the light and painted from the back to the front, which is right for
//! the few convex solids of a part. It is no view of a board: [`crate::render`] draws those.

use std::fmt::Write;

use zap_base::num::math;

use crate::{Body, Scene, Transform3};

/// More faces than this and there is no picture: as text it would be larger than all else on the page.
const MOST: usize = 6000;

/// Millimetres around the bodies.
const MARGIN: f64 = 0.3;

fn turn(axis: usize, angle: f64, p: [f64; 3]) -> [f64; 3] {
    let (s, c) = (math::sin(angle), math::cos(angle));
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut out = p;
    out[a] = p[a] * c - p[b] * s;
    out[b] = p[a] * s + p[b] * c;
    out
}

/// `p` of a mesh where `transform` puts it, in millimetres: turned about x, then y, then z.
fn placed(transform: &Transform3, p: [f32; 3]) -> [f64; 3] {
    let mut p = p.map(f64::from);
    for (axis, angle) in transform.rotation.iter().enumerate() {
        if angle.0 != 0 {
            p = turn(axis, angle.to_radians_f64(), p);
        }
    }
    let at = transform.translation.map(|v| v.to_mm_f64());
    [p[0] + at[0], p[1] + at[1], p[2] + at[2]]
}

/// The bodies that `shows`, as an SVG document; none without a face, or with too many of them.
pub fn bodies_to_svg(scene: &Scene, shows: impl Fn(&Body) -> bool) -> Option<String> {
    // From the front, a little from the right, 35° above the board.
    let (yaw, pitch) = (-0.5_f64, 35_f64.to_radians());
    let (up, along) = (math::cos(pitch), math::sin(pitch));
    let mut faces: Vec<(f64, [[f64; 2]; 3], [u8; 3])> = Vec::new();
    for body in scene.bodies.iter().filter(|b| b.visible && shows(b)) {
        let Some(mesh) = scene.meshes.get(&body.mesh) else {
            continue;
        };
        let mesh = mesh.whole();
        if faces.len() + mesh.indices.len() / 3 > MOST {
            return None;
        }
        let point = |index: u32| {
            let p = mesh.positions.get(usize::try_from(index).ok()?)?;
            Some(turn(2, yaw, placed(&body.transform, *p)))
        };
        // The volume says which way round a closed mesh is wound, and so which of its faces look away.
        let triangles = mesh.indices.as_chunks::<3>().0;
        let six_volumes = triangles.iter().filter_map(|corners| {
            let (a, b, c) = (point(corners[0])?, point(corners[1])?, point(corners[2])?);
            let n = [
                b[1] * c[2] - b[2] * c[1],
                b[2] * c[0] - b[0] * c[2],
                b[0] * c[1] - b[1] * c[0],
            ];
            Some(a[0] * n[0] + a[1] * n[1] + a[2] * n[2])
        });
        let outward = six_volumes.sum::<f64>().signum();
        for corners in triangles {
            let at = |i: usize| point(corners[i]);
            let (Some(a), Some(b), Some(c)) = (at(0), at(1), at(2)) else {
                continue;
            };
            let (u, v) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
            let normal = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let length = normal.iter().map(|n| n * n).sum::<f64>().sqrt();
            if length == 0.0 {
                continue;
            }
            let normal = normal.map(|n| n * outward / length);
            if normal[2] * along - normal[1] * up <= 0.0 {
                continue;
            }
            let light = normal[0] * 0.25 - normal[1] * 0.35 + normal[2] * 0.9;
            let shade = 0.45 + 0.55 * light.clamp(0.0, 1.0);
            let color = [body.color.r, body.color.g, body.color.b];
            let color = color.map(|v| (f64::from(v) * shade).round().clamp(0.0, 255.0) as u8);
            let flat = [a, b, c].map(|p| [p[0], -(p[2] * up + p[1] * along)]);
            // How near the middle of the face is to the eye.
            let near = [a, b, c].iter().map(|p| p[2] * along - p[1] * up).sum::<f64>() / 3.0;
            faces.push((near, flat, color));
        }
    }
    let corners = || faces.iter().flat_map(|(_, flat, _)| flat);
    let low = |i: usize| corners().map(|p| p[i]).fold(f64::INFINITY, f64::min) - MARGIN;
    let high = |i: usize| corners().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max) + MARGIN;
    if faces.is_empty() {
        return None;
    }
    let (x, y) = (low(0), low(1));
    let (w, h) = (high(0) - x, high(1) - y);
    faces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{x:.3} {y:.3} {w:.3} {h:.3}\" width=\"{w:.3}mm\" height=\"{h:.3}mm\">\n"
    );
    for (_, [a, b, c], [red, green, blue]) in &faces {
        // The stroke closes the seams between faces.
        let _ = writeln!(
            out,
            "<path d=\"M{:.3} {:.3}L{:.3} {:.3}L{:.3} {:.3}Z\" fill=\"#{red:02x}{green:02x}{blue:02x}\" stroke=\"#{red:02x}{green:02x}{blue:02x}\" stroke-width=\"0.01\"/>",
            a[0], a[1], b[0], b[1], c[0], c[1]
        );
    }
    out.push_str("</svg>\n");
    Some(out)
}
