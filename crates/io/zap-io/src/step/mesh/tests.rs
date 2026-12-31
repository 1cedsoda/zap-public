use zap_base::num::Nm;
use zap_geom::cad::{EngineId, SCHEMA};

use super::*;
use crate::step::brep::tests::{assert_closed, six_volume};

const RED: Option<[u8; 4]> = Some([200, 0, 0, 255]);

/// A cube of edge 2 from `low`, its last two triangles (the side at the greatest x) in `color`.
fn cube(name: &str, low: i64, color: Option<[u8; 4]>) -> Vec<ModelPart> {
    let corner = |i: usize| [i & 1, i >> 1 & 1, i >> 2 & 1].map(|b| Nm(low + 2 * b as i64));
    let quads = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let part = |quads: &[[usize; 4]], color| {
        let mut part = ModelPart {
            name: name.to_owned(),
            color,
            positions: Vec::new(),
            indices: Vec::new(),
        };
        for quad in quads {
            // Every face brings its own vertices, as the kernel writes them.
            let base = u32::try_from(part.positions.len()).unwrap();
            part.positions.extend(quad.map(corner));
            part.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
        }
        part
    };
    vec![part(&quads[..5], None), part(&quads[5..], color)]
}

fn model(parts: Vec<ModelPart>) -> Model {
    Model {
        schema: SCHEMA,
        engine: EngineId {
            name: "hand".to_owned(),
            version: "1".to_owned(),
            adapter: 1,
        },
        units: Vec::new(),
        parts,
        planes: Vec::new(),
        notes: Vec::new(),
    }
}

#[test]
fn a_solid_in_two_colors_is_one_closed_shell_of_whole_faces() {
    let found = shells(&model(cube("body", 0, RED)));
    assert_eq!(found.len(), 1);
    assert!(found[0].closed);
    assert_closed(&found[0].brep);
    assert_eq!(six_volume(&found[0].brep), 6 * 8);
    assert_eq!(found[0].colors.len(), 6);
    assert_eq!(found[0].colors.iter().filter(|c| **c == RED).count(), 1);
}

#[test]
fn a_shell_with_an_opening_or_turned_inside_out_is_no_solid() {
    let mut open = cube("lid", 0, None);
    open.pop();
    let mut inside_out = cube("cavity", 0, None);
    for part in &mut inside_out {
        let triangles = part.indices.as_chunks_mut::<3>().0;
        triangles.iter_mut().for_each(|t| t.swap(1, 2));
    }
    for parts in [open, inside_out] {
        let found = shells(&model(parts));
        assert_eq!(found.len(), 1);
        assert!(!found[0].closed, "{}", found[0].name);
    }
}

#[test]
fn a_ring_of_triangles_in_one_plane_is_a_face_with_a_hole() {
    // A square of edge 6 around one of edge 2, eight triangles.
    let at = |x: i64, y: i64| [Nm(x), Nm(y), Nm(0)];
    let positions = vec![
        at(0, 0),
        at(6, 0),
        at(6, 6),
        at(0, 6),
        at(2, 2),
        at(4, 2),
        at(4, 4),
        at(2, 4),
    ];
    let indices = (0..4_u32).flat_map(|i| {
        let j = (i + 1) % 4;
        [i, j, j + 4, i, j + 4, i + 4]
    });
    let ring = ModelPart {
        name: String::new(),
        color: None,
        positions,
        indices: indices.collect(),
    };
    let found = shells(&model(vec![ring]));
    assert_eq!(found[0].brep.faces.len(), 1);
    let bounds = &found[0].brep.faces[0].bounds;
    assert_eq!(
        bounds
            .iter()
            .map(|b| (b.outer, b.edges.len()))
            .collect::<Vec<_>>(),
        [(true, 4), (false, 4)]
    );
}

#[test]
fn a_triangle_without_an_area_is_left_out() {
    let flat = ModelPart {
        name: String::new(),
        color: None,
        positions: vec![[Nm(0); 3], [Nm(1); 3], [Nm(2); 3]],
        indices: vec![0, 1, 2],
    };
    assert!(shells(&model(vec![flat])).is_empty());
}
