//! 3D meshes and their placements as `mesh.wgsl` reads them. Pure: no GPU.

use crate::{Body, Mesh, Transform3};
use glam::{DMat4, DVec3, DVec4};

use zap_base::num::math::{cos, sin};

use crate::render::units::{push_f32s, rgba_f32};

/// Bytes per mesh vertex: position and normal, three f32 each.
pub(crate) const MESH_VERTEX_SIZE: u64 = 24;
/// Bytes per instance: model matrix (16 f32), color (4 f32), pick index (u32).
pub(crate) const INSTANCE_SIZE: u64 = 84;

/// Triangles of a mesh, unrolled to one vertex per corner, each with its face normal (flat shading).
#[derive(Debug, Default)]
pub(crate) struct FlatMesh {
    pub bytes: Vec<u8>,
    pub vertex_count: u32,
}

/// `mesh` in pieces of at most `max_bytes`, which a device takes as one buffer: the copper of a large board has more.
/// Triangles with an index out of range are dropped; degenerate ones get +z as their normal.
pub(crate) fn flatten(mesh: &Mesh, max_bytes: u64) -> impl Iterator<Item = FlatMesh> + '_ {
    let triangles = (max_bytes / (3 * MESH_VERTEX_SIZE)).clamp(1, u64::from(u32::MAX / 3));
    let triangles = usize::try_from(triangles).unwrap_or(usize::MAX / 3);
    let step = triangles.saturating_mul(3);
    let mesh = mesh.whole();
    let pieces = 0..mesh.indices.len().div_ceil(step);
    pieces
        .filter_map(move |k| Some(piece(&mesh, mesh.indices.chunks(step).nth(k)?)))
        .filter(|p| p.vertex_count > 0)
}

fn piece(mesh: &Mesh, indices: &[u32]) -> FlatMesh {
    let mut out = FlatMesh::default();
    for triangle in indices.as_chunks::<3>().0 {
        let corners =
            [triangle[0], triangle[1], triangle[2]].map(|i| mesh.positions.get(i as usize).copied());
        let [Some(a), Some(b), Some(c)] = corners else {
            continue;
        };
        let normal = face_normal(a, b, c);
        for corner in [a, b, c] {
            push_f32s(&mut out.bytes, &corner);
            push_f32s(&mut out.bytes, &normal);
        }
        out.vertex_count += 3;
    }
    out
}
fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let [a, b, c] = [a, b, c].map(|p| DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])));
    let n = (b - a).cross(c - a);
    let length = n.length();
    if length > 0.0 {
        let n = n / length;
        [n.x as f32, n.y as f32, n.z as f32]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Model matrix of a placement, in millimeters: rotate about x, then y, then z, then translate. The
/// rotations use `zap_base::num::math` like the camera, not glam's own trigonometry, so images are bit-identical
/// wherever `zap_base::num` is.
pub(crate) fn model_matrix(transform: &Transform3) -> DMat4 {
    let [tx, ty, tz] = transform.translation.map(|v| v.to_mm_f64());
    let [rx, ry, rz] = transform.rotation.map(|a| a.to_radians_f64());
    let (sx, cx) = (sin(rx), cos(rx));
    let (sy, cy) = (sin(ry), cos(ry));
    let (sz, cz) = (sin(rz), cos(rz));
    let about_x = DMat4::from_cols(
        DVec4::new(1.0, 0.0, 0.0, 0.0),
        DVec4::new(0.0, cx, sx, 0.0),
        DVec4::new(0.0, -sx, cx, 0.0),
        DVec4::W,
    );
    let about_y = DMat4::from_cols(
        DVec4::new(cy, 0.0, -sy, 0.0),
        DVec4::Y,
        DVec4::new(sy, 0.0, cy, 0.0),
        DVec4::W,
    );
    let about_z = DMat4::from_cols(
        DVec4::new(cz, sz, 0.0, 0.0),
        DVec4::new(-sz, cz, 0.0, 0.0),
        DVec4::Z,
        DVec4::W,
    );
    DMat4::from_translation(DVec3::new(tx, ty, tz)) * about_z * about_y * about_x
}

pub(crate) fn push_instance(bytes: &mut Vec<u8>, body: &Body, pick: u32) {
    push_f32s(bytes, &model_matrix(&body.transform).as_mat4().to_cols_array());
    push_f32s(bytes, &rgba_f32(body.color));
    bytes.extend_from_slice(&pick.to_le_bytes());
}

#[cfg(test)]
mod tests;
