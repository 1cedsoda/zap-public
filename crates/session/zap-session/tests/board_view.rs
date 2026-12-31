//! Laying a design out ([`zap_solvers::board`]) and drawing it ([`zap_scene::board`]) together: one scene
//! holds the 2D layers and the 3D slab of the board the design states.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_geom::board::{Board, Footprints, codes};
use zap_geom::layers::Stackup;
use zap_model::{
    BoardLayout, ComponentDef, Design, LayoutConstraint, LayoutRule, OutlineSpec, Path, PlaceAnchor, Placed,
    PortType,
};
use zap_scene::board::build_scene_with;
use zap_solvers::board::pinned::FromPins;
use zap_solvers::board::{BoardSetup, LayoutCache, LayoutSolution, layout_design};

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn design() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("R")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("R");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    for name in ["r1", "r2", "r3"] {
        d.instantiate(p(name), "R", S).expect("r");
    }
    d.declare_net(p("n1"), PortType::Net, S).expect("n1");
    d.connect(p("n1"), p("r1.a"), S).expect("n1~r1.a");
    d.connect(p("n1"), p("r3.a"), S).expect("n1~r3.a");
    d
}

fn placed() -> BTreeMap<Path, Placed> {
    let r1 = Placed {
        locked: true,
        ..Placed::at(Point2::new(mm(10), mm(10)), S)
    };
    BTreeMap::from([(p("r1"), r1)])
}

fn laid(design: &Design, layout: &BoardLayout) -> (Board, LayoutSolution) {
    let made = layout_design(
        design,
        &placed(),
        layout,
        &[],
        &BoardSetup::default(),
        &mut LayoutCache::default(),
        &FromPins::none(),
    );
    (made.board, made.solution)
}
#[test]
fn one_scene_holds_the_2d_layers_and_the_3d_slab_of_the_stated_outline() {
    let d = design();
    let layout = BoardLayout {
        constraints: vec![LayoutConstraint {
            scope: Path::root(),
            rule: LayoutRule::Dist {
                a: PlaceAnchor::Origin(p("r2")),
                b: PlaceAnchor::Pin {
                    part: p("r1"),
                    pin: p("r1.a"),
                },
                axis: None,
                bound: zap_model::LengthBound::AtMost(mm(3)),
            },
            span: S,
        }],
        outline: Some((
            OutlineSpec::Rect {
                center: Point2::new(mm(10), mm(10)),
                width: mm(40),
                height: mm(30),
                radius: mm(2),
            },
            S,
        )),
        ..BoardLayout::default()
    };
    let stackup = Stackup::two_layer_fr4();
    let (core_lo, core_hi) = zap_scene::board::solids::core_range(&stackup);
    let footprints = Footprints::default();
    let (board, solution) = laid(&d, &layout);
    let view = build_scene_with(&d, &board, &footprints);
    assert!(solution.solved, "{:?}", solution.diagnostics);
    assert_eq!(solution.moved, [p("r2")]);
    // r3 is still auto-placed, r2 is not.
    let auto: Vec<&str> = solution
        .diagnostics
        .iter()
        .chain(&view.diagnostics)
        .filter(|d| d.code == codes::AUTO_PLACED)
        .filter_map(|d| d.path.as_deref())
        .collect();
    assert_eq!(auto, ["r3"]);
    // 3D: the slab is the outline extruded between the outer copper layers.
    let slab = view.slab_mesh().expect("slab").whole();
    let top = slab.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
    let bottom = slab.positions.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
    let expected = (core_hi.0 - core_lo.0) as f32 / 1e6;
    assert!(
        (top - bottom - expected).abs() < 1e-4,
        "slab {bottom}..{top}, stackup {expected}"
    );
    let xs: Vec<f32> = slab.positions.iter().map(|p| p[0]).collect();
    let (lo, hi) = (
        xs.iter().copied().fold(f32::MAX, f32::min),
        xs.iter().copied().fold(f32::MIN, f32::max),
    );
    assert!(
        (lo + 10.0).abs() < 1e-3 && (hi - 30.0).abs() < 1e-3,
        "slab x {lo}..{hi}"
    );
    // 2D: the same outline on the outline layer, rounded.
    let outline_layer = zap_scene::board::layer_id(&zap_geom::layers::Target::Board(
        zap_geom::layers::BoardRole::Outline,
    ))
    .expect("layer");
    let items = &view
        .scene
        .layers
        .get(&outline_layer)
        .expect("outline layer")
        .items;
    assert!(!items.is_empty());
}

#[test]
fn a_laid_out_board_shows_all_parts_and_warns_first() {
    let d = design();
    let footprints = Footprints::default();
    let (board, solution) = laid(&d, &BoardLayout::default());
    let view = build_scene_with(&d, &board, &footprints);
    assert_eq!(solution.diagnostics[0].code, codes::AUTO_PLACED);
    assert!(view.diagnostics.iter().all(|d| d.code != codes::UNPLACED));
    let bodies = view
        .scene
        .bodies
        .iter()
        .filter(|b| b.color == zap_geom::board::PART_COLOR)
        .count();
    assert_eq!(bodies, 3);
}
