use super::*;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn footprints_round_trip_through_the_ir() {
    for f in [
        "SOT-23-5.kicad_mod",
        "SOIC-8_3.9x4.9mm_P1.27mm.kicad_mod",
        "R_0402_1005Metric.kicad_mod",
    ] {
        let a = read_footprint(&fixture(f)).unwrap();
        assert!(!a.pads.is_empty(), "{f}");
        let b = read_footprint(&write_footprint(&a, None)).unwrap();
        assert_eq!(a.pads.len(), b.pads.len(), "{f}");
        for (p, q) in a.pads.iter().zip(&b.pads) {
            assert_eq!(p.number, q.number);
            assert!(
                p.at.dist(q.at) < 1e-6 && (p.size.x - q.size.x).abs() < 1e-6,
                "{f} pad {}",
                p.number
            );
            let sorted = |v: &Vec<Layer>| {
                let mut v = v.clone();
                v.sort();
                v
            };
            assert_eq!(sorted(&p.layers), sorted(&q.layers));
            assert_eq!(p.shape, q.shape);
        }
        assert_eq!(a.graphics.len(), b.graphics.len(), "{f}");
    }
}

#[test]
fn sot23_5_reads_with_y_up() {
    let a = read_footprint(&fixture("SOT-23-5.kicad_mod")).unwrap();
    assert_eq!(a.terminals(), vec!["1", "2", "3", "4", "5"]);
    let p1 = a.pads.iter().find(|p| p.number == "1").unwrap();
    // KiCad puts pin 1 top left in y-down coordinates: negative x, negative y. In the IR it is above the origin.
    assert!(p1.at.x < 0.0 && p1.at.y > 0.0);
    assert!(a.graphics.iter().any(|g| g.layer.role == Role::Courtyard));
}

#[test]
fn derived_symbol_takes_the_base_graphics_and_pins() {
    let s = read_symbol(&fixture("AP2112K-3.3.kicad_sym"), Some("AP2112K-3.3")).unwrap();
    assert_eq!(s.value, "AP2112K-3.3");
    assert_eq!(s.pin_numbers(), vec!["1", "2", "3", "4", "5"]);
    let rec = PartRecord {
        mpn: "AP2112K-3.3TRG1".into(),
        manufacturer: "Diodes".into(),
        ..Default::default()
    };
    let text = write_symbol(&s, &rec, Some("X:SOT-23-5"), &Profile::default());
    let back = read_symbol(&text, None).unwrap();
    assert_eq!(back.pin_numbers(), s.pin_numbers());
    let names = |s: &Symbol| {
        s.pins()
            .map(|p| (p.number.clone(), p.name.clone(), p.direction))
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&back), names(&s));
    assert!(text.contains("\"MPN\""));
}
