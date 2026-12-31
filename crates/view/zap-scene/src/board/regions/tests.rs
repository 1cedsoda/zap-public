use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::{Board, Footprints};
use zap_geom::layers::Side;
use zap_geom::poly::Shape;
use zap_geom::stack::{Bend, BendUse, BoardStack, FoldState, Region, Stiffener, StiffenerMaterial, library};
use zap_model::Design;

use crate::board::{BoardView, build_folded_scene, build_scene};
use crate::{Mesh, NetColors};
use zap_geom::board::{COVERLAY_COLOR, STIFFENER_COLOR};

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn rect(a: (i64, i64), b: (i64, i64)) -> Shape {
    Shape::rect(at(a.0, a.1), at(b.0, b.1)).expect("a rectangle")
}

/// 60 mm of rigid board with a tail to x = 95 mm that is bent upwards at x = 72 mm, a plate under its end.
fn board() -> Board {
    let (rigid, tail) = library::rigid_flex4();
    let mut b = Board::rectangle(mm(95), mm(10), rigid.stackup().clone());
    let mut end = Region::new("tail", tail, rect((60, 0), (95, 10))).continuing([(0, 1), (1, 2)]);
    end.stiffeners.push(Stiffener {
        side: Side::Bottom,
        area: rect((85, 0), (95, 10)),
        material: StiffenerMaterial::Fr4,
        thickness: Nm(300_000),
    });
    b.regions = BoardStack {
        regions: vec![Region::new("main", rigid, rect((0, 0), (60, 10))), end],
        bends: vec![Bend {
            name: "b".to_owned(),
            from: at(72, 0),
            to: at(72, 10),
            radius: mm(2),
            angle: Angle(90_000_000),
            usage: BendUse::Static,
        }],
        ..BoardStack::default()
    };
    b
}

fn folded(state: FoldState) -> BoardView {
    let footprints = Footprints::default();
    build_folded_scene(
        &Design::new(),
        &board(),
        &footprints,
        &NetColors::default(),
        &state,
    )
}

fn meshes(view: &BoardView, color: zap_base::color::Rgba) -> Vec<&Mesh> {
    let bodies = view.scene.bodies.iter().filter(|b| b.color == color);
    bodies
        .filter_map(|b| Some(&**view.scene.meshes.get(&b.mesh)?))
        .collect()
}

fn span(meshes: &[&Mesh], axis: usize) -> (f32, f32) {
    let whole: Vec<_> = meshes.iter().map(|m| m.whole()).collect();
    let all = whole.iter().flat_map(|m| m.positions.iter().map(|p| p[axis]));
    all.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

#[test]
fn a_region_has_the_height_of_its_own_stackup() {
    let view = build_scene(&Design::new(), &board());
    let tail = meshes(&view, COVERLAY_COLOR);
    let (lo, hi) = span(&tail, 2);
    assert!(
        hi - lo < 0.1,
        "a flexible tail, not the rigid board: {lo} to {hi}"
    );
    assert!(lo > 0.15, "inside the rigid board's height: {lo}");
    assert_eq!(span(&tail, 0), (60.0, 95.0));
    let (_, under) = span(&meshes(&view, STIFFENER_COLOR), 2);
    assert!(under <= lo);
}

#[test]
fn a_bent_tail_stands_upright_and_keeps_its_length() {
    let view = folded(FoldState::Bent);
    let tail = meshes(&view, COVERLAY_COLOR);
    // The strip is a quarter of a circle of 2 mm and half the flex: 3.2 mm around x = 72 mm.
    let (_, right) = span(&tail, 0);
    let (_, high) = span(&tail, 2);
    assert!((72.0..73.0).contains(&right), "{right}");
    assert!((23.0..25.0).contains(&high), "{high}");
    assert!(view.scene.layers.values().all(|l| !l.visible));
    let flat = folded(FoldState::Flat);
    assert_eq!(span(&meshes(&flat, COVERLAY_COLOR), 0), (60.0, 95.0));
}
