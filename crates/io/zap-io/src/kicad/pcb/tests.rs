use super::*;
use crate::kicad::sexpr::parse;

pub(crate) const SMALL: &str = include_str!("../../../tests/fixtures/small.kicad_pcb");

#[test]
fn reads_footprints_pads_tracks_and_zones() {
    let b = Board::parse(&parse(SMALL).unwrap()).unwrap();
    assert_eq!(b.copper, ["F.Cu", "B.Cu"]);
    assert_eq!(b.mask_margin, Nm(50_000));
    assert_eq!(b.footprints.len(), 3);
    let r1 = &b.footprints[0];
    assert_eq!(
        (r1.reference.as_str(), r1.value.as_str(), r1.name()),
        ("R1", "10k", "R_0603_1608Metric")
    );
    assert_eq!(r1.pads[0].net.as_deref(), Some("MID"));
    assert!(b.footprints[1].bottom);
    assert_eq!(b.tracks.len(), 5);
    assert_eq!(b.tracks[0].net.as_deref(), Some("MID"));
    assert_eq!(b.vias.len(), 1);
    assert_eq!(b.zones[0].net.as_deref(), Some("GND"));
    assert_eq!(b.zones[0].clearance, Nm(400_000));
    assert_eq!(b.edges.len(), 1);
}

#[test]
fn pad_centers_turn_with_the_footprint() {
    let b = Board::parse(&parse(SMALL).unwrap()).unwrap();
    let r1 = &b.footprints[0];
    // Rotated 90 degrees counterclockwise on screen: local -x goes to +y (down).
    assert_eq!(
        r1.pad_center(&r1.pads[0]),
        Pt {
            x: 10_000_000,
            y: 20_825_000
        }
    );
    let r2 = &b.footprints[1];
    assert_eq!(
        r2.pad_center(&r2.pads[0]),
        Pt {
            x: 20_825_000,
            y: 20_000_000
        }
    );
}
