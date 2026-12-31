use zap_base::num::{Nm, Point2};
use zap_geom::footprint::PadKind;
use zap_geom::layers::SideKind;

use super::*;
use crate::kicad::library::{footprint, listed};

fn file(kind: &str, about: &str, shapes: &[&str]) -> String {
    let shapes: Vec<String> = shapes.iter().map(|s| Value::from(*s).to_string()).collect();
    format!(
        r#"{{"head":{{"docType":"{kind}","x":"4000","y":3000,"c_para":{{{about}}}}},"shape":[{}]}}"#,
        shapes.join(",")
    )
}

fn one(text: &str) -> Converted {
    let mut all = read(text);
    assert_eq!(all.len(), 1, "{text}");
    all.remove(0)
}

fn um(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000), Nm(y * 1_000))
}

#[test]
fn a_footprint_keeps_its_pads_holes_and_lines() {
    let text = file(
        "4",
        r#""package":"SOT/X""#,
        &[
            // 10 units are 2.54 mm, and y points down.
            "PAD~RECT~4010~3010~4~8~1~~1~0~4008 3006 4012 3006 4012 3014 4008 3014~90~g1~0~~Y~0~0~0.4~4010,3010",
            "PAD~OVAL~3990~3000~4~8~11~GND~2~1~~0~g2~6~~Y~0~0~0.4~3990,3000",
            "PAD~POLYGON~4000~3020~4~4~1~~3~0~3998 3018 4002 3018 4002 3022~0~g3~0~~Y~0~0~0.4~4000,3020",
            "HOLE~4000~2990~2~g4~0",
            "TRACK~1~3~~4000 3000 4010 3000 4010 3010~g5~0",
            "SOLIDREGION~5~~M 3999 2999 L 4001 2999 L 4001 3001 Z ~solid~g6~~~~0",
            "SOLIDREGION~100~~M 3999 2999 L 4001 2999 L 4001 3001 Z ~solid~g7~~~~0",
            r#"SVGNODE~{"layerid":"19","attrs":{"c_etype":"outline3D"}}"#,
            r#"SVGNODE~{"layerid":"3","attrs":{}}"#,
        ],
    );
    let of = one(&text);
    assert_eq!((of.kind, of.name.as_str()), (Kind::Footprint, "SOT_X"));
    let (fp, losses) = footprint(&of.text).unwrap();
    let numbers: Vec<&str> = fp.pads.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["1", "2", "3", ""]);
    let [turned, slot, polygon, hole] = &fp.pads[..] else {
        panic!("{:?}", fp.pads)
    };
    assert_eq!(turned.center, um(2_540, -2_540));
    assert_eq!(turned.size, (Nm(2_032_000), Nm(1_016_000)), "a quarter turn");
    assert_eq!((turned.mask, turned.paste), (Nm(101_600), Some(Nm(0))));
    let PadKind::Plated(drill) = slot.kind else {
        panic!("{:?}", slot.kind)
    };
    assert_eq!(drill.size, (Nm(508_000), Nm(1_524_000)), "along the longer side");
    let outline = polygon.polygon.as_ref().unwrap();
    assert!(outline.contains(&um(508, -5_588)), "{outline:?}");
    assert!(matches!(hole.kind, PadKind::Hole(_)));
    assert_eq!((hole.center, hole.size.0), (um(0, 2_540), Nm(1_016_000)));
    let ends: Vec<_> = fp.silk.iter().map(|l| l.points.clone()).collect();
    assert_eq!(
        ends,
        [[um(0, 0), um(2_540, 0)], [um(2_540, 0), um(2_540, -2_540)]]
    );
    assert_eq!(
        fp.areas.iter().map(|a| a.kind).collect::<Vec<_>>(),
        // The mask is open around the hole, on both sides.
        [SideKind::Mask, SideKind::Mask, SideKind::Paste]
    );
    // The picture on the silkscreen is told, the outline of the 3D model is not.
    assert_eq!(losses.len(), 1, "{losses:?}");
}

#[test]
fn a_symbol_brings_its_pins_and_the_part_that_is_bought() {
    let about = r#""name":"AP2112K","package":"SOT/X","BOM_Manufacturer":"Diodes","Manufacturer Part":"AP2112K-3.3TRG1""#;
    let text = file(
        "2",
        about,
        &[
            "R~3980~2990~~~40~20~#880000~1~0~none~g1~0~",
            // The line of a pin starts at its tip or at the body.
            "P~show~4~1~3970~3000~180~g2~0^^3970~3000^^M 3970 3000 h 10~#880000^^1~3982~3003~0~VIN~start~~~#0000FF^^1~3979~2999~0~1~end~~~#0000FF^^0~3977~3000^^0~M 3980 3003 L 3983 3000 L 3980 2997",
            "P~show~0~2~4000~3020~270~g3~0^^4000~3020^^M 4000 3010 v 10~#880000^^1~0~0~0~GND~start^^1~0~0~0~2~end^^0~0~0^^0~",
            "A~M 3990 3000 A 10 10 0 0 1 4010 3000~~#880000~1~0~none~g4~0",
            "E~4000~3000~5~5~#880000~1~0~#880000~g5~0",
        ],
    );
    let of = one(&text);
    assert_eq!(of.kind, Kind::Symbol);
    for expected in [
        r#"(pin power_in line (at -7.62 0 0) (length 2.54) (name "VIN") (number "1"))"#,
        r#"(pin unspecified line (at 0 -5.08 90) (length 2.54) (name "GND") (number "2"))"#,
        r#"(property "Manufacturer" "Diodes")"#,
        r#"(property "MPN" "AP2112K-3.3TRG1")"#,
        "(fill (type outline))",
    ] {
        assert!(of.text.contains(expected), "{expected}\n{}", of.text);
    }
    let all = listed(&of.text);
    assert_eq!(
        (all.len(), all[0].pins, all[0].footprint.as_str()),
        (1, 2, "SOT_X")
    );
}

#[test]
fn a_symbol_with_its_footprint_is_two_and_a_board_is_none() {
    let symbol = file("2", r#""name":"A""#, &[]);
    let footprint = file("4", r#""package":"B""#, &[]);
    let sold = format!(
        r#"{{"title":"A","dataStr":{symbol},"packageDetail":{{"title":"B","dataStr":{}}}}}"#,
        Value::from(footprint)
    );
    let kinds: Vec<Kind> = read(&sold).iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [Kind::Symbol, Kind::Footprint]);
    assert!(read(&file("3", "", &[])).is_empty() && read("{}").is_empty() && read("no").is_empty());
}
