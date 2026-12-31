use super::*;
use zap_geom::layers::{Rel, SideKind};

const LDO: &str = r#"(kicad_symbol_lib (version 20251024)
 (symbol "Child" (extends "Base")
  (property "Value" "Child-3.3" (at 0 0 0)) (property "Footprint" "Pkg:SOT" (at 0 0 0))
  (property "Datasheet" "https://example.org/ds.pdf") (property "Description" "An LDO, \"small\"") (property "ki_keywords" "ldo fixed"))
 (symbol "Base"
  (property "Value" "Base") (property "Description" "the base")
  (symbol "Base_0_1" (rectangle (start -5.08 5.08) (end 5.08 -5.08) (stroke (width 0.254)) (fill (type background))))
  (symbol "Base_1_1"
   (pin power_in line (at -7.62 2.54 0) (length 2.54) (name "VIN") (number "1"))
   (pin power_in line (at 0 -7.62 90) (length 2.54) (name "GND") (number "2"))
   (pin power_in line (at 0 -7.62 90) (length 2.54) (hide yes) (name "GND") (number "4"))
   (pin no_connect line (at 5.08 0 180) (length 2.54) (hide yes) (name "NC") (number "3"))
   (pin power_out line (at 7.62 2.54 180) (length 2.54) (name "VOUT") (number "5"))))
 (symbol "Rail" (power) (property "Value" "+5V")))"#;

const SOT: &str = r#"(footprint "SOT" (layer "F.Cu") (descr "Five pins") (tags "sot small")
 (fp_line (start -2 -2) (end 2 -2) (layer "F.CrtYd") (stroke (width 0.05)))
 (fp_line (start 2 2) (end 2 -2) (layer "F.CrtYd") (stroke (width 0.05)))
 (fp_line (start 2 2) (end -1 2) (layer "F.CrtYd") (stroke (width 0.05)))
 (fp_line (start -1 2) (end -2 -2) (layer "F.CrtYd") (stroke (width 0.05)))
 (fp_line (start -1 -1) (end 1 -1) (layer "F.SilkS") (stroke (width 0.12)))
 (pad "1" smd roundrect (at -1 -0.95) (size 1.2 0.6) (layers "F.Cu" "F.Mask" "F.Paste") (roundrect_rratio 0.25))
 (pad "2" smd rect (at -1 0) (size 2 2) (layers "F.Cu" "F.Mask"))
 (pad "" smd rect (at -1.5 0) (size 0.5 1) (layers "F.Paste"))
 (pad "" smd rect (at -0.5 0) (size 0.5 1) (layers "F.Paste"))
 (pad "3" smd rect (at -1 0.95) (size 1.2 0.6) (layers "F.Cu" "F.Mask" "F.Paste"))
 (pad "4" thru_hole circle (at 1 0.95) (size 1.2 1.2) (drill 0.6) (layers "*.Cu" "*.Mask"))
 (pad "4" thru_hole circle (at 1 1.95) (size 1.2 1.2) (drill 0.6) (layers "*.Cu" "*.Mask"))
 (pad "5" smd oval (at 1 -0.95 90) (size 1.2 0.6) (layers "B.Cu" "B.Mask" "B.Paste"))
 (model "${KICAD10_3DMODEL_DIR}/Pkg.3dshapes/SOT.step" (offset (xyz 0 0 0.1)) (scale (xyz 1 1 1)) (rotate (xyz -90 0 90))))"#;

fn origin(id: &str) -> Origin {
    Origin {
        source: "kicad".to_owned(),
        id: id.to_owned(),
        url: "https://example.org/a".to_owned(),
        licence: "CC-BY-SA-4.0".to_owned(),
        fetched: Date::parse("2026-12-28").unwrap(),
        hash: "sha256:00".to_owned(),
    }
}

#[test]
fn an_index_reads_names_and_words_but_no_units_and_marks_supplies() {
    let all = listed(LDO);
    let names: Vec<(&str, bool)> = all.iter().map(|l| (l.name.as_str(), l.power)).collect();
    assert_eq!(names, [("Child", false), ("Base", false), ("Rail", true)]);
    assert_eq!(all[0].description, "An LDO, \"small\"");
    assert_eq!(
        (all[0].keywords.as_str(), all[0].footprint.as_str()),
        ("ldo fixed", "Pkg:SOT")
    );
    // The value it has of its own, the pins are those of the symbol it extends.
    assert_eq!(
        (all[0].value.as_str(), all[0].extends.as_str(), all[0].pins),
        ("Child-3.3", "Base", 0)
    );
    assert_eq!((all[1].extends.as_str(), all[1].pins), ("", 5));
    let sot = listed(SOT);
    assert_eq!(sot.len(), 1);
    assert_eq!(
        sot[0].pins, 5,
        "two pads of one number are one, windows for paste are none"
    );
    assert_eq!(
        (sot[0].description.as_str(), sot[0].keywords.as_str()),
        ("Five pins", "sot small")
    );
}

#[test]
fn a_symbol_becomes_a_component_that_says_what_is_guessed_and_what_is_unknown() {
    let (footprint, _) = footprint(SOT).unwrap();
    let land = Land {
        name: "SOT_Package",
        footprint: &footprint,
    };
    assert_eq!(parent(LDO, "Child").unwrap().as_deref(), Some("Base"));
    let part = part(
        "Child",
        &[("Child", LDO), ("Base", LDO)],
        &origin("Lib:Child"),
        Some(land),
    )
    .unwrap();
    assert!(part.mismatches.is_empty() && part.losses.is_empty(), "{part:?}");
    let text = &part.text;
    for expected in [
        "/// An LDO, \"small\"\n/// Datasheet: https://example.org/ds.pdf\n",
        "\n  limits(unknown)\n",
        "value: String = \"Child-3.3\"",
        "package: Package = Custom(SOT_Package())",
        "pads: {Pin: PadId} = { vin: 1, gnd: [2, 4], vout: 5 }",
        "unconnected: PadId = 3",
        "symbol: Symbol = Box { left: [[vin]], right: [[vout]], bottom: [[gnd]] }",
        "is a guess",
        "port gnd: Net is Return",
        "status: checked",
        "use ./sot_package::SOT_Package",
    ] {
        assert!(text.contains(expected), "{expected}\n{text}");
    }
}

#[test]
fn pins_and_pads_that_do_not_fit_are_named_and_leave_the_status() {
    let (mut footprint, _) = footprint(SOT).unwrap();
    footprint.pads[0].number = "9".to_owned();
    let land = Land {
        name: "SOT_Package",
        footprint: &footprint,
    };
    let part = part("Base", &[("Base", LDO)], &origin("Lib:Base"), Some(land)).unwrap();
    assert_eq!(part.mismatches, ["the pin 1 has no pad", "the pad 9 has no pin"]);
    assert!(part.text.contains("status: imported") && part.text.contains("vin: []"));
}

#[test]
fn units_drawn_at_one_place_keep_their_pins_apart() {
    const DUAL: &str = r#"(kicad_symbol_lib (version 20251024)
 (symbol "Dual" (property "Value" "Dual")
  (symbol "Dual_1_1"
   (pin input line (at -7.62 -2.54 0) (length 2.54) (name "-") (number "2"))
   (pin output line (at 7.62 0 180) (length 2.54) (name "~") (number "1"))
   (pin output line (at 7.62 0 180) (length 2.54) (name "~") (number "9")))
  (symbol "Dual_2_1"
   (pin input line (at -7.62 -2.54 0) (length 2.54) (name "-") (number "6"))
   (pin input line (at -7.62 -2.54 0) (length 2.54) (hide yes) (name "-") (number "10")))
  (symbol "Dual_3_1"
   (pin power_in line (at 0 -7.62 90) (length 2.54) (name "V-") (number "4")))))"#;
    let node = symbol_in(DUAL, "Dual").unwrap().unwrap();
    let symbol = LibSymbol::parse(&node);
    let (ports, _) = ports(&symbol);
    let pads: Vec<Vec<String>> = ports.into_iter().map(|j| j.pads).collect();
    let has = |numbers: &[&str]| pads.iter().any(|p| p == numbers);
    assert!(has(&["2"]) && has(&["6", "10"]) && has(&["4"]), "{pads:?}");
    assert_eq!(pads.len(), 5, "{pads:?}");
}

#[test]
fn a_drawing_whose_pins_meet_on_the_grid_becomes_a_box_and_says_so() {
    let symbol = |second: &str| {
        format!(
            r#"(kicad_symbol_lib (version 20251024)
 (symbol "Relay" (property "Value" "Relay")
  (symbol "Relay_1_1" (polyline (pts (xy -2.54 0) (xy 2.54 2.54)))
   (pin passive line (at 0 5.08 270) (length 2.54) (name "A") (number "1"))
   (pin passive line (at {second} 5.08 270) (length 2.54) (name "B") (number "2"))
   (pin passive line (at 0 -5.08 90) (length 2.54) (name "C") (number "3")))))"#
        )
    };
    let read = |text: &str| part("Relay", &[("Relay", text)], &origin("a:Relay"), None).unwrap();
    let apart = read(&symbol("2.54"));
    assert!(apart.text.contains("symbol Relay_Symbol()"), "{}", apart.text);
    let close = read(&symbol("0.635"));
    assert!(!close.text.contains("Relay_Symbol"), "{}", close.text);
    assert!(close.losses.iter().any(|l| l.kind == "symbol.drawing"));
}

#[test]
fn a_drawing_shows_signs_of_pins_and_what_is_filled_but_no_line_without_a_width() {
    const GATE: &str = r#"(kicad_symbol_lib (version 20251024)
 (symbol "Gate" (property "Value" "Gate")
  (symbol "Gate_1_1"
   (polyline (pts (xy -5.08 5.08) (xy 5.08 0) (xy -5.08 -5.08) (xy -5.08 5.08)) (stroke (width 0)))
   (polyline (pts (xy 0 1) (xy 0 0) (xy 1 0.5) (xy 0 0.8)) (stroke (width 0.2)) (fill (type outline)))
   (polyline (pts (xy 2 0) (xy 3 0)) (stroke (width 0.2)) (fill (type outline)))
   (rectangle (start -6 6) (end 6 -6) (stroke (width -0.0001)) (fill (type background)))
   (pin input clock (at -7.62 0 0) (length 2.54) (name "") (number "1"))
   (pin output inverted (at 7.62 0 180) (length 2.54) (name "") (number "2"))
   (pin input input_low (at 0 7.62 270) (length 5.08) (name "") (number "3")))))"#;
    let gate = part("Gate", &[("Gate", GATE)], &origin("a:Gate"), None).unwrap();
    let lines: Vec<&str> = gate
        .text
        .lines()
        .filter(|l| l.starts_with("  let line_"))
        .collect();
    let has = |what: &str| assert!(gate.text.contains(what), "no {what} in {}", gate.text);
    assert_eq!(lines.len(), 6, "{lines:#?}");
    has("polygon([(0mm, 1mm), (0mm, 0mm), (1mm, 0.5mm), (0mm, 0.8mm)])), width: 0mm, filled: true)");
    has("polyline([(0mm, 1mm), (0mm, 0mm), (1mm, 0.5mm), (0mm, 0.8mm)]), width: 0.2mm)");
    has("polyline([(-5.08mm, 0.635mm), (-3.81mm, 0mm), (-5.08mm, -0.635mm)])");
    has("circle(d: 1.27mm, center: (5.715mm, 0mm))");
    has("at: (7.62mm, 0mm), edge: right, lead: 1.27mm)");
    let said: Vec<&str> = gate.losses.iter().map(|l| l.kind).collect();
    assert_eq!(said, ["symbol.pin"]);
}

#[test]
fn a_footprint_keeps_its_outline_its_far_pads_and_the_windows_of_its_stencil() {
    let (footprint, losses) = footprint(SOT).unwrap();
    assert_eq!(footprint.pads.len(), 6);
    assert_eq!(footprint.courtyard.len(), 4);
    assert!(
        footprint
            .courtyard
            .contains(&Point2::new(Nm(-1_000_000), Nm(-2_000_000)))
    );
    assert_eq!(footprint.pad("2").unwrap().paste, None);
    let windows: Vec<_> = footprint.areas.iter().map(|a| (a.kind, a.rel)).collect();
    assert_eq!(windows, [(SideKind::Paste, Rel::Near); 2]);
    assert!(losses.is_empty(), "{losses:?}");
    let package = package(
        "SOT_Package",
        SOT,
        &origin("Pkg:SOT"),
        Some("/models/SOT.step"),
        false,
    )
    .unwrap();
    for expected in [
        "package SOT_Package() -> [layout, body] {",
        "let p1 = pad(\"1\", shape: rect(1.2mm, 0.6mm, radius: 0.15mm), at: (-1mm, 0.95mm))",
        "pasted: false",
        "marking(paste(near), shape: ",
        "let p4_2 = pad(\"4\"",
        "layers: far",
        "body(step(\"/models/SOT.step\"), at: (0mm, 0mm, 0.1mm), rot: 270deg, tilt: (90deg, 0deg))",
        "status: imported",
    ] {
        assert!(package.text.contains(expected), "{expected}\n{}", package.text);
    }
}

#[test]
fn stacked_numbers_are_every_pad() {
    assert_eq!(pad_id(&["33".to_owned(), "MP".to_owned()]), r#"["33", "MP"]"#);
    assert_eq!(pad_id(&["33".to_owned(), "34".to_owned()]), "[33, 34]");
    assert_eq!(numbers("[1,3-5,A1-A2]"), ["1", "3", "4", "5", "A1", "A2"]);
    assert_eq!(numbers("A1"), ["A1"]);
    assert!(numbers("").is_empty());
}
