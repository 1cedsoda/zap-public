use super::*;

fn four() -> LayerStack {
    zap_geom::stack::library::jlc04161h_7628()
}

fn on_top(width: i64, gap: Option<i64>) -> (LayerStack, CrossSection) {
    let stack = four();
    let copper = stack.stackup().copper();
    let section = CrossSection {
        signal: copper[0],
        width: Nm(width),
        gap: gap.map(Nm),
        planes: vec![copper[1]],
    };
    (stack, section)
}

/// Hammerstad's formulas give a trace of 0.375 mm 50 Ω and, with the coupling factor of IPC-2141A, a pair of 0.3 mm with a
/// gap of 0.2 mm 91 Ω, both without solder mask, which takes some percent away.
#[test]
fn a_shape_has_the_impedance_it_was_made_for() {
    for (gap, ohms, by_hand) in [(None, 50.0, 375_000.0), (Some(200_000), 90.0, 300_000.0)] {
        let (stack, section) = on_top(0, gap);
        let shape = shape(&stack, &section, ohms).expect("a width");
        let back = FieldLines.values(
            &stack,
            &CrossSection {
                width: shape.width,
                ..section
            },
        );
        let found = back.expect("a line").impedance;
        assert!((found.nominal - ohms).abs() < 0.5, "{shape:?}: {found:?}");
        assert!(found.low <= ohms && ohms <= found.high, "{found:?}");
        let share = shape.width.0 as f64 / by_hand;
        assert!((0.9..=1.0).contains(&share), "{shape:?}");
        assert_eq!(shape.width.0 % STEP, 0);
        assert_eq!(shape.gap, gap.map(Nm));
    }
}

#[test]
fn a_line_without_a_plane_has_no_values() {
    let (stack, section) = on_top(200_000, None);
    let alone = CrossSection {
        planes: Vec::new(),
        ..section
    };
    assert_eq!(FieldLines.values(&stack, &alone), None);
    assert!(shape(&stack, &alone, 50.0).is_err());
}
