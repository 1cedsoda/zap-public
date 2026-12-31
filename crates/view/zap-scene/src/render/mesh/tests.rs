use crate::{Body, Mesh, MeshId, Transform3};
use glam::DVec3;
use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm};

use super::{INSTANCE_SIZE, MESH_VERTEX_SIZE, flatten, model_matrix, push_instance};

fn f32_at(bytes: &[u8], index: usize) -> f32 {
    let mut raw = [0; 4];
    raw.copy_from_slice(&bytes[index * 4..index * 4 + 4]);
    f32::from_le_bytes(raw)
}

#[test]
fn flatten_unrolls_triangles_with_face_normals_and_drops_bad_indices() {
    let mesh = Mesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        indices: vec![0, 1, 2, 0, 1, 9, 2, 1, 0],
        prism: None,
    };
    let pieces: Vec<_> = flatten(&mesh, 1 << 20).collect();
    let [flat] = &pieces[..] else {
        panic!("{pieces:?}");
    };
    assert_eq!(flat.vertex_count, 6);
    assert_eq!(flat.bytes.len() as u64, 6 * MESH_VERTEX_SIZE);
    // First vertex: position then normal (+z for counterclockwise winding).
    assert!((f32_at(&flat.bytes, 5) - 1.0).abs() < 1e-6);
    // The reversed triangle faces -z.
    assert!((f32_at(&flat.bytes, 3 * 6 + 5) + 1.0).abs() < 1e-6);
}

/// The copper of a board with 50,000 segments is 395 MB, and a device may take 256 MB in one buffer.
#[test]
fn a_mesh_larger_than_a_buffer_comes_in_pieces() {
    let mesh = Mesh {
        positions: (0..15_u8)
            .map(|i| [f32::from(i), f32::from(i % 2), 0.0])
            .collect(),
        indices: (0..15).collect(),
        prism: None,
    };
    let whole: Vec<_> = flatten(&mesh, 1 << 20).collect();
    let most = 7 * MESH_VERTEX_SIZE;
    let pieces: Vec<_> = flatten(&mesh, most).collect();
    assert_eq!(
        pieces.iter().map(|p| p.vertex_count).collect::<Vec<_>>(),
        [6, 6, 3]
    );
    assert!(pieces.iter().all(|p| p.bytes.len() as u64 <= most));
    let bytes: Vec<u8> = pieces.into_iter().flat_map(|p| p.bytes).collect();
    assert_eq!(bytes, whole[0].bytes);
}

#[test]
fn model_matrix_rotates_then_translates() {
    let transform = Transform3 {
        translation: [Nm(1_000_000), Nm(0), Nm(500_000)],
        rotation: [Angle::ZERO, Angle::ZERO, Angle::RIGHT],
    };
    let p = model_matrix(&transform).transform_point3(DVec3::new(1.0, 0.0, 0.0));
    assert!((p - DVec3::new(1.0, 1.0, 0.5)).length() < 1e-9, "{p:?}");
    // x first, then z: the local y axis goes to +z, then stays.
    let tilted = Transform3 {
        translation: [Nm(0); 3],
        rotation: [Angle::RIGHT, Angle::ZERO, Angle::RIGHT],
    };
    let q = model_matrix(&tilted).transform_point3(DVec3::new(0.0, 1.0, 0.0));
    assert!((q - DVec3::new(0.0, 0.0, 1.0)).length() < 1e-9, "{q:?}");
}

#[test]
fn instance_layout_matches_the_shader() {
    let body = Body {
        mesh: MeshId(1),
        transform: Transform3::IDENTITY,
        color: Rgba::WHITE,
        visible: true,
        pick: None,
        source: None,
    };
    let mut bytes = Vec::new();
    push_instance(&mut bytes, &body, 42);
    assert_eq!(bytes.len() as u64, INSTANCE_SIZE);
    assert_eq!(&bytes[80..84], &42u32.to_le_bytes());
}
