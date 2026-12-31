use super::*;
use crate::kicad::footprint::{Defaults, convert, library_form, zap_rotation};
use crate::kicad::read_board;

fn via(kind: ViaKind, layers: (usize, usize)) -> Via {
    Via {
        at: Point2::new(Nm(1_000_000), Nm(1_000_000)),
        drill: Nm(100_000),
        diameter: Nm(300_000),
        kind,
        layers,
        net: None,
    }
}
/// Imported footprints placed as the import places them, exported and read back: every pad where it was,
/// with its net.
#[test]
fn exported_boards_read_back_with_the_same_pads() {
    let original = read_board(crate::kicad::pcb::tests::SMALL).unwrap();
    let footprints: Vec<Footprint> = original
        .footprints
        .iter()
        .map(|fp| convert(&library_form(fp, Defaults::default()), Defaults::default()).0)
        .collect();
    let parts = original
        .footprints
        .iter()
        .zip(&footprints)
        .map(|(fp, zfp)| Part {
            reference: fp.reference.clone(),
            value: fp.value.clone(),
            footprint: zfp,
            at: Point2::new(Nm(fp.at.x), Nm(-fp.at.y)),
            rotation: zap_rotation(fp),
            bottom: fp.bottom,
            is_fitted: true,
            nets: zfp
                .pads
                .iter()
                .map(|p| {
                    fp.pads
                        .iter()
                        .find(|q| q.number == p.number)
                        .and_then(|q| q.net.clone())
                })
                .collect(),
        })
        .collect();
    let (text, losses) = board(&Board {
        parts,
        tracks: vec![Track {
            layer: 3,
            points: vec![
                Point2::new(Nm(0), Nm(0)),
                Point2::new(Nm(1_000_000), Nm(-2_000_000)),
            ],
            width: Nm(250_000),
            net: Some("GND".to_owned()),
        }],
        vias: vec![
            via(ViaKind::Through, (0, 3)),
            via(ViaKind::Micro, (0, 1)),
            via(ViaKind::Buried, (1, 2)),
            via(ViaKind::Blind, (2, 3)),
        ],
        outline: vec![
            Point2::new(Nm(0), Nm(0)),
            Point2::new(Nm(5_000_000), Nm(0)),
            Point2::new(Nm(5_000_000), Nm(5_000_000)),
        ],
        cutouts: vec![],
        drawings: vec![],

        thickness: None,
        areas: 1,
        copper_layers: 4,
    });
    assert_eq!(losses.len(), 1);
    let back = read_board(&text).unwrap();
    let vias: Vec<_> = back
        .vias
        .iter()
        .map(|v| (v.kind, v.layers.0.as_str(), v.layers.1.as_str()))
        .collect();
    assert_eq!(
        vias,
        [
            (ViaKind::Through, "F.Cu", "B.Cu"),
            (ViaKind::Micro, "F.Cu", "In1.Cu"),
            (ViaKind::Buried, "In1.Cu", "In2.Cu"),
            (ViaKind::Blind, "In2.Cu", "B.Cu"),
        ]
    );
    assert_eq!(back.footprints.len(), original.footprints.len());
    for (a, b) in original.footprints.iter().zip(&back.footprints) {
        assert_eq!(a.bottom, b.bottom, "{}", a.reference);
        for pad in &a.pads {
            let other = b.pads.iter().find(|p| p.number == pad.number).unwrap();
            assert_eq!(
                b.pad_center(other),
                a.pad_center(pad),
                "{} pad {}",
                a.reference,
                pad.number
            );
            assert_eq!(other.net, pad.net);
        }
    }
    assert_eq!(
        back.tracks[0].end,
        crate::kicad::sch::Pt {
            x: 1_000_000,
            y: 2_000_000
        }
    );
    assert_eq!(back.tracks[0].layer, "B.Cu");
    assert_eq!(back.edges.len(), 3);
}

#[test]
fn inner_layer_tracks_are_written_on_their_layer() {
    let track = |layer| Track {
        layer,
        points: vec![Point2::new(Nm(0), Nm(0)), Point2::new(Nm(1_000_000), Nm(0))],
        width: Nm(200_000),
        net: Some("GND".to_owned()),
    };
    let (text, _) = board(&Board {
        tracks: vec![track(0), track(1), track(2), track(3)],
        copper_layers: 4,
        ..Board::default()
    });
    assert!(
        text.contains("(0 \"F.Cu\" signal) (1 \"In1.Cu\" signal) (2 \"In2.Cu\" signal) (31 \"B.Cu\" signal)")
    );
    for name in ["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"] {
        assert!(text.contains(&format!("(layer \"{name}\") (net")), "{name}");
    }
    let back = read_board(&text).unwrap();
    assert_eq!(back.copper, vec!["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]);
}
