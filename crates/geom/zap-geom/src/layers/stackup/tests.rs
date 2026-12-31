//! Expected values are written out from the layer lists of the presets, not computed by the same sums.

use zap_base::num::Nm;

use crate::layers::{LayerKind, PhysicalLayer, Side, Stackup, codes};

fn at(s: &Stackup, name: &str) -> usize {
    s.index_of(name).expect("layer")
}

#[test]
fn preset_thicknesses_leave_out_paste() {
    // silk 10 + mask 20 + L1 35 + core 1470 + L2 35 + mask 20 + silk 10 µm
    assert_eq!(Stackup::two_layer_fr4().thickness(), Nm(1_600_000));
    // silk 10 + mask 20 + 35 + 120 + 17.5 + 1200 + 17.5 + 120 + 35 + mask 20 + silk 10 µm
    assert_eq!(Stackup::four_layer_fr4().thickness(), Nm(1_605_000));
}

#[test]
fn elevations_are_middles_above_the_bottom_face_and_paste_sits_on_its_face() {
    let s = Stackup::four_layer_fr4();
    // Below L1: 120 + 17.5 + 1200 + 17.5 + 120 + 35 + 20 + 10 = 1540 µm, plus half of 35 µm.
    assert_eq!(s.elevation(at(&s, "L1")), Some(Nm(1_557_500)));
    // Below L4: mask 20 + silk 10 µm, plus half of 35 µm.
    assert_eq!(s.elevation(at(&s, "L4")), Some(Nm(47_500)));
    assert_eq!(s.elevation(at(&s, "paste_top")), Some(Nm(1_605_000)));
    assert_eq!(s.elevation(at(&s, "paste_bottom")), Some(Nm(0)));
    assert_eq!(s.elevation(99), None);
}

#[test]
fn dielectric_and_adjacency_between_layers() {
    let s = Stackup::four_layer_fr4();
    let (l1, l2, l3, l4) = (at(&s, "L1"), at(&s, "L2"), at(&s, "L3"), at(&s, "L4"));
    assert_eq!(s.dielectric_between(l1, l2), Nm(120_000));
    assert_eq!(s.dielectric_between(l4, l1), Nm(1_440_000));
    assert_eq!(s.dielectric_between(l1, l1), Nm(0));
    assert!(s.adjacent(l1, l2) && s.adjacent(l3, l2));
    assert!(!s.adjacent(l1, l3));
    assert!(!s.adjacent(l1, l1));
    assert!(!s.adjacent(l1, at(&s, "d1")), "different kinds");
}

#[test]
fn sides_of_outer_layers() {
    let s = Stackup::four_layer_fr4();
    assert_eq!(s.side_of(at(&s, "silk_top")), Some(Side::Top));
    assert_eq!(s.side_of(at(&s, "mask_bottom")), Some(Side::Bottom));
    assert_eq!(s.side_of(at(&s, "d1")), None);
    assert_eq!(s.side_of(at(&s, "L2")), None);
    assert_eq!(s.outer(LayerKind::Copper, Side::Bottom), Some(at(&s, "L4")));
    assert_eq!(s.outer(LayerKind::Mask, Side::Top), Some(at(&s, "mask_top")));
    assert_eq!(s.copper_position(at(&s, "L3")), Some(2));
}

#[test]
fn check_reports_duplicate_names_and_negative_thicknesses() {
    let s = Stackup::new("Bad")
        .with_layer(PhysicalLayer::dielectric("core", "Fr4", Nm(1_000_000)))
        .with_layer(PhysicalLayer::dielectric("core", "Fr4", Nm(-1)));
    let codes: Vec<_> = s.check().iter().map(|d| d.code).collect();
    assert_eq!(codes, vec![codes::DUPLICATE_LAYER, codes::INVALID_THICKNESS]);
    assert!(Stackup::four_layer_fr4().check().is_empty());
}
