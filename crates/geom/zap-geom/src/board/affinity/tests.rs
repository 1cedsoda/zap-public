use zap_base::diag::Span;
use zap_base::num::{Interval, Nm, Point2};
use zap_model::{Affinity, AffinityEnd, AffinityKind, ComponentDef, Design, Path, PortType};

use super::{evaluate, measure, soft_cost, terms};
use crate::board::{Footprints, Placement, Placements};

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
        ComponentDef::new("C")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("C");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    for name in ["c1", "u1"] {
        d.instantiate(p(name), "C", S).expect("part");
    }
    d
}

fn decoupling(bound_mm: f64) -> Vec<Affinity> {
    vec![
        Affinity {
            kind: AffinityKind::Distance {
                a: AffinityEnd::Part(p("c1")),
                b: AffinityEnd::Pins(vec![p("u1.a")]),
            },
            bound: Some(Interval::at_most(bound_mm * 1e-3)),
            prefer: None,
            span: S,
            scope: Path::root(),
            purpose: Some(0),
        },
        Affinity {
            kind: AffinityKind::Loop {
                pins: vec![p("c1.a"), p("u1.a"), p("u1.b"), p("c1.b")],
            },
            bound: None,
            prefer: None,
            span: S,
            scope: Path::root(),
            purpose: Some(0),
        },
    ]
}

fn placements(gap: i64) -> Placements {
    let mut pl = Placements::new();
    pl.place(p("u1"), Placement::at(Point2::new(mm(0), mm(0))));
    pl.place(p("c1"), Placement::at(Point2::new(mm(gap), mm(0))));
    pl
}

#[test]
fn closer_scores_higher_and_far_violates_the_bound() {
    let d = design();
    let fp = Footprints::default();
    let near = evaluate(&d, &decoupling(20.0), &placements(5), &fp);
    let far = evaluate(&d, &decoupling(20.0), &placements(15), &fp);
    let (sn, sf) = (near[0].score.expect("near"), far[0].score.expect("far"));
    assert!(sn > sf, "{sn} > {sf}");
    assert!(!near[0].violated);
    let very = evaluate(&d, &decoupling(20.0), &placements(60), &fp);
    assert!(very[0].violated);
    assert_eq!(very[0].score, Some(0.0));
}

#[test]
fn a_part_without_a_placement_is_not_measured() {
    let d = design();
    let mut pl = Placements::new();
    pl.place(p("u1"), Placement::at(Point2::ORIGIN));
    let status = evaluate(&d, &decoupling(3.0), &pl, &Footprints::default());
    assert!(
        status
            .iter()
            .all(|s| s.measured.is_none() && s.score.is_none() && !s.violated)
    );
}

#[test]
fn the_loop_is_an_area_and_the_cost_falls_as_parts_come_closer() {
    let d = design();
    let fp = Footprints::default();
    let affinities = decoupling(20.0);
    let terms = terms(&d, &affinities, &fp);
    assert_eq!(terms.len(), 2);
    assert_eq!(terms[0].parts(), [&p("c1"), &p("u1")]);
    let cost = |gap: i64| {
        let pl = placements(gap);
        soft_cost(&affinities, &terms, &|path: &Path| {
            pl.world(path).map(|w| w.frame)
        })
    };
    assert!(cost(5) < cost(15), "{} < {}", cost(5), cost(15));
    assert!(cost(60) > cost(15) + 1.0, "a violated bound costs more");
    let pl = placements(10);
    let area = measure(&terms[1], &|path: &Path| pl.world(path).map(|w| w.frame)).expect("loop");
    assert_eq!(area.points.len(), 4);
    assert!(area.value >= 0.0);
}
