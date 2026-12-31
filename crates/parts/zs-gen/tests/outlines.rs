//! Footprints and bodies from outlines. Names appear here only to pick an outline.

use zs_identity::{Outline, Stated, known_outlines, resolve_name};
use zs_ir::{BodyShape, Footprint, Pt, Role};

fn outline(name: &str) -> Outline {
    resolve_name(name, &Stated::default())
        .chosen()
        .unwrap_or_else(|| panic!("{name}"))
        .clone()
}

fn generate(name: &str) -> Footprint {
    zs_gen::footprint::generate(&outline(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn at(fp: &Footprint, n: &str) -> Pt {
    fp.pads.iter().find(|p| p.number == n).unwrap().at
}

/// Every known outline either generates with the terminals it says it has, or says that nobody draws it.
#[test]
fn known_outlines_generate_with_their_pins() {
    let mut refused = Vec::new();
    for o in known_outlines() {
        match zs_gen::footprint::generate(o) {
            Ok(fp) => {
                assert_eq!(fp.terminals().len() as u32, o.pins(), "{o}");
                assert!(fp.graphics.iter().any(|g| g.layer.role == Role::Courtyard));
                let package = zs_gen::package(o).expect("a generated outline has a package");
                assert_eq!(Outline::from_form(&package.outline).as_ref(), Some(o), "{o}");
                assert_eq!(package.name, fp.name);
            }
            Err(e) => refused.push(format!("{o}: {e}")),
        }
    }
    // Odd counts and rectangular bodies whose rows do not follow from their sides.
    assert!(refused.len() * 15 < known_outlines().count(), "{refused:#?}");
}

#[test]
fn sot23_5_pin_positions() {
    let fp = generate("SOT-23-5");
    assert!(at(&fp, "1").x < 0.0 && at(&fp, "1").y > 0.0);
    assert!(at(&fp, "3").x < 0.0 && at(&fp, "3").y < 0.0);
    assert!(at(&fp, "4").x > 0.0 && at(&fp, "4").y < 0.0);
    assert!(at(&fp, "5").x > 0.0 && at(&fp, "5").y > 0.0);
}

#[test]
fn a_tab_carries_the_number_of_its_outline() {
    for (name, leads, tab) in [
        ("SOT-223-3", &["1", "2", "3"][..], "2"),
        ("SOT-223-4", &["1", "2", "3"][..], "4"),
        ("TO-252-3", &["1", "3"][..], "2"),
        ("TO-252-3_TabPin4", &["1", "2", "3"][..], "4"),
        ("TO-252-2", &["1", "3"][..], "2"),
        ("TO-263-3", &["1", "3"][..], "2"),
    ] {
        let fp = generate(name);
        let row = |right: bool| -> Vec<&str> {
            fp.pads
                .iter()
                .filter(|p| (p.at.x > 0.0) == right)
                .map(|p| p.number.as_str())
                .collect()
        };
        let mut left = row(false);
        left.sort_unstable();
        assert_eq!(left, leads, "{name}");
        assert_eq!(row(true), [tab], "{name}");
        assert!(fp.pads[0].at.y > 0.0, "{name}: pin 1 at the top of the row");
    }
}

#[test]
fn crystal_pads_count_from_the_lower_left() {
    let fp = generate("SMD3225-4P");
    assert!(at(&fp, "1").x < 0.0 && at(&fp, "1").y < 0.0);
    assert!(at(&fp, "2").x > 0.0 && at(&fp, "2").y < 0.0);
    assert!(at(&fp, "3").x > 0.0 && at(&fp, "3").y > 0.0);
    assert!(at(&fp, "4").x < 0.0 && at(&fp, "4").y > 0.0);
}

#[test]
fn a_rectangular_qfn_has_more_pads_on_its_long_side() {
    let fp = generate("QFN-20-1EP_3x4mm_P0.5mm");
    let left = fp.pads.iter().filter(|p| p.at.x < -1.2 && p.number != "21");
    assert_eq!(left.count(), 6);
    // Pin 7 starts the bottom row.
    assert!(at(&fp, "7").y < -1.7);
}

/// The pad layouts MDD suggests on page 3 of the same datasheets the outlines come from.
#[test]
fn flat_lead_diodes_match_the_makers_land_pattern() {
    for (name, at, size) in [("SMAF", 1.9, (1.6, 1.8)), ("SMBF", 2.4, (1.8, 2.54))] {
        let fp = generate(name);
        let pad = fp.copper_pads().find(|p| p.number == "2").unwrap();
        assert!((pad.at.x - at).abs() <= 0.25, "{name}: {:?}", pad.at);
        assert!(
            (pad.size.x - size.0).abs() <= 0.4 && (pad.size.y - size.1).abs() <= 0.4,
            "{name}: {:?}",
            pad.size
        );
    }
}

#[test]
fn bodies_lie_between_the_pads() {
    for name in [
        "SOT-523",
        "SOT-723",
        "SOT-563",
        "SMD3225-4P",
        "SMD2012-2P",
        "TO-252-3",
        "TO-263-2",
        "DFN-8-1EP_3x2mm_P0.5mm",
    ] {
        let fp = generate(name);
        let body = zs_gen::body::from_outline(&outline(name), Some(&fp)).unwrap();
        let BodyShape::BoxWithLeads {
            length, width, leads, ..
        } = body.shape
        else {
            panic!("{name}: no leads");
        };
        assert_eq!(leads.len(), fp.copper_pads().count(), "{name}");
        let (lo, hi) = fp.bbox();
        assert!(length <= hi.x - lo.x && width <= hi.y - lo.y + 1.0, "{name}");
    }
}
