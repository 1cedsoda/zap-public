use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::{Board, Footprints, Placement};
use zap_geom::cad::Pose;
use zap_geom::footprint::{Axis, Body3d, Material, Solid};
use zap_geom::layers::Stackup;
use zap_geom::stack::FoldState;
use zap_model::{ComponentDef, Design, Path, PortType};

use crate::step::write::{mm, string};

fn n(mm: i64) -> i64 {
    mm * 1_000_000
}

/// A board of 20 x 20 mm with one part in its middle.
fn one_part() -> (Design, Path, Board) {
    let mut design = Design::new();
    design
        .define_component(ComponentDef::new("R").part().port("a", PortType::Net))
        .unwrap();
    design.define_component(ComponentDef::new("Top")).unwrap();
    design.instantiate(Path::root(), "Top", Span::DETACHED).unwrap();
    let part = Path::parse("r1").unwrap();
    design.instantiate(part.clone(), "R", Span::DETACHED).unwrap();
    let mut board = Board::rectangle(Nm(n(20)), Nm(n(20)), Stackup::two_layer_fr4());
    board.place(part.clone(), Placement::at(Point2::new(Nm(n(10)), Nm(n(10)))));
    (design, part, board)
}

/// Its corners are turned once, by the occurrence, and planes stay planes.
#[test]
fn a_tilted_solid_stands_where_its_body_says() {
    let (design, part, board) = one_part();
    let pose = Pose {
        at: [Nm(n(1)), Nm(n(2)), Nm(n(3))],
        rot: [Angle(30_000_000), Angle(20_000_000), Angle(10_000_000)],
    };
    let corner = |x, y| Point2::new(Nm(n(x)), Nm(n(y)));
    let bar = Solid::Swept {
        outer: vec![corner(0, 0), corner(4, 0), corner(4, 2), corner(0, 2)],
        holes: Vec::new(),
        from: Nm(n(1)),
        to: Nm(n(6)),
        pose,
    };
    let (low, high) = bar.bounds();
    let mut body = Body3d::default();
    body.push(Material::Metal, bar);
    let mut footprints = Footprints::default();
    footprints.bodies.insert(part, body);
    let input = crate::step::StepInput {
        name: "b",
        design: &design,
        board: &board,
        footprints: &footprints,
        designators: None,
        supply: None,
        fold: &FoldState::Bent,
    };
    let (assembly, _) = crate::step::assembly(&input);
    let of = &assembly.occurrences[1];
    let (x, z) = (
        of.pose.x.map(|v| v as f64 / 1e9),
        of.pose.z.map(|v| v as f64 / 1e9),
    );
    let y = [
        z[1] * x[2] - z[2] * x[1],
        z[2] * x[0] - z[0] * x[2],
        z[0] * x[1] - z[1] * x[0],
    ];
    let on_board = [n(10), n(10), board.stackup.thickness().0];
    let vertices = &assembly.products[of.product].bodies[0].solid.vertices;
    for k in 0..3 {
        let seen = vertices.iter().map(|v| {
            let v = v.map(|c| c as f64);
            of.pose.origin[k] as f64 + x[k] * v[0] + y[k] * v[1] + z[k] * v[2] - on_board[k] as f64
        });
        let (least, most) = seen.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
        assert!((least - low[k].0 as f64).abs() < 5.0, "{k}: {least} {low:?}");
        assert!((most - high[k].0 as f64).abs() < 5.0, "{k}: {most} {high:?}");
    }
}

/// Nothing of it can be written, and the export says so.
#[test]
fn an_imported_model_without_a_face_is_left_out_with_a_warning() {
    use std::sync::Arc;

    use zap_base::world::ContentHash;
    use zap_geom::cad::{EngineId, Model, ModelPart, PlacedModel, SCHEMA};

    let (design, part, board) = one_part();
    let model = Model {
        schema: SCHEMA,
        engine: EngineId {
            name: "hand".to_owned(),
            version: "1".to_owned(),
            adapter: 1,
        },
        units: Vec::new(),
        parts: vec![ModelPart {
            name: String::new(),
            color: None,
            positions: vec![[Nm::ZERO; 3]],
            indices: vec![0, 0, 0],
        }],
        planes: Vec::new(),
        notes: Vec::new(),
    };
    let mut footprints = Footprints::default();
    let export = |footprints: &Footprints| {
        let input = crate::step::StepInput {
            name: "b",
            design: &design,
            board: &board,
            footprints,
            designators: None,
            supply: None,
            fold: &FoldState::Bent,
        };
        let (assembly, diagnostics) = crate::step::assembly(&input);
        let codes: Vec<&str> = diagnostics.iter().map(|d| d.code.0).collect();
        (assembly.occurrences.len(), codes)
    };
    assert_eq!(export(&footprints), (2, vec![]));
    let placed = PlacedModel::new(ContentHash::of(b""), Arc::new(model), Pose::default()).unwrap();
    footprints.bodies.insert(part, Body3d::imported(placed));
    assert_eq!(export(&footprints), (1, vec!["step.model_skipped"]));
}

#[test]
fn lengths_are_exact_decimal_millimeters() {
    assert_eq!(mm(0), "0.");
    assert_eq!(mm(1_600_000), "1.6");
    assert_eq!(mm(-12_000_125), "-12.000125");
    assert_eq!(mm(25_000), "0.025");
    assert_eq!(mm(n(100)), "100.");
}

#[test]
fn strings_are_escaped() {
    assert_eq!(string("R1"), "'R1'");
    assert_eq!(string("it's \\"), "'it''s \\\\'");
    assert_eq!(string("10µF"), "'10\\X2\\00B5\\X0\\F'");
}

#[test]
fn body_prisms_keep_their_volume_along_every_axis() {
    let profile = vec![
        Point2::new(Nm(0), Nm(0)),
        Point2::new(Nm(n(2)), Nm(0)),
        Point2::new(Nm(n(2)), Nm(n(1))),
    ];
    for axis in [Axis::X, Axis::Y, Axis::Z] {
        let solid = crate::step::board::solid(&Solid::Prism {
            axis,
            profile: profile.clone(),
            from: Nm(n(1)),
            to: Nm(n(4)),
        })
        .unwrap();
        crate::step::brep::tests::assert_closed(&solid);
        // 1 mm^2 times 3 mm.
        assert_eq!(
            crate::step::brep::tests::six_volume(&solid),
            18 * i128::from(n(1)).pow(3),
            "{axis:?}"
        );
    }
    let flat = Solid::cuboid([Nm(0); 3], [Nm(n(1)), Nm(n(1)), Nm(0)]);
    assert!(crate::step::board::solid(&flat).is_none());
}

/// 60 mm of rigid board with a tail to x = 95 mm that is bent up at x = 72 mm, a plate under its end. The rigid part has
/// a drill in it and one across its edge.
fn rigid_flex() -> Board {
    use zap_geom::board::copper::{LaidBy, Via, ViaMake};
    use zap_geom::layers::Side;
    use zap_geom::poly::Shape;
    use zap_geom::stack::{Bend, BendUse, BoardStack, Region, Stiffener, StiffenerMaterial, library};

    let at = |x, y| Point2::new(Nm(n(x)), Nm(n(y)));
    let rect = |a: (i64, i64), b: (i64, i64)| Shape::rect(at(a.0, a.1), at(b.0, b.1)).unwrap();
    let (rigid, tail) = library::rigid_flex4();
    let mut board = Board::rectangle(Nm(n(95)), Nm(n(10)), rigid.stackup().clone());
    let copper = board.stackup.copper();
    for (x, y) in [(30, 5), (40, 0)] {
        board.vias.push(Via {
            at: at(x, y),
            drill: Nm(n(1)),
            diameter: Nm(n(2)),
            from: copper[0],
            to: *copper.last().unwrap(),
            net: None,
            by: LaidBy::Hand,
            make: ViaMake::default(),
        });
    }
    let mut end = Region::new("tail", tail, rect((60, 0), (95, 10))).continuing([(0, 1), (1, 2)]);
    end.stiffeners.push(Stiffener {
        side: Side::Bottom,
        area: rect((85, 0), (95, 10)),
        material: StiffenerMaterial::Fr4,
        thickness: Nm(300_000),
    });
    board.regions = BoardStack {
        regions: vec![Region::new("main", rigid, rect((0, 0), (60, 10))), end],
        bends: vec![Bend {
            name: "b".to_owned(),
            from: at(72, 0),
            to: at(72, 10),
            radius: Nm(n(2)),
            angle: Angle(90_000_000),
            usage: BendUse::Static,
        }],
        ..BoardStack::default()
    };
    board
}

#[test]
fn a_folded_board_is_an_assembly_of_flat_parts_and_exact_bends() {
    let mut design = Design::new();
    design.define_component(ComponentDef::new("Top")).unwrap();
    design.instantiate(Path::root(), "Top", Span::DETACHED).unwrap();
    let board = rigid_flex();
    let footprints = Footprints::default();
    let made = |fold: &FoldState| {
        let input = crate::step::StepInput {
            name: "b",
            design: &design,
            board: &board,
            footprints: &footprints,
            designators: None,
            supply: None,
            fold,
        };
        let (assembly, found) = crate::step::assembly(&input);
        assert!(found.is_empty(), "{found:?}");
        assembly
    };
    let flat = made(&FoldState::Flat);
    assert_eq!(flat.products.len(), 1);
    let names: Vec<&str> = flat.products[0].bodies.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["main", "tail", "tail stiffener 1"]);

    let bent = made(&FoldState::Bent);
    assert_eq!(bent.products.len(), 4, "two flat parts, a bend, and the board");
    assert_eq!(bent.occurrences.len(), 1);
    let pcb = &bent.products[bent.occurrences[0].product];
    assert_eq!((pcb.name.as_str(), pcb.parts.len()), ("b-pcb", 3));
    // The far part stands on its end.
    assert_eq!(pcb.parts[1].pose.x, [0, 0, 1_000_000_000]);
    let bend = &bent.products[pcb.parts[2].product].bodies;
    assert_eq!(bend.len(), 1);
    assert_eq!(bend[0].solid.faces.len(), 6, "two cylinders and four planes");
    for product in &bent.products {
        for body in &product.bodies {
            crate::step::brep::tests::assert_closed(&body.solid);
        }
    }
    let half = FoldState::At([("b".to_owned(), Angle(45_000_000))].into());
    assert_ne!(made(&half), bent);
}

/// What a drill leaves on the edge of the board, where its half hole was kept closed before.
#[test]
fn drills_across_edges_and_each_other_are_cut() {
    let board = {
        let mut board = Board::rectangle(Nm(n(20)), Nm(n(20)), Stackup::two_layer_fr4());
        let copper = board.stackup.copper();
        for (x, y) in [(0, 10_000), (10_000, 10_000), (10_600, 10_000), (15_000, 5_000)] {
            board.vias.push(zap_geom::board::copper::Via {
                at: Point2::new(Nm(x * 1_000), Nm(y * 1_000)),
                drill: Nm(n(1)),
                diameter: Nm(n(2)),
                from: copper[0],
                to: copper[1],
                net: None,
                by: zap_geom::board::copper::LaidBy::Hand,
                make: zap_geom::board::copper::ViaMake::default(),
            });
        }
        board
    };
    let design = {
        let mut design = Design::new();
        design.define_component(ComponentDef::new("Top")).unwrap();
        design.instantiate(Path::root(), "Top", Span::DETACHED).unwrap();
        design
    };
    let footprints = Footprints::default();
    let input = crate::step::StepInput {
        name: "b",
        design: &design,
        board: &board,
        footprints: &footprints,
        designators: None,
        supply: None,
        fold: &FoldState::Bent,
    };
    let (assembly, found) = crate::step::assembly(&input);
    assert!(found.is_empty(), "{found:?}");
    let slab = &assembly.products[0].bodies[0].solid;
    crate::step::brep::tests::assert_closed(slab);
    let openings = slab.faces.iter().map(|f| f.bounds.len()).max();
    assert_eq!(openings, Some(3), "the edge, two drills in one, and a round one");
}
