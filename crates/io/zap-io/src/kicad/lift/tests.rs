use super::*;
use crate::kicad::connect::load;

const ROOT: &str = include_str!("../../../tests/fixtures/hier/root.kicad_sch");
const CHILD: &str = include_str!("../../../tests/fixtures/hier/child.kicad_sch");

fn file<'a>(out: &'a Output, path: &str) -> &'a str {
    out.files
        .iter()
        .find(|(p, _)| p == path)
        .map(|(_, t)| t.as_str())
        .unwrap_or_else(|| panic!("no {path}"))
}

#[test]
fn schematic_becomes_components_instances_and_nets() {
    let loaded = load("root.kicad_sch", ROOT, &|n| {
        (n == "child.kicad_sch").then(|| CHILD.to_owned())
    })
    .unwrap();
    let out = lift(&Input {
        name: "demo".to_owned(),
        schematic: Some(loaded),
        board: None,
    });
    let library = file(&out, "src/components.zap");
    for text in [
        "component Device_R(",
        "/// Resistor",
        "pads: {Pin: PadId} = { p1: 1, p2: 2 },",
        "symbol: Symbol = Resistor,",
        "lcsc: String = \"\",",
        "component Amp_Buf(",
        "port in_: Net is Input",
        "port out_: Net is Output",
        "port vcc: Net is SupplyIn",
        "port gnd: Net is Return",
        "symbol: Symbol = Box { left: [[in_]], right: [[out_]], bottom: [[gnd]] },",
    ] {
        assert!(library.contains(text), "{text}: {library}");
    }
    let main = file(&out, "src/main.zap");
    assert!(main.contains("net gnd is Return"));
    // The sheet is there twice, once with its input on the ground.
    assert!(
        main.contains("let a = Child() { in_: mid, out_: out_, vcc: vcc }"),
        "{main}"
    );
    assert!(
        main.contains("let b = Child() { in_: gnd, out_: out_, vcc: vcc }"),
        "{main}"
    );
    let child = file(&out, "src/sheets/child.zap");
    assert!(child.contains("  port in_: Net\n"), "{child}");
    assert!(child.contains("port vcc: Net is SupplyIn"), "{child}");
    assert!(child.contains("let R = Device_R(value: \"1k\") {"), "{child}");
    assert!(child.contains("gnd: nc"), "{child}");
    assert!(
        main.contains("let R1 = Device_R(value: \"10k\", lcsc: \"C25804\") { p1: mid, p2: gnd }"),
        "{main}"
    );
    let sch = file(&out, "src/main.sch.zap");
    assert!(sch.contains("place(R1, at: (50.8mm, -50.8mm))"));
    assert!(sch.contains("label(gnd, style: ground)"));
    assert!(sch.contains("label(out_, style: output)"));
    let sch = file(&out, "src/sheets/child.sch.zap");
    assert!(
        sch.contains("place(R, at: (30.48mm, -30.48mm), rot: 90deg)"),
        "{sch}"
    );
    assert!(file(&out, "zap.toml").contains("name = \"demo\"\n"));
    let contexts = file(&out, "src/contexts.zap");
    assert!(!contexts.contains("target"));
    for (path, reference) in [("a.R", "R2"), ("b.R", "R3"), ("a.U", "U1"), ("b.U", "U2")] {
        let line = format!("designate({path}, \"{reference}\")");
        assert!(contexts.contains(&line), "{line}: {contexts}");
    }
    assert_eq!(out.stats.instances, 5);
}

#[test]
fn board_alone_gives_parts_from_footprints_and_explicit_copper() {
    let board = crate::kicad::read_board(crate::kicad::pcb::tests::SMALL).unwrap();
    let out = lift(&Input {
        name: "small".to_owned(),
        schematic: None,
        board: Some(board),
    });
    let main = file(&out, "src/main.zap");
    assert!(main.contains("component Fp_R_0603_1608Metric("), "{main}");
    assert!(main.contains("let R1 = Fp_R_0603_1608Metric(value: \"10k\", package: Fixed(\"R_0603_1608Metric\")) {\n    p1: mid, p2: gnd,\n  }"), "{main}");
    let pcb = file(&out, "src/main.pcb.zap");
    assert!(
        pcb.contains("place(R1, at: (10mm, -20mm), rot: 90deg, locked: true)"),
        "{pcb}"
    );
    assert!(
        pcb.contains("place(R2, at: (20mm, -20mm), side: bottom, locked: true)"),
        "{pcb}"
    );
    assert!(pcb.contains("place(J1, at: (30mm, -10mm), rot: 45deg, locked: true)"));
    assert!(
        pcb.contains("board_outline(polygon([(0mm, 0mm), (40mm, 0mm), (40mm, -30mm), (0mm, -30mm)]))"),
        "{pcb}"
    );
    assert!(pcb.contains("let zone_1 = zone(gnd, on: bottom, area: polygon(["));
    assert!(pcb.contains("clearance: 0.4mm, connect: thermal(spoke: 0.35mm, gap: 0.3mm))"));
    // R1's pad to the via, the via to R2's pad on the bottom, and the stub from the via.
    assert!(pcb.contains("let trk_1 = track([R1.p1], width: 0.25mm, path: [\n  node(id: \"n1\", at: (10mm, -15mm)), via(id: \"v2\", at: (15mm, -15mm)),\n])"), "{pcb}");
    assert!(
        pcb.contains("let trk_2 = track([R2.p1, trk_1.v2], width: 0.25mm, on: bottom, path: [\n  node(id: \"n1\", at: (20.825mm, -15mm)),\n])"),
        "{pcb}"
    );
    assert!(
        pcb.contains(
            "let trk_3 = track([trk_1.v2], width: 0.3mm, path: [node(id: \"n1\", at: (15mm, -12mm))])"
        ),
        "{pcb}"
    );
    assert_eq!(out.stats.tracks, 3);
    assert_eq!(out.footprints.len(), 2);
    assert!(
        file(&out, "footprints/R_0603_1608Metric.kicad_mod").starts_with("(footprint \"R_0603_1608Metric\"")
    );
}

#[test]
fn a_four_layer_board_keeps_inner_tracks_zones_and_via_sizes() {
    let text = crate::kicad::pcb::tests::SMALL
        .replace(
            r#"(layers (0 "F.Cu" signal) (31 "B.Cu" signal)"#,
            r#"(layers (0 "F.Cu" signal) (1 "In1.Cu" signal) (2 "In2.Cu" signal) (31 "B.Cu" signal)"#,
        )
        .replace("(size 0.6) (drill 0.3)", "(size 0.45) (drill 0.2)")
        .replace(
            r#"(end 20.825 15) (width 0.25) (layer "B.Cu")"#,
            r#"(end 20.825 15) (width 0.25) (layer "In1.Cu")"#,
        )
        .replace(r#"(layer "B.Cu") (uuid "z")"#, r#"(layer "In2.Cu") (uuid "z")"#);
    let board = crate::kicad::read_board(&text).unwrap();
    let out = lift(&Input {
        name: "four".to_owned(),
        schematic: None,
        board: Some(board),
    });
    let pcb = file(&out, "src/main.pcb.zap");
    assert!(pcb.contains("zone(gnd, on: inner(2), area: polygon(["), "{pcb}");
    assert!(pcb.contains("width: 0.25mm, on: inner(1)"), "{pcb}");
    assert!(pcb.contains("drill: 0.2mm, diameter: 0.45mm"), "{pcb}");
    assert!(file(&out, "src/contexts.zap").contains("target: JlcpcbStandard4L"));
    assert!(
        !out.losses
            .iter()
            .any(|l| l.kind == "board.inner_layer" || l.kind == "board.via_size"),
        "{:?}",
        out.losses
    );
}

#[test]
fn vias_keep_their_kind_and_span() {
    let text = crate::kicad::pcb::tests::SMALL
        .replace(
            r#"(layers (0 "F.Cu" signal) (31 "B.Cu" signal)"#,
            r#"(layers (0 "F.Cu" signal) (1 "In1.Cu" signal) (2 "In2.Cu" signal) (31 "B.Cu" signal)"#,
        )
        .replace(
            r#"(end 20.825 15) (width 0.25) (layer "B.Cu")"#,
            r#"(end 20.825 15) (width 0.25) (layer "In1.Cu")"#,
        );
    let lifted = |layers: &str| {
        let via = text.replace("(via (at 15 15)", "(via micro (at 15 15)");
        let via = via.replace(
            r#"(drill 0.3) (layers "F.Cu" "B.Cu")"#,
            &format!("(drill 0.3) (layers {layers})"),
        );
        assert_ne!(via, text);
        let out = lift(&Input {
            name: "kinds".to_owned(),
            schematic: None,
            board: Some(crate::kicad::read_board(&via).unwrap()),
        });
        let lost = out.losses.iter().any(|l| l.kind == "board.via_kind");
        (file(&out, "src/main.pcb.zap").to_owned(), lost)
    };
    let (pcb, lost) = lifted(r#""F.Cu" "In1.Cu""#);
    assert!(
        pcb.contains("at: (15mm, -15mm), span: (top, inner(1)), kind: micro)"),
        "{pcb}"
    );
    assert!(!lost);
    let (pcb, lost) = lifted(r#""F.Cu" "In7.Cu""#);
    assert!(!pcb.contains("kind:"), "{pcb}");
    assert!(lost);
}
