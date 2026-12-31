//! Expected spans, limits and positions are written out by hand from the build-ups and the fabs' pages.

use std::collections::BTreeMap;

use crate::layers::{CopperUse, CopperWeight, Side, Stackup};
use crate::poly::Shape;
use proptest::prelude::*;
use zap_base::diag::Diagnostic;
use zap_base::num::{Angle, Nm, Point2};

use super::*;

const fn um(n: i64) -> Nm {
    Nm(n * 1_000)
}

fn at(x_um: i64, y_um: i64) -> Point2 {
    Point2::new(um(x_um), um(y_um))
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Shape {
    Shape::rect(at(x0, y0), at(x1, y1)).expect("in range")
}

fn hdi6() -> LayerStack {
    library::hdi(1, 4, um(1_600)).expect("a build")
}

/// Kind, top, bottom, step; layers as in `L1`.
fn spans(list: &[LegalSpan]) -> Vec<(ViaKind, usize, usize, usize)> {
    list.iter()
        .map(|l| (l.kind, l.span.top + 1, l.span.bottom + 1, l.step))
        .collect()
}

fn style(kind: ViaKind, top: usize, bottom: usize, drill: i64, pad: i64) -> ViaStyle {
    ViaStyle::new(kind, Span::new(top - 1, bottom - 1), um(drill), um(pad))
}

fn via(name: &str, x: i64, style: ViaStyle) -> PlacedVia {
    PlacedVia {
        name: name.to_owned(),
        net: Some("n".to_owned()),
        at: at(x, 0),
        style,
    }
}

fn found(findings: &[Diagnostic]) -> Vec<&'static str> {
    findings.iter().map(|d| d.code.as_str()).collect()
}

fn one(stack: &LayerStack, fab: &StackFab, style: ViaStyle) -> Vec<&'static str> {
    found(&check_via(stack, Some(fab), &via("v", 0, style)))
}

use ViaKind::{Blind, Buried, Micro, Through};

// Lamination

#[test]
fn a_four_layer_board_pressed_once_has_its_core_and_the_outer_dielectrics() {
    let s = library::jlc04161h_7628();
    assert_eq!(s.lamination_faults(), Vec::<String>::new());
    // The 1.065 mm core is no microvia; the 0.2104 mm prepreg is within 0.25 mm.
    assert_eq!(
        spans(&s.legal_spans()),
        [
            (Buried, 2, 3, 0),
            (Micro, 1, 2, 1),
            (Through, 1, 4, 1),
            (Micro, 3, 4, 1)
        ]
    );
    assert_eq!(s.depth(Span::new(0, 3)), Nm(1_586_200));
}

#[test]
fn a_1_4_1_board_has_microvias_on_both_presses() {
    let s = hdi6();
    assert_eq!(s.lamination_faults(), Vec::<String>::new());
    assert_eq!(
        spans(&s.legal_spans()),
        [
            (Buried, 3, 4, 0),
            (Micro, 2, 3, 1),
            (Buried, 2, 5, 1),
            (Micro, 4, 5, 1),
            (Micro, 1, 2, 2),
            (Through, 1, 6, 2),
            (Micro, 5, 6, 2),
        ]
    );
    let chains = s.micro_chains();
    assert_eq!(
        chains.iter().map(|c| (c.span, c.stackable)).collect::<Vec<_>>(),
        [(Span::new(0, 2), true), (Span::new(3, 5), true)]
    );
}

#[test]
fn the_eurocircuits_build_up_drills_its_inner_microvia_in_the_core() {
    let s = library::eurocircuits_hdi8();
    assert_eq!(s.lamination_faults(), Vec::<String>::new());
    assert_eq!(
        spans(&EUROCIRCUITS_HDI_POOL.offered_spans(&s)),
        [
            (Micro, 2, 3, 0),
            (Micro, 6, 7, 0),
            (Micro, 1, 2, 1),
            (Through, 1, 8, 1),
            (Micro, 7, 8, 1),
        ]
    );
    assert_eq!(check_stack(&s, Some(&EUROCIRCUITS_HDI_POOL)), []);
}

#[test]
fn faulty_laminations_are_named() {
    let press = |list: &[(usize, usize)]| Lamination {
        presses: list.iter().map(|(a, b)| Span::new(*a, *b)).collect(),
    };
    let faults = |l: Lamination| {
        let mut s = hdi6();
        s.lamination = l;
        s.lamination_faults().len()
    };
    assert_eq!(faults(press(&[(1, 4), (0, 5)])), 0);
    // Cuts the core L3-L4, then the first press.
    assert_eq!(faults(press(&[(0, 2), (0, 5)])), 1);
    assert_eq!(faults(press(&[(1, 4)])), 1, "never joins the whole board");
    assert_eq!(faults(press(&[(1, 4), (1, 4), (0, 5)])), 1);
    assert_eq!(faults(press(&[(0, 9), (0, 5)])), 1);

    let pi = || library::material("Polyimide").expect("known");
    let foil = |b: StackBuilder| b.copper(CopperWeight::ONE_OZ, CopperUse::Signal, um(35));
    let b = foil(StackBuilder::new("TwoCores", StackKind::Rigid)).sheet(SheetKind::Core, pi(), um(100));
    let b = foil(b).sheet(SheetKind::Core, pi(), um(100));
    let s = foil(b).pressed_once();
    assert_eq!(found(&check_stack(&s, None)), ["stack.lamination"]);
}

#[test]
fn the_smallest_span_covers_both_layers_with_the_allowed_kinds() {
    let s = hdi6();
    let get = |a, b, kinds: &[ViaKind]| s.smallest_span(a, b, kinds).map(|l| (l.kind, l.span));
    assert_eq!(get(1, 0, &[Through, Micro]), Some((Micro, Span::new(0, 1))));
    assert_eq!(get(0, 1, &[Through]), Some((Through, Span::new(0, 5))));
    assert_eq!(get(1, 3, &[Through, Buried]), Some((Buried, Span::new(1, 4))));
    assert_eq!(get(0, 2, &[Micro, Buried]), None);
}

#[test]
fn a_stackup_known_by_names_only_becomes_a_layer_stack() {
    let s = LayerStack::of(Stackup::four_layer_fr4());
    assert_eq!(
        s.gap(0).iter().map(|x| x.kind).collect::<Vec<_>>(),
        [SheetKind::Prepreg]
    );
    assert_eq!(
        s.gap(1).iter().map(|x| x.kind).collect::<Vec<_>>(),
        [SheetKind::Core]
    );
    assert_eq!(s.gap(0)[0].material.er_at(1e9), Some(4.16));
    assert_eq!(s.lamination_faults(), Vec::<String>::new());
    assert_eq!(LayerStack::of(Stackup::two_layer_fr4()).lamination.presses, []);
}

proptest! {
    #[test]
    fn built_boards_press_and_their_spans_nest(build_up in 0usize..4, half in 1usize..4) {
        let s = library::hdi(build_up, half * 2, um(2_400)).expect("room for cores");
        prop_assert_eq!(s.lamination_faults(), Vec::<String>::new());
        let copper = s.copper_count();
        prop_assert_eq!(copper, build_up * 2 + half * 2);
        let legal = s.legal_spans();
        prop_assert_eq!(legal.iter().filter(|l| l.kind == Through).count(), 1);
        for a in legal.iter().filter(|l| l.kind != Micro) {
            for b in legal.iter().filter(|l| l.kind != Micro) {
                prop_assert!(a.span.covers(b.span) || b.span.covers(a.span) || !a.span.crosses(b.span));
            }
        }
        for a in 0..copper {
            for b in a + 1..copper {
                let l = s.smallest_span(a, b, &[Micro, Blind, Buried, Through]).expect("the through via");
                prop_assert!(l.span.covers(Span::new(a, b)));
            }
        }
    }
}

// Limits of the fabs ("Done when": two HDI and two flex profiles reject illegal spans)

#[test]
fn jlcpcb_hdi_rejects_illegal_spans() {
    let s = hdi6();
    assert_eq!(check_stack(&s, Some(&JLCPCB_HDI)), []);
    for ok in [
        style(Micro, 1, 2, 100, 250),
        style(Micro, 2, 3, 125, 275),
        style(Buried, 2, 5, 200, 400),
        style(Through, 1, 6, 200, 400),
    ] {
        assert_eq!(one(&s, &JLCPCB_HDI, ok), Vec::<&str>::new());
    }
    for bad in [
        style(Blind, 1, 3, 200, 400),
        style(Blind, 1, 5, 200, 400),
        style(Buried, 2, 4, 200, 400),
        style(Micro, 1, 3, 100, 250),
        // The core.
        style(Micro, 3, 4, 100, 250),
    ] {
        assert_eq!(one(&s, &JLCPCB_HDI, bad), ["via.span"]);
    }
    // The lamination allows L1-L2 through 0.2104 mm, the laser stops at 0.127 mm.
    let thick = library::jlc04161h_7628();
    let d = check_via(
        &thick,
        Some(&JLCPCB_HDI),
        &via("v", 0, style(Micro, 1, 2, 125, 300)),
    );
    assert_eq!(found(&d), ["via.span"]);
    assert!(d[0].message.contains("0.2104mm"), "{}", d[0].message);
    assert!(d[0].hints[0].contains("https://jlcpcb.com/"), "{:?}", d[0].hints);
}

#[test]
fn eurocircuits_hdi_pool_rejects_illegal_spans() {
    let s = library::eurocircuits_hdi8();
    let fab = &EUROCIRCUITS_HDI_POOL;
    assert_eq!(one(&s, fab, style(Micro, 1, 2, 100, 230)), Vec::<&str>::new());
    assert_eq!(one(&s, fab, style(Micro, 2, 3, 100, 230)), Vec::<&str>::new());
    // Its cores could be drilled, but the pool has no buried vias.
    assert_eq!(one(&s, fab, style(Buried, 2, 3, 150, 500)), ["via.span"]);
    assert_eq!(one(&s, fab, style(Micro, 3, 4, 100, 230)), ["via.span"]);
    assert_eq!(one(&s, fab, style(Blind, 1, 3, 150, 500)), ["via.span"]);
    // More than one press, and too few layers.
    let four = library::hdi(1, 2, um(1_500)).expect("a build");
    assert_eq!(
        found(&check_stack(&four, Some(fab))),
        ["fab.stackup", "fab.stackup"]
    );
}

fn flex4() -> LayerStack {
    let get = |name| library::material(name).expect("known");
    let foil = |b: StackBuilder| b.copper(CopperWeight(333), CopperUse::Signal, um(12));
    let core = |b: StackBuilder| foil(foil(b).sheet(SheetKind::FlexCore, get("Polyimide"), um(25)));
    let b = StackBuilder::new("Flex4", StackKind::Flex).cover(SheetKind::Coverlay, get("Coverlay"), um(28));
    let b = core(b).sheet(SheetKind::Bondply, get("Coverlay"), um(25));
    core(b)
        .cover(SheetKind::Coverlay, get("Coverlay"), um(28))
        .pressed_once()
}

#[test]
fn both_flex_profiles_reject_illegal_spans() {
    let two = library::flex(2).expect("a build");
    assert_eq!(check_stack(&two, Some(&JLCPCB_FLEX)), []);
    assert_eq!(
        one(&two, &JLCPCB_FLEX, style(Through, 1, 2, 300, 550)),
        Vec::<&str>::new()
    );
    assert_eq!(
        one(&two, &JLCPCB_FLEX, style(Micro, 1, 2, 100, 300)),
        ["via.span"]
    );
    // The core L1-L2 could be drilled before the press; the fab drills through only.
    let four = flex4();
    assert_eq!(check_stack(&four, Some(&JLCPCB_FLEX)), []);
    assert!(
        four.legal_spans()
            .iter()
            .any(|l| l.kind == Blind && l.span == Span::new(0, 1))
    );
    assert_eq!(
        one(&four, &JLCPCB_FLEX, style(Blind, 1, 2, 150, 350)),
        ["via.span"]
    );

    let osh = library::oshpark_flex2();
    assert_eq!(check_stack(&osh, Some(&OSHPARK_FLEX)), []);
    assert_eq!(
        one(&osh, &OSHPARK_FLEX, style(Through, 1, 2, 254, 508)),
        Vec::<&str>::new()
    );
    assert_eq!(
        one(&osh, &OSHPARK_FLEX, style(Micro, 1, 2, 100, 300)),
        ["via.span"]
    );
    assert_eq!(
        one(&four, &OSHPARK_FLEX, style(Blind, 1, 2, 254, 508)),
        ["via.span"]
    );
    // Four layers, and 0.179 mm thick.
    assert_eq!(
        found(&check_stack(&four, Some(&OSHPARK_FLEX))),
        ["fab.stackup", "fab.stackup"]
    );
}

#[test]
fn multicb_drills_blind_vias_to_a_depth_within_one_to_one() {
    let s = hdi6();
    let fab = &MULTICB_RIGID_FLEX;
    // L1-L3: 35 + 76.4 + 15.2 + 120 + 15.2 = 261.8 µm.
    assert_eq!(s.depth(Span::new(0, 2)), Nm(261_800));
    assert_eq!(one(&s, fab, style(Blind, 1, 3, 300, 500)), Vec::<&str>::new());
    assert_eq!(one(&s, fab, style(Blind, 1, 3, 200, 400)), ["via.aspect"]);
    assert_eq!(one(&s, fab, style(Blind, 1, 4, 300, 500)), ["via.span"]);
    // The 0.12 mm dielectric is too thick for its 0.1 mm laser.
    assert_eq!(one(&s, fab, style(Micro, 2, 3, 100, 280)), ["via.span"]);
}

#[test]
fn drill_ring_and_aspect_have_their_own_findings() {
    let s = hdi6();
    assert_eq!(one(&s, &JLCPCB_HDI, style(Micro, 1, 2, 150, 300)), ["via.drill"]);
    assert_eq!(one(&s, &JLCPCB_HDI, style(Micro, 1, 2, 100, 249)), ["via.ring"]);
    // 0.0764 mm through 0.075 mm.
    assert_eq!(one(&s, &JLCPCB_HDI, style(Micro, 1, 2, 75, 225)), ["via.aspect"]);
    assert_eq!(one(&s, &JLCPCB_HDI, style(Through, 1, 6, 100, 100)), ["via.ring"]);
    assert_eq!(one(&s, &JLCPCB_HDI, style(Blind, 1, 6, 200, 400)), ["via.kind"]);
    let outside = check_via(&s, None, &via("v", 0, style(Through, 1, 7, 200, 400)));
    assert_eq!(found(&outside), ["via.span"]);
}

#[test]
fn a_via_in_a_pad_is_filled_and_capped() {
    let s = hdi6();
    let mut open = style(Through, 1, 6, 200, 400);
    open.in_pad = true;
    assert_eq!(one(&s, &JLCPCB_HDI, open.clone()), ["via.in_pad"]);
    assert_eq!(
        one(&s, &JLCPCB_HDI, open.clone().with_fill(Fill::Filled)),
        ["via.in_pad"]
    );
    assert_eq!(one(&s, &JLCPCB_HDI, open.in_pad()), Vec::<&str>::new());
    let euro = library::eurocircuits_hdi8();
    let through = style(Through, 1, 8, 150, 500).in_pad();
    assert_eq!(one(&euro, &EUROCIRCUITS_HDI_POOL, through), ["via.in_pad"]);
    let micro = style(Micro, 1, 2, 100, 230).in_pad();
    assert_eq!(one(&euro, &EUROCIRCUITS_HDI_POOL, micro), Vec::<&str>::new());
}

#[test]
fn a_backdrill_leaves_the_stub_the_fab_can_promise() {
    let s = library::jlc04161h_7628();
    let drilled = |from, to: usize, stub| {
        style(Through, 1, 4, 200, 450).with_backdrill(Backdrill {
            from,
            to: to - 1,
            stub: um(stub),
        })
    };
    // JLCPCB leaves 0.15 mm, plus the assumed 0.1 mm of depth tolerance.
    assert_eq!(
        one(&s, &JLCPCB_HDI, drilled(Side::Bottom, 3, 250)),
        Vec::<&str>::new()
    );
    assert_eq!(
        one(&s, &JLCPCB_HDI, drilled(Side::Bottom, 3, 249)),
        ["via.backdrill"]
    );
    assert_eq!(
        one(&s, &JLCPCB_HDI, drilled(Side::Bottom, 4, 250)),
        ["via.backdrill"]
    );
    assert_eq!(drilled(Side::Bottom, 3, 250).connected(), Some(Span::new(0, 2)));
    // Multi-CB: at least 0.25 mm where the drill stops, half of it stays.
    assert_eq!(
        one(&s, &MULTICB_RIGID_FLEX, drilled(Side::Bottom, 3, 400)),
        ["via.backdrill"]
    );
    let core = MULTICB_RIGID_FLEX
        .backdrill
        .expect("offered")
        .worst_stub(um(1_065));
    assert_eq!(core, Nm(632_500));
    assert_eq!(
        one(&s, &JLCPCB_FLEX, drilled(Side::Bottom, 3, 250)),
        ["via.backdrill"]
    );
    // Both ends drilled away down to one layer.
    let both = drilled(Side::Bottom, 2, 2_000).with_backdrill(Backdrill {
        from: Side::Top,
        to: 1,
        stub: um(300),
    });
    assert_eq!(found(&check_via(&s, None, &via("v", 0, both))), ["via.backdrill"]);
}

#[test]
fn microvias_stack_on_filled_ones_or_keep_their_stagger() {
    let s = hdi6();
    let inner = |fill| via("inner", 0, style(Micro, 2, 3, 125, 275).with_fill(fill));
    let outer = |x| via("outer", x, style(Micro, 1, 2, 100, 250).with_fill(Fill::Capped));
    let check = |a, b| {
        check_vias(&s, Some(&JLCPCB_HDI), &[a, b])
            .into_iter()
            .map(|d| (d.code.as_str(), d.path.unwrap_or_default()))
            .collect::<Vec<_>>()
    };
    assert_eq!(check(inner(Fill::Capped), outer(0)), []);
    assert_eq!(
        check(inner(Fill::None), outer(0)),
        [("via.stacking", "outer".to_owned())]
    );
    // 0.13 mm between the hole edges is 0.2425 mm between the centres.
    assert_eq!(check(inner(Fill::None), outer(243)), []);
    assert_eq!(
        check(inner(Fill::None), outer(242)),
        [("via.spacing", "outer".to_owned())]
    );
    let mut other = outer(243);
    other.net = Some("m".to_owned());
    assert_eq!(
        check(inner(Fill::None), other),
        [("via.spacing", "outer".to_owned())]
    );
    // On the buried via of the middle: not the same press, and it has to be capped.
    let buried = via("buried", 0, style(Buried, 2, 5, 200, 400));
    assert_eq!(check(buried, outer(0)), [("via.stacking", "outer".to_owned())]);

    let euro = library::eurocircuits_hdi8();
    let micro = |name, x, top| {
        via(
            name,
            x,
            style(Micro, top, top + 1, 100, 230).with_fill(Fill::Capped),
        )
    };
    let pool = |list: &[PlacedVia]| found(&check_vias(&euro, Some(&EUROCIRCUITS_HDI_POOL), list));
    assert_eq!(pool(&[micro("a", 0, 1), micro("b", 0, 2)]), ["via.stacking"]);
    assert_eq!(pool(&[micro("a", 0, 1), micro("b", 110, 2)]), Vec::<&str>::new());
    assert_eq!(pool(&[micro("a", 0, 1), micro("b", 109, 2)]), ["via.spacing"]);
    assert_eq!(pool(&[micro("a", 0, 1), micro("b", 5_000, 7)]), ["via.span"]);
}

#[test]
fn every_profile_names_what_is_unverified_and_dates_the_rest() {
    let expected: [(&str, &[&str]); 5] = [
        (
            "JlcpcbHdi",
            &["in_pad", "backdrill.remainder_permille", "backdrill.tolerance"],
        ),
        (
            "EurocircuitsHdiPool",
            &["thickness", "micro.aspect", "hole_gap_same_net", "hole_gap"],
        ),
        ("JlcpcbFlex", &["through.aspect", "hole_gap_same_net", "hole_gap"]),
        (
            "OshparkFlex",
            &["through.aspect", "flex.hole_to_bend", "flex.hole_to_bend_dynamic"],
        ),
        (
            "MulticbRigidFlex",
            &[
                "layers",
                "thickness",
                "build_ups",
                "micro.stagger_gap",
                "micro.one_side",
                "hole_gap_same_net",
                "hole_gap",
                "backdrill.board",
                "flex.hole_to_bend",
                "flex.hole_to_bend_dynamic",
            ],
        ),
    ];
    for (name, unverified) in expected {
        assert_eq!(
            profile(name).expect("a profile").unverified(),
            unverified,
            "{name}"
        );
    }
    assert_eq!(PROFILES.len(), expected.len());
}

// Materials

#[test]
fn material_values_are_linear_in_the_logarithm_of_the_frequency() {
    let point = |hz, er_milli, loss_ppm| MaterialPoint {
        hz,
        er_milli,
        loss_ppm,
    };
    let m = Material::new(
        "M",
        vec![
            point(100_000_000, 4_000, None),
            point(1_000_000, 4_400, Some(10_000)),
        ],
        None,
    );
    let near = |a: Option<f64>, b: f64| (a.expect("a value") - b).abs() < 1e-12;
    assert!(near(m.er_at(1e3), 4.4) && near(m.er_at(1e12), 4.0));
    // 10 MHz is half way between 1 and 100 MHz.
    assert!(near(m.er_at(1e7), 4.2));
    assert!(near(m.loss_tangent_at(1e9), 0.01));
    assert_eq!(Material::new("E", Vec::new(), None).er_at(1e9), None);
    for name in library::material_names() {
        let m = library::material(name).expect("listed");
        assert!(m.source.is_some() && m.er_at(1e9).is_some(), "{name}");
    }
}

// Regions, bends, folding

/// A 60 by 40 mm rigid board with a 35 by 10 mm tail on its right, bent up along x = 72 mm.
fn with_tail() -> BoardStack {
    let (rigid, tail) = library::rigid_flex4();
    BoardStack {
        regions: vec![
            Region::new("main", rigid, rect(0, 0, 60_000, 40_000)),
            Region::new("tail", tail, rect(60_000, 15_000, 95_000, 25_000)).continuing([(0, 1), (1, 2)]),
        ],
        bends: vec![bend("b", 72_000, 90)],
        ..BoardStack::default()
    }
}

fn bend(name: &str, x: i64, degrees: i64) -> Bend {
    Bend {
        name: name.to_owned(),
        from: at(x, 15_000),
        to: at(x, 25_000),
        radius: um(1_040),
        angle: Angle(degrees * 1_000_000),
        usage: BendUse::Static,
    }
}

#[test]
fn a_rigid_flex_board_is_clean_and_maps_its_layers() {
    let b = with_tail();
    assert_eq!(b.check(Some(&MULTICB_RIGID_FLEX)).expect("in range"), []);
    assert_eq!(b.board_layer(1, 0), Some(1));
    assert_eq!(b.region_layer(1, 0), None);
    assert_eq!(b.continuous(0, 1), [(1, 0), (2, 1)]);
    // JLCPCB makes flexible boards, but no rigid ones and no combination.
    let codes = b.check(Some(&JLCPCB_FLEX)).expect("in range");
    assert_eq!(found(&codes), ["fab.stackup", "fab.stackup"]);
}

#[test]
fn copper_and_vias_need_the_layers_of_their_region() {
    let b = with_tail();
    let copper = |name: &str, layer, shape| Named {
        name: name.to_owned(),
        layer,
        shape,
    };
    let d = b.check_copper(&[
        copper("on the tail", 1, rect(50_000, 18_000, 90_000, 19_000)),
        copper("off the tail", 0, rect(50_000, 18_000, 90_000, 19_000)),
        copper("on the board", 0, rect(10_000, 18_000, 20_000, 19_000)),
    ]);
    assert_eq!(found(&d), ["layer.region"]);
    assert_eq!(d[0].path.as_deref(), Some("off the tail"));

    let place = |name: &str, x: i64, y: i64, s: ViaStyle| PlacedVia {
        at: at(x, y),
        ..via(name, 0, s)
    };
    let fab = Some(&MULTICB_RIGID_FLEX);
    let run = |v: PlacedVia| found(&b.check_vias(fab, &[v]).expect("in range"));
    let through = || style(Through, 1, 4, 200, 400);
    // The tail's own through via is buried L2-L3 of the board, but through in its region.
    let tail = || style(Through, 2, 3, 200, 400);
    assert_eq!(run(place("v", 10_000, 10_000, through())), Vec::<&str>::new());
    assert_eq!(run(place("v", 90_000, 20_000, through())), ["layer.region"]);
    assert_eq!(run(place("v", 90_000, 20_000, tail())), Vec::<&str>::new());
    assert_eq!(run(place("v", 72_000, 20_000, tail())), ["bend.keepout"]);
    assert_eq!(run(place("v", 74_000, 20_000, tail())), ["bend.keepout"]);
    assert_eq!(run(place("v", 59_000, 20_000, through())), ["via.spacing"]);
    assert_eq!(run(place("v", 200_000, 0, through())), ["layer.region"]);
    let pads = [copper("p", 1, rect(71_500, 19_000, 72_500, 21_000))];
    assert_eq!(
        found(&b.check_pads(fab, &pads).expect("in range")),
        ["bend.keepout"]
    );
}

#[test]
fn faulty_regions_are_named() {
    let check = |change: &dyn Fn(&mut BoardStack)| {
        let mut b = with_tail();
        change(&mut b);
        found(&b.check(Some(&MULTICB_RIGID_FLEX)).expect("in range"))
    };
    assert_eq!(
        check(&|b| b.regions[1].area = rect(59_000, 15_000, 95_000, 25_000)),
        ["layout.region_overlap"]
    );
    assert_eq!(check(&|b| b.regions[1].layers.clear()), ["stack.layer_map"]);
    assert_eq!(
        check(&|b| b.regions[1].layers = BTreeMap::from([(0, 2), (1, 1)])),
        ["stack.layer_map"]
    );
    // L1 and L2 of the board have prepreg between them.
    assert_eq!(
        check(&|b| b.regions[1].layers = BTreeMap::from([(0, 0), (1, 1)])),
        ["stack.flex_core"]
    );
    let stiffener = |material, thickness, x| Stiffener {
        side: Side::Bottom,
        area: rect(x, 15_000, 95_000, 25_000),
        material,
        thickness: um(thickness),
    };
    let glue = |s: Stiffener| check(&move |b| b.regions[1].stiffeners = vec![s.clone()]);
    assert_eq!(
        glue(stiffener(StiffenerMaterial::Fr4, 200, 90_000)),
        Vec::<&str>::new()
    );
    assert_eq!(
        glue(stiffener(StiffenerMaterial::Polyimide, 300, 90_000)),
        ["fab.stiffener"]
    );
    assert_eq!(
        glue(stiffener(StiffenerMaterial::Steel, 200, 90_000)),
        ["fab.stiffener"]
    );
    assert_eq!(
        glue(stiffener(StiffenerMaterial::Fr4, 200, 72_000)),
        ["bend.keepout"]
    );
}

#[test]
fn faulty_bends_are_named() {
    let check = |bends: Vec<Bend>| {
        let b = BoardStack { bends, ..with_tail() };
        found(&b.check(Some(&MULTICB_RIGID_FLEX)).expect("in range"))
    };
    let with = |change: &dyn Fn(&mut Bend)| {
        let mut b = bend("b", 72_000, 90);
        change(&mut b);
        check(vec![b])
    };
    // 27.5 + 12 + 25 + 12 + 27.5 = 104 µm, ten times.
    assert_eq!(with(&|b| b.radius = um(1_039)), ["bend.radius"]);
    assert_eq!(with(&|b| b.usage = BendUse::Dynamic), ["bend.radius"]);
    assert_eq!(with(&|b| b.angle = Angle(181_000_000)), ["bend.radius"]);
    assert_eq!(
        with(&|b| (b.from, b.to) = (at(30_000, 0), at(30_000, 40_000))),
        ["bend.region"]
    );
    assert_eq!(
        with(&|b| (b.from, b.to) = (at(60_100, 15_000), at(60_100, 25_000))),
        ["bend.region"]
    );
    assert_eq!(
        with(&|b| b.to = at(72_000, 20_000)),
        ["bend.region"],
        "ends inside the tail"
    );
    assert_eq!(
        check(vec![bend("a", 72_000, 90), bend("b", 73_000, 90)]),
        ["bend.region"]
    );
    assert_eq!(
        check(vec![bend("a", 72_000, 90), bend("b", 80_000, -90)]),
        Vec::<&str>::new()
    );
}

#[test]
fn the_flex_profiles_have_their_own_bend_radii() {
    let board = |stack: LayerStack, radius: i64, usage| BoardStack {
        regions: vec![Region::new("flex", stack, rect(0, 15_000, 95_000, 25_000))],
        bends: vec![Bend {
            radius: um(radius),
            usage,
            ..bend("b", 50_000, 90)
        }],
        ..BoardStack::default()
    };
    let run = |b: BoardStack, fab| found(&b.check(Some(fab)).expect("in range"));
    let jlc = |r, usage| run(board(library::flex(2).expect("a build"), r, usage), &JLCPCB_FLEX);
    assert_eq!(jlc(1_040, BendUse::Static), Vec::<&str>::new());
    assert_eq!(jlc(1_039, BendUse::Static), ["bend.radius"]);
    assert_eq!(jlc(1_560, BendUse::Dynamic), Vec::<&str>::new());
    assert_eq!(jlc(1_559, BendUse::Dynamic), ["bend.radius"]);
    let one = |r| {
        run(
            board(library::flex(1).expect("a build"), r, BendUse::Static),
            &JLCPCB_FLEX,
        )
    };
    // 27.5 + 12 + 25 + 27.5 = 92 µm, six times.
    assert_eq!((one(552), one(551)), (vec![], vec!["bend.radius"]));
    assert_eq!(
        run(board(flex4(), 9_000, BendUse::Dynamic), &JLCPCB_FLEX),
        ["bend.radius"]
    );
    // 2 * (15.24 + 35) + 101.6 = 202.08 µm, twelve times: 2.42496 mm.
    let osh = |r| run(board(library::oshpark_flex2(), r, BendUse::Static), &OSHPARK_FLEX);
    assert_eq!((osh(2_425), osh(2_424)), (vec![], vec!["bend.radius"]));
}

#[test]
fn a_right_bend_stands_the_tail_up() {
    let mut b = with_tail();
    b.bends[0].radius = um(1_000);
    let flat = b.fold(&FoldState::Flat).expect("in range");
    let bent = b.fold(&FoldState::Bent).expect("in range");
    assert_eq!(bent.facets.len(), 2);
    // The neutral fibre is the middle of the core L2-L3: silk 10 + mask 20 + L4 35 + prepreg 120 + 24.5 µm.
    let neutral = Nm(209_500);
    let p = at(90_000, 20_000);
    let here = |x, y, z| Point3 {
        x: Nm(x),
        y: Nm(y),
        z: Nm(z),
    };
    assert_eq!(
        flat.point(p, neutral),
        Some(here(90_000_000, 20_000_000, 209_500))
    );
    assert_eq!(
        bent.point(at(30_000, 20_000), Nm(0)),
        Some(here(30_000_000, 20_000_000, 0))
    );
    // Radius of the fibre 1.052 mm, strip pi/2 * 1.052 = 1.652478 mm, its half 0.826239 mm:
    // x = 72 - 0.826239 + 1.052, z = 0.2095 + 1.052 + (18 - 0.826239).
    assert_eq!(
        bent.point(p, neutral),
        Some(here(72_225_761, 20_000_000, 18_435_261))
    );
    // Towards the top face of the tail is towards the board once it stands.
    assert_eq!(
        bent.point(p, Nm(309_500)),
        Some(here(72_125_761, 20_000_000, 18_435_261))
    );
    // The middle of the strip is at 45 degrees: x + R sin 45, z + R (1 - cos 45).
    assert_eq!(
        bent.point(at(72_000, 20_000), neutral),
        Some(here(71_917_637, 20_000_000, 517_624))
    );
    assert_eq!(bent.point(at(200_000, 0), neutral), None);
    let down = FoldState::At(BTreeMap::from([("b".to_owned(), Angle(-90_000_000))]));
    let down = b.fold(&down).expect("in range");
    assert_eq!(
        down.point(p, neutral),
        Some(here(72_225_761, 20_000_000, -18_016_261))
    );
}

#[test]
fn bends_add_up_along_the_tail() {
    let mut b = with_tail();
    b.bends.push(bend("back", 80_000, -90));
    let folded = b.fold(&FoldState::Bent).expect("in range");
    let (near, far) = (
        folded.point(at(90_000, 20_000), Nm(0)).expect("on the tail"),
        folded.point(at(91_000, 20_000), Nm(0)).expect("on the tail"),
    );
    // Up and level again: the end runs on in x at one height.
    assert_eq!((far.x.0 - near.x.0, far.z), (1_000_000, near.z));
    assert!(near.z > um(7_000));
    assert!(folded.frame_at(at(90_000, 20_000)).is_some());
    let touching = folded.frame_at(at(72_000, 20_000)).unwrap();
    let on_strip = folded.point(at(72_000, 20_000), Nm(0)).unwrap();
    assert_eq!(touching.point(at(72_000, 20_000), Nm(0)), on_strip, "in the bend");
}

#[test]
fn a_ring_cannot_fold_but_a_slot_across_one_bend_can() {
    let flex = || library::flex(2).expect("a build");
    let frame = rect(0, 0, 50_000, 50_000).difference(&rect(10_000, 10_000, 40_000, 40_000));
    let line = |name: &str, a: (i64, i64), b: (i64, i64)| Bend {
        from: at(a.0, a.1),
        to: at(b.0, b.1),
        ..bend(name, 0, 90)
    };
    let board = |bends| BoardStack {
        regions: vec![Region::new("frame", flex(), frame.clone())],
        bends,
        ..BoardStack::default()
    };
    let two = board(vec![
        line("left", (0, 25_000), (10_000, 25_000)),
        line("right", (40_000, 30_000), (50_000, 30_000)),
    ]);
    assert_eq!(found(&two.check(None).expect("in range")), ["bend.cycle"]);
    // One line over both legs; its middle is in the cut-out, so it is drawn a little off the centre.
    let slot = rect(0, 0, 50_000, 50_000).difference(&rect(10_000, 10_000, 20_000, 40_000));
    let across = BoardStack {
        regions: vec![Region::new("slot", flex(), slot)],
        bends: vec![line("both", (0, 25_000), (50_000, 25_000))],
        ..BoardStack::default()
    };
    assert_eq!(found(&across.check(None).expect("in range")), Vec::<&str>::new());
}

proptest! {
    /// Folding moves flat parts rigidly, whatever the direction of the bend line.
    #[test]
    fn folding_keeps_distances_within_a_part(
        dx in -20_000i64..20_000, degrees in -180i64..=180, x in 60_000i64..95_000, y in 1_000i64..9_000,
    ) {
        prop_assume!(degrees != 0);
        let b = BoardStack {
            regions: vec![Region::new("flex", library::flex(2).expect("a build"), rect(0, 0, 100_000, 10_000))],
            bends: vec![Bend {
                from: at(35_000 - dx / 2, 0),
                to: at(35_000 + dx / 2, 10_000),
                ..bend("b", 0, degrees)
            }],
            ..BoardStack::default()
        };
        let folded = b.fold(&FoldState::Bent).expect("in range");
        prop_assert_eq!(found(&folded.faults), Vec::<&str>::new());
        let p = folded.point(at(x, y), Nm(0)).expect("on the board");
        let q = folded.point(at(97_000, 5_000), um(100)).expect("on the board");
        let sq = |a: Nm, b: Nm| ((a.0 - b.0) as f64).powi(2);
        let folded = sq(p.x, q.x) + sq(p.y, q.y) + sq(p.z, q.z);
        let flat = sq(um(x), um(97_000)) + sq(um(y), um(5_000)) + sq(Nm(0), um(100));
        prop_assert!((zap_base::num::math::sqrt(folded) - zap_base::num::math::sqrt(flat)).abs() < 4.0);
    }
}

#[test]
fn coverlay_openings_keep_a_web_and_leave_other_copper_covered() {
    let item = |name: &str, shape| Named {
        name: name.to_owned(),
        layer: 0,
        shape,
    };
    let openings = |gap: i64| {
        [
            item("a", rect(0, 0, 1_000, 1_000)),
            item("b", rect(1_000 + gap, 0, 2_000 + gap, 1_000)),
        ]
    };
    let run = |fab, gap, track: i64| {
        let track = [item("t", rect(-500 - track, 0, -track, 1_000))];
        found(&check_coverlay(fab, &openings(gap), &track).expect("in range"))
    };
    assert_eq!(run(&JLCPCB_FLEX, 500, 150), Vec::<&str>::new());
    assert_eq!(run(&JLCPCB_FLEX, 499, 149), ["fab.coverlay", "fab.coverlay"]);
    assert_eq!(run(&MULTICB_RIGID_FLEX, 350, 200), Vec::<&str>::new());
    assert_eq!(run(&MULTICB_RIGID_FLEX, 349, 200), ["fab.coverlay"]);
    assert_eq!(
        run(&OSHPARK_FLEX, 10, 10),
        Vec::<&str>::new(),
        "solder mask, no coverlay"
    );
}
