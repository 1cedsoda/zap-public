use super::*;

fn mm(v: i64) -> i64 {
    v * 1_000_000
}

fn polygon(points: &[P3]) -> Profile {
    Profile::Polygon(points.to_vec())
}

/// Every edge is used exactly once forward and once backward, and every loop is connected.
pub(crate) fn assert_closed(b: &Brep) {
    let mut uses = vec![(0, 0); b.edges.len()];
    for face in &b.faces {
        for bound in &face.bounds {
            let ends: Vec<(usize, usize)> = bound
                .edges
                .iter()
                .map(|&(e, fwd)| {
                    let edge = &b.edges[e];
                    if fwd {
                        uses[e].0 += 1;
                        (edge.start, edge.end)
                    } else {
                        uses[e].1 += 1;
                        (edge.end, edge.start)
                    }
                })
                .collect();
            for k in 0..ends.len() {
                assert_eq!(ends[k].1, ends[(k + 1) % ends.len()].0, "loop not connected");
            }
        }
    }
    assert!(uses.iter().all(|u| *u == (1, 1)), "{uses:?}");
}

/// Six times the signed volume of a solid with only planar faces and straight edges (divergence theorem
/// over a fan of each loop): positive when every face's loops are oriented about its outward normal.
pub(crate) fn six_volume(b: &Brep) -> i128 {
    let mut sum = 0i128;
    for face in &b.faces {
        for bound in &face.bounds {
            let points: Vec<P3> = bound
                .edges
                .iter()
                .map(|&(e, fwd)| {
                    let edge = &b.edges[e];
                    b.vertices[if fwd { edge.start } else { edge.end }]
                })
                .collect();
            let a = points[0];
            for k in 1..points.len().saturating_sub(1) {
                sum += dot(cross(points[k], points[k + 1]), a);
            }
        }
    }
    sum
}

#[test]
fn a_box_has_six_faces_and_its_volume() {
    let ring = [[0, 0, 0], [mm(2), 0, 0], [mm(2), mm(3), 0], [0, mm(3), 0]];
    let b = extrude(&polygon(&ring), &[], [0, 0, mm(4)]).unwrap();
    assert_eq!((b.vertices.len(), b.edges.len(), b.faces.len()), (8, 12, 6));
    assert_closed(&b);
    assert_eq!(six_volume(&b), 6 * 24 * i128::from(mm(1)).pow(3));
}

#[test]
fn a_clockwise_ring_or_a_downward_extrusion_is_oriented_the_same() {
    let ring = [[0, 0, 0], [mm(2), 0, 0], [mm(2), mm(3), 0], [0, mm(3), 0]];
    let mut reversed = ring;
    reversed.reverse();
    let a = extrude(&polygon(&reversed), &[], [0, 0, mm(4)]).unwrap();
    let b = extrude(&polygon(&ring), &[], [0, 0, -mm(4)]).unwrap();
    for s in [&a, &b] {
        assert_closed(s);
        assert_eq!(six_volume(s), 6 * 24 * i128::from(mm(1)).pow(3));
    }
}

#[test]
fn a_profile_extruded_sideways_keeps_its_volume() {
    // A triangle in the (y, z) plane extruded along -x: 4 mm^2 times 3 mm.
    let ring = [[0, 0, 0], [0, mm(4), 0], [0, 0, mm(2)]];
    let b = extrude(&polygon(&ring), &[], [-mm(3), 0, 0]).unwrap();
    assert_closed(&b);
    assert_eq!(six_volume(&b), 6 * 12 * i128::from(mm(1)).pow(3));
}

#[test]
fn polygon_holes_take_their_volume_away_and_round_holes_close_the_shell() {
    let outer = [[0, 0, 0], [mm(20), 0, 0], [mm(20), mm(10), 0], [0, mm(10), 0]];
    // Given counterclockwise like the outline: oriented as a hole here.
    let hole = polygon(&[
        [mm(14), mm(4), 0],
        [mm(16), mm(4), 0],
        [mm(16), mm(6), 0],
        [mm(14), mm(6), 0],
    ]);
    let t = 1_600_000;
    let b = extrude(&polygon(&outer), std::slice::from_ref(&hole), [0, 0, t]).unwrap();
    assert_closed(&b);
    assert_eq!(
        six_volume(&b),
        6 * (200 - 4) * i128::from(mm(1)).pow(2) * i128::from(t)
    );
    let center = [mm(5), mm(5), 0];
    let round = Profile::Round {
        a: center,
        b: center,
        radius: mm(1),
    };
    let b = extrude(&polygon(&outer), &[hole, round], [0, 0, t]).unwrap();
    assert_closed(&b);
    // Top, bottom, four outer and four hole sides, one cylinder.
    assert_eq!(b.faces.len(), 11);
    assert!(matches!(b.faces[10].surface, Surface::Cylinder { .. }));
    assert!(!b.faces[10].same_sense);
}

#[test]
fn degenerate_profiles_have_no_solid() {
    let line = [[0, 0, 0], [mm(1), 0, 0], [mm(2), 0, 0]];
    assert!(extrude(&polygon(&line), &[], [0, 0, mm(1)]).is_none());
    let ring = [[0, 0, 0], [mm(1), 0, 0], [0, mm(1), 0]];
    assert!(extrude(&polygon(&ring), &[], [mm(1), 0, 0]).is_none());
    assert!(extrude(&polygon(&ring[..2]), &[], [0, 0, mm(1)]).is_none());
    let round = |radius| Profile::Round {
        a: [0; 3],
        b: [0; 3],
        radius,
    };
    assert!(extrude(&round(0), &[], [0, 0, mm(1)]).is_none());
    assert!(extrude(&round(mm(1)), &[], [mm(1), 0, mm(1)]).is_none());
}

/// The faces of a round solid or hole by kind, and where the cylinders look.
fn walls(b: &Brep) -> (usize, Vec<bool>) {
    let round = |f: &&Face| matches!(f.surface, Surface::Cylinder { .. });
    let cylinders: Vec<bool> = b.faces.iter().filter(round).map(|f| f.same_sense).collect();
    (b.faces.len() - cylinders.len(), cylinders)
}

#[test]
fn round_profiles_close_the_shell_along_every_axis() {
    for (k, sign) in [(0, 1), (0, -1), (1, 1), (1, -1), (2, 1), (2, -1)] {
        let mut d = [0; 3];
        d[k] = sign * mm(3);
        let mut b = [0; 3];
        b[(k + 1) % 3] = mm(4);
        let radius = mm(1);
        let can = Profile::Round { a: b, b, radius };
        let slot = Profile::Round { a: [0; 3], b, radius };
        let (can, bar) = (extrude(&can, &[], d).unwrap(), extrude(&slot, &[], d).unwrap());
        assert_closed(&can);
        assert_closed(&bar);
        assert_eq!(walls(&can), (2, vec![true]));
        assert_eq!(walls(&bar), (4, vec![true, true]));
        // Every point of an arc's ends lies on its circle.
        for edge in &bar.edges {
            let Curve::Circle { center, radius, .. } = edge.curve else {
                continue;
            };
            for p in [edge.start, edge.end] {
                let away = sub(bar.vertices[p], center).map(i128::from);
                assert_eq!(
                    away.iter().map(|v| v * v).sum::<i128>(),
                    i128::from(radius).pow(2)
                );
            }
        }
    }
}

#[test]
fn a_slot_is_a_hole_with_two_half_cylinders() {
    let outer = polygon(&[[0, 0, 0], [mm(20), 0, 0], [mm(20), mm(10), 0], [0, mm(10), 0]]);
    let slot = Profile::Round {
        a: [mm(5), mm(5), 0],
        b: [mm(8), mm(7), 0],
        radius: 300_000,
    };
    let b = extrude(&outer, &[slot], [0, 0, mm(1)]).unwrap();
    assert_closed(&b);
    assert_eq!(walls(&b), (2 + 4 + 2, vec![false, false]));
}
