// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Layout statements written by the editor's layout tools: placement by constraint, distances, zones,
//! routes, the outline, tracks through vias; replaced and removed by their text.

use zap_base::world::VPath;
use zap_protocol::op::{Area, Axis, Compare, LayoutStatement, Operation, Side};
use zap_session::ops::{Project, apply};
use zap_syntax::layout::{canonical_statement, with_length};

use crate::designs;

const MAIN: &str = "\
use std::electrical::Net

component R() {
  port a: Net
  port b: Net
}

board Main() {
  port vin: Net
  port gnd: Net

  let r1 = R()
  let r2 = R()
  let r3 = R()

  connect r1.a, vin
  connect r1.b, r2.a
  connect r2.b, gnd
  connect r3.a, vin
  connect r3.b, gnd
}
";

const PCB: &str = "\
// Hand-written placements.
place(r1, at: (0mm, 0mm))
place(r2, at: (5mm, 0mm))
";

fn vp(s: &str) -> VPath {
    VPath::new(s).unwrap()
}

fn project(pcb: Option<&str>) -> Project {
    match pcb {
        Some(pcb) => designs::project(&[("main.zap", MAIN), ("main.pcb.zap", pcb)]),
        None => designs::project(&[("main.zap", MAIN)]),
    }
}

fn set(statement: LayoutStatement) -> Operation {
    Operation::SetLayout {
        in_component: Some("Main".into()),
        replace: None,
        statement,
    }
}

fn applied(p: &Project, op: Operation) -> Project {
    let edits = apply(p, &op).unwrap_or_else(|d| panic!("{op:?} refused: {d:?}"));
    p.with_edits(&edits).unwrap()
}

fn pcb(p: &Project) -> String {
    p.text(&vp("main.pcb.zap")).unwrap()
}

fn refused(p: &Project, op: Operation) -> &'static str {
    match apply(p, &op) {
        Ok(e) => panic!("{op:?} was not refused: {e:?}"),
        Err(d) => d.code.as_str(),
    }
}

fn near(part: &str, anchor: &str, within: Option<i64>) -> Operation {
    set(LayoutStatement::Near {
        part: part.into(),
        anchor: anchor.into(),
        within_nm: within,
    })
}

#[test]
fn near_creates_the_file_then_replaces_its_own_statement() {
    let p = applied(&project(None), near("r3", "r1.a", Some(1_500_000)));
    assert_eq!(pcb(&p), "near(r3, r1.a, max: 1.5mm)\n");
    let p = applied(&p, near("r3", "r2.b", None));
    assert_eq!(pcb(&p), "near(r3, r2.b)\n");
}

#[test]
fn near_stands_next_to_the_fixed_placement_of_its_part() {
    let p = applied(&project(Some(PCB)), near("r1", "r3.a", Some(2_000_000)));
    assert_eq!(pcb(&p), format!("{PCB}near(r1, r3.a, max: 2mm)\n"));
}

#[test]
fn rows_alignments_and_distances() {
    let p = applied(
        &project(Some(PCB)),
        set(LayoutStatement::Pattern {
            parts: vec!["r1".into(), "r2".into(), "r3".into()],
            column: false,
            pitch_nm: 2_540_000,
        }),
    );
    let p = applied(
        &p,
        set(LayoutStatement::Align {
            axis: Axis::Y,
            anchors: vec!["r1".into(), "r3.center".into()],
        }),
    );
    let dist = |value_nm| LayoutStatement::Dist {
        axis: None,
        a: "r1.a".into(),
        b: "r3".into(),
        compare: Compare::AtMost,
        value_nm,
    };
    let p = applied(&p, set(dist(4_000_000)));
    assert_eq!(
        pcb(&p),
        format!(
            "{}align([r1, r2, r3], shape: row, pitch: 2.54mm)\nalign([r1, r3.center], axis: x)\n\
             dist(r1.a, r3, max: 4mm)\n",
            PCB.replace("(5mm, 0mm)", "(2.54mm, 0mm)")
        )
    );
    // The inspector edits a distance: the statement keeps its line.
    let p = applied(
        &p,
        Operation::SetLayout {
            in_component: Some("Main".into()),
            replace: Some("dist( r1.a,r3 , max:4mm)".into()),
            statement: dist(3_250_000),
        },
    );
    assert!(pcb(&p).ends_with("\nalign([r1, r3.center], axis: x)\ndist(r1.a, r3, max: 3.25mm)\n"));
    let p = applied(
        &p,
        Operation::RemoveLayout {
            in_component: Some("Main".into()),
            statement: "align([r1,r3.center], axis:x)".into(),
        },
    );
    assert!(!pcb(&p).contains("r3.center"));
    assert_eq!(
        refused(
            &p,
            Operation::RemoveLayout {
                in_component: Some("Main".into()),
                statement: "align([r1, r3.center], axis: x)".into(),
            }
        ),
        "ops.unknown_path"
    );
}

fn align(axis: Axis, anchors: &[&str]) -> Operation {
    set(LayoutStatement::Align {
        axis,
        anchors: anchors.iter().map(|a| (*a).to_owned()).collect(),
    })
}

fn dist(axis: Option<Axis>, a: &str, b: &str, compare: Compare, mm: i64) -> Operation {
    set(LayoutStatement::Dist {
        axis,
        a: a.into(),
        b: b.into(),
        compare,
        value_nm: mm * 1_000_000,
    })
}

const PLACED: &str = "\
place(r1, at: (0mm, 0mm))
place(r2, at: (5mm, 1mm), rot: 90deg)
place(r3, at: (3mm, 4mm))
";

/// The layout after `op`, without the line that `op` adds at the end.
fn moved(before: &str, op: Operation) -> String {
    let text = pcb(&applied(&project(Some(before)), op));
    let (rest, _) = text.trim_end().rsplit_once('\n').unwrap();
    format!("{rest}\n")
}

#[test]
fn a_relation_rewrites_the_positions_it_contradicts() {
    // The other coordinate stays, and so does what else the `place` says.
    assert_eq!(
        moved(PLACED, align(Axis::Y, &["r1", "r2", "r3"])),
        PLACED
            .replace("(5mm, 1mm)", "(5mm, 0mm)")
            .replace("(3mm, 4mm)", "(3mm, 0mm)")
    );
    let row = set(LayoutStatement::Pattern {
        parts: vec!["r1".into(), "r3".into(), "r2".into()],
        column: false,
        pitch_nm: 2_500_000,
    });
    assert_eq!(
        moved(PLACED, row),
        PLACED
            .replace("(5mm, 1mm)", "(5mm, 0mm)")
            .replace("(3mm, 4mm)", "(2.5mm, 0mm)")
    );
    // A distance moves the second part, along the line between the two where it has no axis.
    assert_eq!(
        moved(PLACED, dist(None, "r1", "r3", Compare::Exactly, 10)),
        PLACED.replace("(3mm, 4mm)", "(6mm, 8mm)")
    );
    assert_eq!(
        moved(PLACED, dist(Some(Axis::X), "r1", "r2", Compare::AtMost, 2)),
        PLACED.replace("(5mm, 1mm)", "(2mm, 1mm)")
    );
    // What holds already moves nothing.
    for op in [
        dist(None, "r1", "r3", Compare::AtMost, 5),
        dist(Some(Axis::X), "r1", "r2", Compare::AtLeast, 5),
    ] {
        assert_eq!(moved(PLACED, op), PLACED);
    }
    // Between two pads of parts that are alike it is as between the parts.
    assert_eq!(
        moved(PLACED, dist(Some(Axis::Y), "r1.a", "r3.a", Compare::Exactly, 1)),
        PLACED.replace("(3mm, 4mm)", "(3mm, 1mm)")
    );
    // The value of a statement that stands there already.
    let p = applied(
        &project(Some(PLACED)),
        dist(None, "r1", "r3", Compare::Exactly, 10),
    );
    let p = applied(
        &p,
        Operation::SetLayout {
            in_component: None,
            replace: Some("dist(r1, r3, eq: 10mm)".into()),
            statement: LayoutStatement::Dist {
                axis: None,
                a: "r1".into(),
                b: "r3".into(),
                compare: Compare::Exactly,
                value_nm: 15_000_000,
            },
        },
    );
    assert!(pcb(&p).contains("place(r3, at: (9mm, 12mm))\n"), "{}", pcb(&p));
    // The inspector sends the statement as text with another length.
    let row = "align([r1, r2], shape: column, pitch: 2mm)";
    for (old, r2) in [
        ("dist_x(r1, r2, eq: 5mm)", "(2.5mm, 1mm)"),
        (row, "(0mm, -2.5mm)"),
    ] {
        let p = project(Some(&format!("{PLACED}{old}\n")));
        let text = LayoutStatement::Text(with_length(old, 2_500_000).unwrap());
        let edit = Operation::SetLayout {
            in_component: None,
            replace: Some(old.into()),
            statement: text,
        };
        let after = pcb(&applied(&p, edit));
        assert!(
            after.contains(&format!("place(r2, at: {r2}, rot: 90deg)\n")),
            "{after}"
        );
    }
}

#[test]
fn a_locked_part_stays_and_the_others_come_to_it() {
    let locked = PLACED.replace("(3mm, 4mm)", "(3mm, 4mm), locked: true");
    assert_eq!(
        moved(&locked, align(Axis::Y, &["r1", "r2", "r3"])),
        locked
            .replace("(0mm, 0mm)", "(0mm, 4mm)")
            .replace("(5mm, 1mm)", "(5mm, 4mm)")
    );
    assert_eq!(
        moved(&locked, dist(Some(Axis::X), "r1", "r3", Compare::Exactly, 1)),
        locked.replace("(0mm, 0mm)", "(2mm, 0mm)")
    );
    let both = locked.replace("rot: 90deg", "rot: 90deg, locked: true");
    let refusal = apply(&project(Some(&both)), &align(Axis::Y, &["r1", "r2", "r3"])).unwrap_err();
    assert_eq!(refusal.code.as_str(), "ops.locked");
    assert_eq!(
        refusal.message,
        "`r3` is locked, and `set_layout` would have to move it"
    );
}

const CELL: &str = "\
use std::electrical::Net
use ./part::R

module Cell() {
  port a: Net
  let r: [R; 2] = R() { a: a, b: a }
}
";

const TOP: &str = "\
use std::electrical::Net
use std::units::*
use ./part::R
use ./cell::Cell

module Main() {
  port a: Net
  let c = Cell() { a: a }
  let s = R() { a: a, b: a }
}
";

fn nested(main: &str) -> Project {
    let part = "use std::electrical::Net\n\ncomponent R() {\n  port a: Net\n  port b: Net\n}\n";
    designs::project(&[
        ("main.zap", main),
        (
            "main.pcb.zap",
            "place(c, at: (10mm, 0mm), rot: 90deg)\nplace(s, at: (0mm, 5mm))\n",
        ),
        ("part.zap", part),
        ("cell.zap", CELL),
        (
            "cell.pcb.zap",
            "gen {\n  for i in 0..2 {\n    place(r[i], at: (i * 3mm, 1mm))\n  }\n}\n",
        ),
    ])
}

#[test]
fn a_position_stated_by_code_is_overridden() {
    let p = nested(TOP);
    let op = |in_component: &str, anchors: &[&str]| Operation::SetLayout {
        in_component: Some(in_component.into()),
        replace: None,
        statement: LayoutStatement::Align {
            axis: Axis::X,
            anchors: anchors.iter().map(|a| (*a).to_owned()).collect(),
        },
    };
    let inside = applied(&p, op("Cell", &["r[0]", "r[1]"]));
    let cell = inside.text(&vp("cell.zap")).unwrap();
    assert!(
        cell.contains("  override #place@r[1] { at: (0mm, 1mm) }\n"),
        "{cell}"
    );
    // From outside, in the frame of the instance: `c` is turned, so x of the board is -y of the cell.
    let outside = applied(&p, op("Main", &["s", "c.r[0]", "c.r[1]"]));
    let main = outside.text(&vp("main.zap")).unwrap();
    assert!(
        main.contains("  override c#place@r[0] { at: (0mm, 10mm) }\n"),
        "{main}"
    );
    assert!(
        main.contains("  override c#place@r[1] { at: (3mm, 10mm) }\n"),
        "{main}"
    );
}

#[test]
fn a_position_that_an_outer_patch_gives_is_not_rewritten() {
    let main = TOP.replace(
        "  let s = ",
        "  override c#place@r[1] { at: (4mm, 1mm) }\n  let s = ",
    );
    let op = Operation::SetLayout {
        in_component: Some("Cell".into()),
        replace: None,
        statement: LayoutStatement::Align {
            axis: Axis::X,
            anchors: vec!["r[0]".into(), "r[1]".into()],
        },
    };
    let refusal = apply(&nested(&main), &op).unwrap_err();
    assert_eq!(refusal.code.as_str(), "ops.patched");
    assert_eq!(
        refusal.message,
        "`at` of `#place@r[1]` comes from the `override` in `Main`; `set_layout` would change nothing"
    );
}

#[test]
fn zones_routes_and_the_outline() {
    let p = applied(
        &project(Some(PCB)),
        set(LayoutStatement::Outline {
            area: Area::Board { margin_nm: 2_000_000 },
            radius_nm: 1_000_000,
        }),
    );
    let p = applied(
        &p,
        set(LayoutStatement::Zone {
            net: "gnd".into(),
            side: Side::Bottom,
            area: Area::Rect {
                width_nm: 10_000_000,
                height_nm: 6_000_000,
                x_nm: 2_500_000,
                y_nm: -1_000_000,
            },
            clearance_nm: Some(300_000),
        }),
    );
    let p = applied(
        &p,
        set(LayoutStatement::Route {
            net: None,
            width_nm: Some(200_000),
            clearance_nm: None,
        }),
    );
    let p = applied(
        &p,
        set(LayoutStatement::Route {
            net: Some("vin".into()),
            width_nm: Some(400_000),
            clearance_nm: Some(150_000),
        }),
    );
    // A second outline replaces the first; `route(all)` again replaces its own statement only.
    let p = applied(
        &p,
        set(LayoutStatement::Outline {
            area: Area::Rect {
                width_nm: 30_000_000,
                height_nm: 20_000_000,
                x_nm: 2_500_000,
                y_nm: 0,
            },
            radius_nm: 2_000_000,
        }),
    );
    let p = applied(
        &p,
        set(LayoutStatement::Route {
            net: None,
            width_nm: Some(250_000),
            clearance_nm: None,
        }),
    );
    assert_eq!(
        pcb(&p),
        format!(
            "{PCB}board_outline(rect(at: (2.5mm, 0mm), w: 30mm, h: 20mm), radius: 2mm)\n\
             zone(gnd, on: bottom, area: rect(at: (2.5mm, -1mm), w: 10mm, h: 6mm), clearance: 0.3mm)\n\
             route(all, width: 0.25mm)\nroute(vin, width: 0.4mm, clearance: 0.15mm)\n"
        )
    );
    let p = applied(
        &p,
        set(LayoutStatement::Zone {
            net: "gnd".into(),
            side: Side::Top,
            area: Area::Polygon(vec![(0, 0), (8_000_000, 0), (8_000_000, 8_000_000)]),
            clearance_nm: None,
        }),
    );
    assert!(pcb(&p).contains("zone(gnd, on: top, area: polygon([(0mm, 0mm), (8mm, 0mm), (8mm, 8mm)]))\n"));
}

#[test]
fn a_track_through_a_via() {
    let p = applied(
        &project(Some(PCB)),
        Operation::AddTrack {
            in_component: Some("Main".into()),
            name: "t1".into(),
            from: "r1.b".into(),
            to: "r2.a".into(),
            vertices_nm: vec![(1_000_000, 2_000_000), (3_000_000, 2_000_000), (4_000_000, 0)],
            width_nm: Some(250_000),
            layer: None,
            vias: vec![1],
        },
    );
    assert!(pcb(&p).contains(
        "let t1 = track([r1.b, r2.a], width: 0.25mm, path: [node(id: \"n1\", at: (1mm, 2mm)), \
         via(id: \"v2\", at: (3mm, 2mm)), node(id: \"n3\", at: (4mm, 0mm))])\n"
    ));
}

#[test]
fn refusals_and_canonical_text() {
    let p = project(Some(PCB));
    let bad = [
        LayoutStatement::Pattern {
            parts: vec!["r1".into(), "r2".into()],
            column: true,
            pitch_nm: 0,
        },
        LayoutStatement::Align {
            axis: Axis::X,
            anchors: vec!["r1".into()],
        },
        LayoutStatement::Outline {
            area: Area::Polygon(vec![(0, 0), (1, 0)]),
            radius_nm: 0,
        },
    ];
    for statement in bad {
        assert_eq!(refused(&p, set(statement)), "ops.invalid_value");
    }
    assert_eq!(
        canonical_statement("dist_x( a ,b , min:1mm)").unwrap(),
        "dist_x(a, b, min: 1mm)"
    );
    assert!(canonical_statement("place(r1, at: (0mm, 0mm))\nplace(r2, at: (1mm, 0mm))").is_none());
}

#[test]
fn a_length_is_edited_in_any_statement() {
    let cases = [
        (
            "near(c1, u1.a, max: 2mm, prefer: any)",
            "near(c1, u1.a, max: 1.5mm, prefer: any)",
        ),
        ("near(c1, u1.a)", "near(c1, u1.a, max: 1.5mm)"),
        (
            "align([r1, r2], shape: row, pitch: 3mm)",
            "align([r1, r2], shape: row, pitch: 1.5mm)",
        ),
        ("dist(u1, r1.b, max: 12mm)", "dist(u1, r1.b, max: 1.5mm)"),
        (
            "zone(gnd, on: top, clearance: 0.4mm, priority: 1)",
            "zone(gnd, on: top, clearance: 1.5mm, priority: 1)",
        ),
        ("route(all, width: 0.2mm)", "route(all, width: 1.5mm)"),
        (
            "board_outline(fits(all, margin: 2mm), radius: 1mm)",
            "board_outline(fits(all, margin: 1.5mm), radius: 1mm)",
        ),
    ];
    for (before, after) in cases {
        assert_eq!(with_length(before, 1_500_000).as_deref(), Some(after), "{before}");
    }
    assert_eq!(with_length("align([a, b], axis: y)", 1), None);
    // The edited text goes back as it is, replacing the old line.
    let old = "near(r3, r1.a, max: 2mm, prefer: any)";
    let start = format!("place(r1, at: (0mm, 0mm))\n{old}\n");
    let p = applied(
        &project(Some(&start)),
        Operation::SetLayout {
            in_component: Some("Main".into()),
            replace: Some(old.into()),
            statement: LayoutStatement::Text(with_length(old, 500_000).unwrap()),
        },
    );
    assert_eq!(pcb(&p), start.replace("max: 2mm", "max: 0.5mm"));
    assert_eq!(
        refused(&p, set(LayoutStatement::Text("let x = 1".into()))),
        "ops.invalid_value"
    );
}
