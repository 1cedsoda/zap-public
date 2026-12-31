use super::*;
use crate::altium::pcb::{Component, Figure, Pad, Plane, Polygon, Region, Rule, Shape as Form};
use crate::altium::record::Record;

/// A thousandth of an inch in Altium's units.
const MIL: i64 = 10_000;

fn at(x: i64, y: i64) -> At {
    At {
        x: x * MIL,
        y: y * MIL,
    }
}

fn corners(points: &[(i64, i64)]) -> Vec<Corner> {
    points
        .iter()
        .map(|&(x, y)| Corner {
            at: at(x, y),
            through: None,
        })
        .collect()
}

fn on(layer: u8, net: Option<usize>, component: Option<usize>) -> Common {
    Common {
        layer,
        net,
        component,
        ..Common::default()
    }
}

fn pad(name: &str, x: i64, y: i64, net: Option<usize>, component: usize) -> Pad {
    let figure = Figure {
        shape: Form::Rect,
        size: (40 * MIL, 40 * MIL),
        offset: At::default(),
    };
    Pad {
        common: on(TOP, net, Some(component)),
        name: name.to_owned(),
        at: at(x, y),
        angle: Angle::ZERO,
        figures: [figure; 3],
        hole: 0,
        slot: None,
        square: false,
        plated: true,
        mask: 4 * MIL,
        paste: 0,
        plane: Plane::default(),
        layered: false,
    }
}

fn component(name: &str, x: i64, net_tie: bool) -> Component {
    Component {
        designator: name.to_owned(),
        pattern: "TWO".to_owned(),
        at: at(x, 500),
        bottom: false,
        angle: Angle::ZERO,
        unique: String::new(),
        net_tie,
    }
}

/// Two parts of two pads, 1000 by 1000 mil, on two layers: R1 from A to B at 300, R2 from B to A at 700.
fn board() -> pcb::Board {
    let copper = |layer, name: &str| Stacked::Copper {
        layer,
        name: name.to_owned(),
        thickness: 14_000,
    };
    let core = Stacked::Dielectric {
        name: "Core".to_owned(),
        height: 60 * MIL,
        constant: 4_200,
        material: "FR-4".to_owned(),
        kind: 1,
    };
    pcb::Board {
        outline: corners(&[(0, 0), (1000, 0), (1000, 1000), (0, 1000)]),
        stack: vec![copper(TOP, "Top Layer"), core, copper(BOTTOM, "Bottom Layer")],
        nets: vec!["A".to_owned(), "B".to_owned()],
        components: vec![component("R1", 300, false), component("R2", 700, false)],
        pads: vec![
            pad("1", 250, 500, Some(0), 0),
            pad("2", 350, 500, Some(1), 0),
            pad("1", 650, 500, Some(1), 1),
            pad("2", 750, 500, Some(0), 1),
        ],
        ..pcb::Board::default()
    }
}

fn lifted(board: pcb::Board) -> (String, Output) {
    let out = lift(&Input {
        name: "x".to_owned(),
        file: "x.PcbDoc".to_owned(),
        design: None,
        board: Some(board),
    });
    let pcb = out
        .files
        .iter()
        .find(|(name, _)| name == "src/main.pcb.zap")
        .map(|(_, text)| text.clone());
    (pcb.unwrap(), out)
}

fn track(from: (i64, i64), to: (i64, i64), common: Common) -> pcb::Track {
    pcb::Track {
        common,
        ends: [at(from.0, from.1), at(to.0, to.1)],
        width: 10 * MIL,
    }
}

fn region(points: &[(i64, i64)], common: Common) -> Region {
    Region {
        common,
        index: 0,
        kind: 0,
        through_board: false,
        pad: None,
        outline: corners(points),
        holes: Vec::new(),
    }
}

fn pour(name: &str, net: usize) -> Polygon {
    Polygon {
        name: name.to_owned(),
        layer: TOP,
        net: Some(net),
        outline: corners(&[(10, 10), (990, 10), (990, 990), (10, 990)]),
        plane: false,
        hatched: false,
        islands: false,
        order: 0,
    }
}

fn clearance(name: &str, priority: i64, scopes: [&str; 2], gap: &str) -> Rule {
    Rule {
        kind: "Clearance".to_owned(),
        name: name.to_owned(),
        enabled: true,
        priority,
        scopes: scopes.map(str::to_owned),
        outline: Vec::new(),
        record: Record::parse(format!("|GAP={gap}").as_bytes()),
    }
}

#[test]
fn a_board_alone_is_a_project_with_its_parts_and_tracks() {
    let mut b = board();
    b.tracks
        .push(track((350, 500), (650, 500), on(TOP, Some(1), None)));
    let (pcb, out) = lifted(b);
    assert!(
        pcb.contains("place(R1, at: (7.62mm, 12.7mm), locked: true)"),
        "{pcb}"
    );
    assert!(pcb.contains("track([R1.p2, R2.p1], width: 0.254mm"), "{pcb}");
    assert_eq!((out.stats.instances, out.stats.nets, out.stats.tracks), (2, 2, 1));
    // Both are one footprint.
    assert_eq!(out.stats.footprints, 1);
}

#[test]
fn a_track_that_goes_nowhere_is_a_dot_and_a_full_circle_a_ring() {
    let dot = dot(at(100, 100), 5 * MIL);
    let middle = pt(at(100, 100));
    let far = |p: &Pt| (((p.x - middle.x) as f64).powi(2) + ((p.y - middle.y) as f64).powi(2)).sqrt();
    assert!(dot.iter().all(|p| (127_000.0..127_700.0).contains(&far(p))));

    let mut b = board();
    let common = on(33, None, None);
    b.arcs.push(pcb::Arc {
        common,
        center: at(500, 800),
        radius: 50 * MIL,
        start: Angle::ZERO,
        sweep: Angle(FULL_TURN),
        width: 5 * MIL,
    });
    let (pcb, _) = lifted(b);
    // Two halves, each from one side to the other.
    assert_eq!(pcb.matches("line(on: silk(top)").count(), 2, "{pcb}");
    assert!(
        pcb.contains("(13.97mm, 20.32mm)") && pcb.contains("(11.43mm, 20.32mm)"),
        "{pcb}"
    );
}

#[test]
fn what_is_drawn_on_a_mechanical_layer_is_reported() {
    let mut b = board();
    b.tracks.push(track((100, 100), (200, 100), on(57, None, None)));
    let (_, out) = lifted(b);
    assert!(out.losses.iter().any(|l| l.kind == "board.mechanical"));
}

#[test]
fn the_assembly_drawing_is_that_of_the_parts_and_of_the_board() {
    let mut b = board();
    let assembly = Purpose::Assembly { bottom: false };
    b.purposes = [(57, assembly)].into();
    b.tracks
        .push(track((200, 450), (300, 450), on(57, None, Some(0))));
    b.tracks.push(track((100, 100), (200, 100), on(57, None, None)));
    let (pcb, out) = lifted(b);
    assert!(
        pcb.contains("line(on: assembly(top), shape: polyline([(2.54mm, 2.54mm)"),
        "{pcb}"
    );
    let drawn = |file: &&(String, String)| file.1.contains("F.Fab");
    assert_eq!(out.files.iter().filter(drawn).count(), 1);
    assert!(!out.losses.iter().any(|l| l.kind == "board.mechanical"));
}

fn text(said: &str, (x, y): (i64, i64), layer: u8) -> pcb::Text {
    pcb::Text {
        common: on(layer, None, None),
        at: at(x, y),
        height: 60 * MIL,
        angle: Angle::ZERO,
        mirrored: false,
        pen: 6 * MIL,
        is_font: false,
        text: said.to_owned(),
        is_designator: false,
        is_comment: false,
    }
}

#[test]
fn texts_are_drawn_on_the_silkscreen_and_notes_on_the_layers_for_them() {
    let mut b = board();
    b.purposes = [(58, Purpose::Notes)].into();
    b.texts = vec![
        // An L from its lower left corner, as high as the text.
        text("L", (100, 100), 33),
        pcb::Text {
            mirrored: true,
            ..text("L", (100, 100), 34)
        },
        text("4 layers", (200, 500), 58),
        text("1.", (100, 502), 58),
        text("FAB NOTES", (100, 700), 58),
        text(".Layer_Name", (100, 700), 33),
        text("'.Designator'", (100, 700), 58),
        text("GND", (100, 700), TOP),
        text("7", (100, 700), 57),
    ];
    let (pcb, out) = lifted(b);
    let file = |name: &str| &out.files.iter().find(|(path, _)| path == name).unwrap().1;
    // 60 mil are 1.524 mm; the font is four wide where it is six high.
    let d = "d=\"M2.54 -4.064L2.54 -2.54L3.556 -2.54\"";
    assert!(
        file("assets/silk_top.svg").contains(d),
        "{}",
        file("assets/silk_top.svg")
    );
    let d = "d=\"M2.54 -4.064L2.54 -2.54L1.524 -2.54\"";
    assert!(file("assets/silk_bottom.svg").contains(d));
    // The corner of the drawing is a pen's width beside the text.
    let call = "marking(on: silk(top), shape: import_shape(\"/assets/silk_top.svg\").painted().translate(by: (2.3876mm, 2.3876mm)))";
    assert!(pcb.contains(call) && pcb.contains("/// The texts `L`."), "{pcb}");
    assert!(pcb.contains("\"FAB NOTES / 1. 4 layers\""), "{pcb}");
    let said: Vec<_> = out.losses.iter().map(|l| (l.kind, l.message.as_str())).collect();
    for expected in [
        ("board.text", "texts on copper are not drawn: `GND`"),
        (
            "board.text",
            "texts that Altium fills in are not drawn: `.Layer_Name`",
        ),
        (
            "board.mechanical_text",
            "1 texts on layers that are neither for notes nor for the assembly are not imported",
        ),
    ] {
        assert!(said.contains(&expected), "{said:?}");
    }
}

#[test]
fn a_keepout_says_what_it_is_against() {
    let square = [(100, 100), (200, 100), (200, 200), (100, 200)];
    let against = |bits| {
        let mut b = board();
        b.regions.push(region(
            &square,
            Common {
                keepout: true,
                against: bits,
                ..on(TOP, None, None)
            },
        ));
        lifted(b)
    };
    assert!(against(31).0.contains("on: [top], of: copper)"));
    assert!(against(pcb::VIAS | 8).0.contains("on: [top], of: vias)"));
    let (pcb, out) = against(24);
    assert!(!pcb.contains("keepout("));
    assert!(out.losses.iter().any(|l| l.kind == "board.keepout"));
}

#[test]
fn a_keepout_does_not_hold_where_copper_is_drawn() {
    let square = [(100, 100), (200, 100), (200, 200), (100, 200)];
    let beside = |layer| {
        let mut b = board();
        let keepout = Common {
            keepout: true,
            against: 31,
            ..on(TOP, None, None)
        };
        b.regions.push(region(&square, keepout));
        b.regions.push(region(&square, on(layer, Some(0), None)));
        let (pcb, out) = lifted(b);
        let call = pcb.lines().find(|l| l.contains("keepout(")).unwrap().to_owned();
        (
            call.contains(" - polygon("),
            out.losses.iter().any(|l| l.kind == "board.in_keepout"),
        )
    };
    assert_eq!(beside(TOP), (true, true));
    assert_eq!(beside(BOTTOM), (false, false));
}

#[test]
fn a_pour_stays_further_from_the_nets_a_rule_names() {
    let mut b = board();
    b.polygons.push(pour("P", 0));
    b.rules = vec![
        clearance("all", 2, ["All", "All"], "10mil"),
        clearance("far", 1, ["InNamedPolygon('P')", "InNet('B')"], "50mil"),
    ];
    let (near, _) = lifted(b.clone());
    // The two pads of B are cut out, 50 mil further.
    let zone = near.split("zone(").nth(1).unwrap();
    assert_eq!(zone.matches(" - polygon(").count(), 2, "{zone}");
    assert!(zone.contains("clearance: 0.254mm"));
    b.rules.pop();
    assert!(!lifted(b).0.contains(" - polygon("));
}

#[test]
fn a_net_tie_is_meant_to_join_its_nets() {
    let mut b = board();
    b.components[0].net_tie = true;
    let (pcb, _) = lifted(b);
    assert_eq!(pcb.matches("waive(\"drc.short\"").count(), 1, "{pcb}");
    assert!(pcb.contains("the net tie R1 joins A and B on purpose"));
}

#[test]
fn copper_over_a_pad_without_a_net_belongs_to_the_pad() {
    let mut b = board();
    b.pads[0].common.net = None;
    let common = on(TOP, None, Some(0));
    b.regions
        .push(region(&[(200, 450), (290, 450), (290, 550), (200, 550)], common));
    b.regions
        .push(region(&[(230, 400), (270, 400), (270, 600), (230, 600)], common));
    let (pcb, _) = lifted(b);
    assert_eq!(
        pcb.matches("this copper is part of the pad 1 of R1").count(),
        1,
        "{pcb}"
    );
}
