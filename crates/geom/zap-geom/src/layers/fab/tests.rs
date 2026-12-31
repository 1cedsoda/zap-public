use super::*;

#[test]
fn profiles_are_found_by_name() {
    assert_eq!(profile("JlcpcbStandard2L"), Some(&JLCPCB_STANDARD_2L));
    assert_eq!(profile("PcbwayStandard"), Some(&PCBWAY_STANDARD));
    assert_eq!(profile("Jlcpcb"), None);
    assert_eq!(names().len(), PROFILES.len());
}

#[test]
fn defaults_meet_their_own_minimums() {
    for p in PROFILES {
        assert!(p.track >= p.min_track, "{}", p.name);
        assert!(p.clearance >= p.min_clearance, "{}", p.name);
        assert!(p.via_drill >= p.min_via_drill, "{}", p.name);
        let ring = Nm((p.via_diameter.0 - p.via_drill.0) / 2);
        assert!(ring >= p.min_via_annular_ring, "{}", p.name);
        for field in p.checked {
            assert!(field.starts_with("min_"), "{}: {field}", p.name);
        }
    }
}

#[test]
fn the_stackup_has_the_profiles_copper_layers() {
    for p in PROFILES {
        assert_eq!(p.stackup().copper().len(), p.copper_layers, "{}", p.name);
    }
}

#[test]
fn four_layers_without_a_stated_stackup_are_those_the_fab_makes() {
    let standard = JLCPCB_STANDARD_4L.stackup();
    assert_eq!(&standard, crate::stack::library::jlc04161h_7628().stackup());
}
