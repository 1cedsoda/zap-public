use proptest::prelude::*;

use zap_base::num::{Nm, Point2};

use super::*;

pub mod oracle;

const TOP: usize = 0;
const BOTTOM: usize = 1;

pub fn um(v: i64) -> i64 {
    v * 1_000
}

/// A point in micrometres.
pub fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(um(x)), Nm(um(y)))
}

/// 0.2 mm everywhere, 0.3 mm to the board edge, 0.25 mm between holes.
pub struct Flat;

impl Rules for Flat {
    fn clearance(&self, a: &Copper, b: &Copper, _layer: usize) -> Nm {
        let edge = a.kind == Kind::Edge || b.kind == Kind::Edge;
        Nm(um(if edge { 300 } else { 200 }))
    }
    fn max_clearance(&self) -> Nm {
        Nm(um(300))
    }
    fn hole_to_hole(&self, _a: &Copper, _b: &Copper) -> Nm {
        Nm(um(250))
    }
}

pub fn line(key: u64, net: u32, points: &[(i64, i64)]) -> Line {
    on(TOP, key, net, points)
}

fn on(layer: usize, key: u64, net: u32, points: &[(i64, i64)]) -> Line {
    Line {
        key,
        net: Some(net),
        layer,
        width: Nm(um(200)),
        path: points.iter().map(|p| Vertex::from(at(p.0, p.1))).collect(),
        fixed: false,
    }
}

pub fn pad(key: u64, net: u32, (x, y): (i64, i64), (w, h): (i64, i64)) -> Solid {
    let (w, h) = (w / 2, h / 2);
    Solid {
        key,
        kind: Kind::Pad,
        net: Some(net),
        layers: vec![TOP],
        shape: SolidShape::Polygon(vec![
            at(x - w, y - h),
            at(x + w, y - h),
            at(x + w, y + h),
            at(x - w, y + h),
        ]),
        hole: None,
    }
}

pub fn via(key: u64, net: u32, (x, y): (i64, i64)) -> Via {
    Via {
        key,
        net: Some(net),
        at: at(x, y),
        diameter: Nm(um(600)),
        drill: Nm(um(300)),
        from: TOP,
        to: BOTTOM,
        fixed: false,
    }
}

fn edge(w: i64, h: i64) -> Vec<Solid> {
    let c = [at(0, 0), at(w, 0), at(w, h), at(0, h)];
    (0..4)
        .map(|i| Solid {
            key: 0,
            kind: Kind::Edge,
            net: None,
            layers: vec![TOP, BOTTOM],
            shape: SolidShape::Segment {
                a: c[i],
                b: c[(i + 1) % 4],
                width: Nm(0),
            },
            hole: None,
        })
        .collect()
}

pub fn world(lines: Vec<Line>, vias: Vec<Via>, solids: Vec<Solid>) -> World {
    let mut all = edge(20_000, 20_000);
    all.extend(solids);
    World::new(Parts {
        layers: 2,
        lines,
        vias,
        solids: all,
    })
}

pub fn head(net: u32, from: (i64, i64)) -> Head {
    Head {
        key: 1_000 + u64::from(net),
        net: Some(net),
        layer: TOP,
        width: Nm(um(200)),
        from: at(from.0, from.1),
        via: None,
    }
}

fn options(mode: Mode) -> Options {
    Options {
        mode,
        ..Options::default()
    }
}

fn route(world: &World, head: Head, to: (i64, i64), mode: Mode) -> Outcome {
    world.drag(&Flat, &Action::Route(head), at(to.0, to.1), &options(mode))
}

fn points(line: &Line) -> Vec<Point2> {
    line.path.iter().map(|v| v.at).collect()
}

/// The outcome is legal on `world` by the independent oracle and joins what it joined before.
fn check(world: &World, outcome: &Outcome) -> World {
    let after = world.with(outcome);
    let bad = oracle::violations(&after, &Flat);
    assert!(bad.is_empty(), "{bad:?}\n{outcome:#?}");
    for (id, path) in &outcome.lines {
        let old = world.line(*id).unwrap().path;
        for (old, new) in [(old[0], path[0]), (old[old.len() - 1], path[path.len() - 1])] {
            let moved = world
                .vias()
                .iter()
                .find(|v| v.at == old.at)
                .and_then(|v| outcome.moved_vias.iter().find(|m| m.0.0 == v.key));
            assert_eq!(new.at, moved.map_or(old.at, |m| m.1), "end of {id:?}");
        }
    }
    after
}

fn octilinear(points: &[Point2]) -> bool {
    points.windows(2).all(|w| exact::direction(w[0], w[1]).is_some())
}

#[test]
fn octagons_hold_everything_nearer_and_touch_their_sides() {
    let o = exact::Oct::around(&[at(0, 0)]).grown(1_001);
    for c in o.corners() {
        assert!(exact::dist_sq(at(0, 0), c) >= 1_001 * 1_001);
    }
    for (i, c) in o.corners().iter().enumerate() {
        let next = o.corners()[(i + 1) % 8];
        assert!(crate::route::dist_sq_point_segment(at(0, 0), *c, next) >= 1_001 * 1_001);
        assert!(exact::direction(*c, next).is_some());
    }
}

#[test]
fn free_ground_gives_two_legs() {
    let w = world(vec![], vec![], vec![]);
    let out = route(&w, head(1, (2_000, 2_000)), (10_000, 5_000), Mode::Walkaround);
    assert_eq!(out.status, Status::Reached);
    assert_eq!(
        points(&out.heads[0]),
        [at(2_000, 2_000), at(5_000, 5_000), at(10_000, 5_000)]
    );
}

#[test]
fn walkaround_takes_the_shorter_side() {
    // The wall reaches farther up than down.
    let wall = pad(1, 9, (10_000, 11_000), (400, 6_000));
    let w = world(vec![], vec![], vec![wall]);
    let out = route(&w, head(1, (5_000, 10_000)), (15_000, 10_000), Mode::Walkaround);
    assert_eq!(out.status, Status::Reached);
    assert!(out.lines.is_empty());
    let p = points(&out.heads[0]);
    assert!(octilinear(&p));
    assert!(p.iter().all(|q| q.y <= Nm(um(10_000))), "{p:?}");
    // At clearance: 0.2 mm and half of the width beside the wall's lower end.
    assert_eq!(p.iter().map(|q| q.y).min(), Some(Nm(um(7_700))));
    check(&w, &out);
}

#[test]
fn walkaround_leaves_a_pocket() {
    // A cup open to the left with the goal behind it.
    let cup = vec![
        pad(1, 9, (12_000, 10_000), (400, 6_000)),
        pad(2, 9, (10_000, 13_000), (4_400, 400)),
        pad(3, 9, (10_000, 7_000), (4_400, 400)),
    ];
    let w = world(vec![], vec![], cup);
    let out = route(&w, head(1, (10_000, 10_000)), (15_000, 10_000), Mode::Walkaround);
    assert_eq!(out.status, Status::Reached);
    check(&w, &out);
}

#[test]
fn a_closed_wall_stops_the_line_short() {
    let w = world(vec![], vec![], vec![pad(1, 9, (10_000, 10_000), (400, 19_900))]);
    let out = route(&w, head(1, (5_000, 10_000)), (15_000, 10_000), Mode::Walkaround);
    assert_eq!(out.status, Status::Short);
    let p = points(&out.heads[0]);
    assert_eq!(p.last(), Some(&at(9_500, 10_000)));
    check(&w, &out);
}

#[test]
fn a_pointer_on_foreign_copper_ends_beside_it() {
    let w = world(vec![], vec![], vec![pad(1, 9, (10_000, 10_000), (1_000, 1_000))]);
    let out = route(&w, head(1, (5_000, 10_000)), (9_700, 10_000), Mode::Walkaround);
    assert_eq!(out.status, Status::Short);
    assert_eq!(points(&out.heads[0]).last(), Some(&at(9_200, 10_000)));
    check(&w, &out);
}

fn bus() -> World {
    let mut lines = Vec::new();
    let mut pads = Vec::new();
    for i in 0..5 {
        let x = 8_000 + 400 * i;
        let net = 10 + i as u32;
        lines.push(line(i as u64, net, &[(x, 3_000), (x, 17_000)]));
        pads.push(pad(100 + 2 * i as u64, net, (x, 3_000), (200, 200)));
        pads.push(pad(101 + 2 * i as u64, net, (x, 17_000), (200, 200)));
    }
    world(lines, vec![], pads)
}

#[test]
fn shove_pushes_a_bus_in_order() {
    let w = bus();
    let out = route(&w, head(1, (5_000, 10_000)), (8_600, 10_000), Mode::Shove);
    assert_eq!((out.status, out.fell_back), (Status::Reached, false));
    assert_eq!(out.heads[0].path.last().map(|v| v.at), Some(at(8_600, 10_000)));
    assert_eq!(out.lines.len(), 5, "{out:#?}");
    let after = check(&w, &out);
    // The order across the bus at the pointer's height is the old one.
    let xs: Vec<i64> = (0..5)
        .map(|k| {
            let l = after.line(LineId { key: k, part: 0 }).unwrap();
            points(&l).iter().map(|p| p.x.0).max().unwrap()
        })
        .collect();
    assert!(xs.windows(2).all(|w| w[1] - w[0] >= um(400)), "{xs:?}");
}

#[test]
fn pushed_lines_go_around_the_free_end() {
    // The start lies nearer to the line than the pointer does, but it is a pad.
    let w = world(
        vec![line(1, 5, &[(8_000, 3_000), (8_000, 17_000)])],
        vec![],
        vec![pad(2, 1, (7_000, 10_000), (400, 400))],
    );
    let out = route(&w, head(1, (7_000, 10_000)), (12_000, 10_000), Mode::Shove);
    assert_eq!((out.status, out.fell_back), (Status::Reached, false));
    let right = out.lines[0].1.iter().map(|v| v.at.x).max();
    assert_eq!(right, Some(Nm(um(12_400))));
    check(&w, &out);
}

#[test]
fn neighbours_spring_back_exactly() {
    let w = bus();
    let h = head(1, (5_000, 10_000));
    let near = route(&w, h, (7_000, 10_000), Mode::Shove);
    assert!(near.lines.is_empty());
    let first = route(&w, h, (8_200, 10_000), Mode::Shove);
    for x in [8_600, 9_000, 9_600, 9_000, 8_600] {
        assert!(!route(&w, h, (x, 10_000), Mode::Shove).lines.is_empty());
    }
    // Back at a position the answer is the same to the nanometre, and back outside nothing is moved.
    assert_eq!(route(&w, h, (8_200, 10_000), Mode::Shove), first);
    let back = route(&w, h, (7_000, 10_000), Mode::Shove);
    assert_eq!(back, near);
    let after = w.with(&back);
    for id in w.line_ids() {
        assert_eq!(after.line(id), w.line(id));
    }
    assert_eq!(after.vias(), w.vias());
}

#[test]
fn a_via_is_pushed_with_its_lines() {
    let v = via(7, 5, (10_000, 10_000));
    let lines = vec![
        line(1, 5, &[(10_000, 10_000), (10_000, 16_000)]),
        on(BOTTOM, 2, 5, &[(10_000, 10_000), (16_000, 10_000)]),
    ];
    let w = world(lines, vec![v], vec![]);
    let out = route(&w, head(1, (5_000, 9_800)), (10_200, 9_800), Mode::Shove);
    assert_eq!((out.status, out.fell_back), (Status::Reached, false), "{out:#?}");
    assert_eq!(out.moved_vias.len(), 1);
    assert_eq!(out.lines.len(), 2);
    check(&w, &out);
}

#[test]
fn what_cannot_be_pushed_is_gone_around() {
    let mut fixed = line(1, 5, &[(10_000, 8_000), (10_000, 12_000)]);
    fixed.fixed = true;
    let w = world(vec![fixed], vec![], vec![]);
    let out = route(&w, head(1, (5_000, 10_000)), (15_000, 10_000), Mode::Shove);
    assert_eq!(out.status, Status::Reached);
    assert!(out.lines.is_empty());
    check(&w, &out);
}

#[test]
fn a_failed_push_falls_back_to_walkaround() {
    // The line has no room: walls on both sides, and the head comes from above.
    let walls = vec![
        pad(1, 9, (9_500, 8_000), (400, 8_000)),
        pad(2, 9, (10_500, 8_000), (400, 8_000)),
        pad(3, 5, (10_000, 3_000), (200, 200)),
        pad(4, 5, (10_000, 13_000), (200, 200)),
    ];
    let w = world(
        vec![line(1, 5, &[(10_000, 3_000), (10_000, 13_000)])],
        vec![],
        walls,
    );
    let out = route(&w, head(1, (5_000, 12_400)), (15_000, 12_400), Mode::Shove);
    assert_eq!(out.status, Status::Reached);
    check(&w, &out);
}

#[test]
fn depth_and_count_bound_a_push() {
    let w = bus();
    let h = Action::Route(head(1, (5_000, 10_000)));
    let few = Options {
        max_pushed: 2,
        ..options(Mode::Shove)
    };
    let out = w.drag(&Flat, &h, at(8_600, 10_000), &few);
    assert!(out.lines.len() <= 2, "{out:#?}");
    check(&w, &out);
    // The first line alone could move only by pushing the second.
    let shallow = Options {
        max_depth: 1,
        ..options(Mode::Shove)
    };
    let out = w.drag(&Flat, &h, at(8_000, 10_000), &shallow);
    assert!(out.lines.is_empty(), "{out:#?}");
    check(&w, &out);
}
#[test]
fn highlight_reports_what_is_hit_and_moves_nothing() {
    let w = bus();
    let out = route(&w, head(1, (5_000, 10_000)), (8_600, 10_000), Mode::Highlight);
    assert_eq!(points(&out.heads[0]), [at(5_000, 10_000), at(8_600, 10_000)]);
    assert!(out.lines.is_empty());
    let hit: Vec<u64> = out.conflicts.iter().map(|c| c.with.key).collect();
    assert_eq!(hit, [0, 1, 2]);
    assert!(
        out.conflicts
            .iter()
            .all(|c| c.need == Nm(um(200)) && c.head == Some(0))
    );
}

#[test]
fn hug_follows_a_line_at_clearance() {
    let course = [
        (5_000, 10_000),
        (10_000, 10_000),
        (12_000, 12_000),
        (16_000, 12_000),
    ];
    let w = world(vec![line(1, 5, &course)], vec![], vec![]);
    let out = route(&w, head(1, (5_000, 11_000)), (15_000, 12_900), Mode::Hug);
    assert_eq!(out.status, Status::Reached);
    let p = points(&out.heads[0]);
    assert!(octilinear(&p));
    // 0.2 mm and two half widths beside it.
    assert_eq!(p.last(), Some(&at(15_000, 12_400)));
    assert!(p.iter().filter(|q| q.y == Nm(um(10_400))).count() >= 1, "{p:?}");
    let (_, done) = w.commit(&Flat, &out);
    let committed = check(&w, &done);
    assert_eq!(points(&done.heads[0]).last(), p.last());
    drop(committed);
}

#[test]
fn hug_follows_a_pad() {
    let w = world(vec![], vec![], vec![pad(1, 9, (10_000, 10_000), (4_000, 2_000))]);
    let out = route(&w, head(1, (5_000, 10_000)), (10_000, 11_600), Mode::Hug);
    assert_eq!(points(&out.heads[0]).last(), Some(&at(10_000, 11_300)));
    check(&w, &out);
}

#[test]
fn a_new_line_can_end_in_a_via() {
    let w = world(
        vec![on(BOTTOM, 1, 5, &[(9_000, 5_000), (9_000, 15_000)])],
        vec![],
        vec![],
    );
    let mut h = head(1, (5_000, 10_000));
    h.via = Some(ViaSpec {
        key: 70,
        diameter: Nm(um(600)),
        drill: Nm(um(300)),
        from: TOP,
        to: BOTTOM,
    });
    let around = route(&w, h, (9_000, 10_000), Mode::Walkaround);
    // The line on the other layer keeps the via away.
    assert_eq!(around.via.map(|v| v.at), Some(at(8_400, 10_000)));
    check(&w, &around);
    let pushed = route(&w, h, (9_000, 10_000), Mode::Shove);
    assert_eq!(pushed.via.map(|v| v.at), Some(at(9_000, 10_000)));
    assert_eq!(pushed.lines.len(), 1);
    check(&w, &pushed);
}

#[test]
fn holes_keep_their_distance_on_the_same_net() {
    let w = world(vec![], vec![via(7, 1, (10_000, 10_000))], vec![]);
    let mut h = head(1, (5_000, 10_000));
    h.via = Some(ViaSpec {
        key: 70,
        diameter: Nm(um(600)),
        drill: Nm(um(300)),
        from: TOP,
        to: BOTTOM,
    });
    let out = route(&w, h, (9_900, 10_000), Mode::Walkaround);
    assert_eq!(out.via.map(|v| v.at), Some(at(9_450, 10_000)));
}

#[test]
fn gloss_cuts_corners_removes_loops_and_merges() {
    let messy = line(
        1,
        5,
        &[
            (2_000, 2_000),
            (4_000, 2_000),
            (8_000, 2_000),
            (8_000, 8_000),
            (6_000, 8_000),
            (6_000, 4_000),
            (12_000, 4_000),
            (12_000, 10_000),
        ],
    );
    let w = world(vec![messy], vec![], vec![pad(1, 9, (9_000, 6_500), (600, 600))]);
    let id = LineId { key: 1, part: 0 };
    let out = w.gloss(&Flat, &[id]);
    let p: Vec<Point2> = out.lines[0].1.iter().map(|v| v.at).collect();
    assert_eq!((p[0], p[p.len() - 1]), (at(2_000, 2_000), at(12_000, 10_000)));
    assert!(octilinear(&p) && p.len() <= 4, "{p:?}");
    for w in p.windows(3) {
        let (a, b) = (
            exact::direction(w[0], w[1]).unwrap(),
            exact::direction(w[1], w[2]).unwrap(),
        );
        assert_eq!(exact::turn(a, b), 1, "{p:?}");
    }
    let after = check(&w, &out);
    assert!(
        after.gloss(&Flat, &[id]).lines.is_empty(),
        "smoothing twice changes nothing"
    );
}

#[test]
fn gloss_does_not_change_sides() {
    // The straight way is free, but a pad lies between it and the line.
    let bow = [
        (4_000, 10_000),
        (7_000, 13_000),
        (13_000, 13_000),
        (16_000, 10_000),
    ];
    let w = world(
        vec![line(1, 5, &bow)],
        vec![],
        vec![pad(1, 9, (10_000, 11_600), (600, 600))],
    );
    let id = LineId { key: 1, part: 0 };
    let out = w.gloss(&Flat, &[id]);
    let path = out
        .lines
        .first()
        .map_or_else(|| w.line(id).unwrap().path, |l| l.1.clone());
    assert!(path.iter().any(|v| v.at.y > Nm(um(12_000))), "{path:?}");
}

#[test]
fn commit_smooths_only_what_changed() {
    let mut lines = vec![line(50, 60, &[(2_000, 1_000), (3_000, 1_000), (3_000, 2_000)])];
    let base = bus();
    lines.extend(base.line_ids().filter_map(|id| base.line(id)));
    let w = world(lines, vec![], vec![]);
    let out = route(&w, head(1, (5_000, 10_000)), (8_600, 10_000), Mode::Shove);
    let (after, done) = w.commit(&Flat, &out);
    assert!(oracle::violations(&after, &Flat).is_empty());
    assert_eq!(done.lines.len(), out.lines.len());
    let untouched = LineId { key: 50, part: 0 };
    assert_eq!(after.line(untouched), w.line(untouched));
}

#[test]
fn a_junction_survives_a_push() {
    // Line 2 ends on the middle of line 1: line 1 is cut there and both ends stay.
    let lines = vec![
        line(1, 5, &[(10_000, 4_000), (10_000, 16_000)]),
        line(2, 5, &[(10_000, 12_000), (15_000, 12_000)]),
    ];
    let w = world(lines, vec![], vec![]);
    assert_eq!(w.line_ids().count(), 3);
    let out = route(&w, head(1, (5_000, 8_000)), (10_200, 8_000), Mode::Shove);
    assert_eq!(out.lines.len(), 1);
    assert_eq!(out.lines[0].0, LineId { key: 1, part: 0 });
    assert_eq!(out.lines[0].1.last().map(|v| v.at), Some(at(10_000, 12_000)));
    check(&w, &out);
}

fn pair(max_uncoupled: Option<Nm>) -> Bundle {
    let member = |key: u64, y: i64| Member {
        key,
        net: Some(key as u32),
        width: Nm(um(150)),
        from: at(4_000, y),
        to: None,
    };
    Bundle {
        layer: TOP,
        members: vec![member(201, 10_400), member(202, 9_600)],
        gaps: vec![Nm(um(200))],
        max_uncoupled,
    }
}

fn drag(w: &World, action: Action, to: (i64, i64), mode: Mode) -> Outcome {
    w.drag(&Flat, &action, at(to.0, to.1), &options(mode))
}

#[test]
fn a_pair_runs_coupled_around_a_pad() {
    let w = world(vec![], vec![], vec![pad(1, 9, (10_000, 10_000), (1_000, 1_000))]);
    let out = drag(&w, Action::Bundle(pair(None)), (16_000, 11_000), Mode::Walkaround);
    assert_eq!(out.status, Status::Reached, "{out:#?}");
    assert_eq!(out.heads.len(), 2);
    check(&w, &out);
    // The gap is kept: the ends lie one pitch apart around the pointer.
    let ends: Vec<Point2> = out.heads.iter().map(|h| h.path.last().unwrap().at).collect();
    assert_eq!(
        exact::dist_sq(ends[0], ends[1]),
        i128::from(um(350)) * i128::from(um(350))
    );
    assert!(
        out.uncoupled.iter().all(|u| *u < Nm(um(2_500))),
        "{:?}",
        out.uncoupled
    );
}

#[test]
fn a_pair_respects_its_uncoupled_length() {
    let w = world(vec![], vec![], vec![]);
    let free = drag(&w, Action::Bundle(pair(None)), (16_000, 10_000), Mode::Walkaround);
    let most = free.uncoupled.iter().max().copied().unwrap();
    let tight = drag(
        &w,
        Action::Bundle(pair(Some(Nm(10_000)))),
        (16_000, 10_000),
        Mode::Walkaround,
    );
    assert_eq!(tight.status, Status::Blocked);
    let enough = drag(
        &w,
        Action::Bundle(pair(Some(most))),
        (16_000, 10_000),
        Mode::Walkaround,
    );
    assert_eq!(enough, free);
}

#[test]
fn a_bundle_pushes_and_ends_on_pads() {
    let w = world(
        vec![line(1, 5, &[(10_000, 9_000), (10_000, 11_000)])],
        vec![],
        vec![],
    );
    let mut b = pair(None);
    let out = drag(&w, Action::Bundle(b.clone()), (12_000, 9_000), Mode::Shove);
    assert_eq!((out.status, out.fell_back), (Status::Reached, false), "{out:#?}");
    check(&w, &out);
    b.members[0].to = Some(at(16_000, 12_400));
    b.members[1].to = Some(at(16_000, 11_600));
    let out = drag(&w, Action::Bundle(b), (0, 0), Mode::Walkaround);
    assert_eq!(out.status, Status::Reached, "{out:#?}");
    let ends: Vec<Point2> = out.heads.iter().map(|h| h.path.last().unwrap().at).collect();
    assert_eq!(ends, [at(16_000, 12_400), at(16_000, 11_600)]);
    check(&w, &out);
}

#[test]
fn a_pair_keeps_its_partner_off_copper_of_one_member() {
    // A pad and a line of the first member's net: nothing for that member, in the way of the other.
    let w = world(
        vec![line(1, 201, &[(13_000, 8_000), (13_000, 12_000)])],
        vec![],
        vec![pad(1, 201, (9_000, 10_000), (1_000, 1_000))],
    );
    for mode in [Mode::Walkaround, Mode::Shove] {
        let out = drag(&w, Action::Bundle(pair(None)), (16_000, 10_000), mode);
        assert_eq!(out.status, Status::Reached, "{out:#?}");
        check(&w, &out);
    }
}

#[test]
fn a_pair_gathers_beside_what_stands_between_its_pads() {
    let w = world(vec![], vec![], vec![pad(1, 9, (4_000, 10_000), (600, 500))]);
    let mut b = pair(None);
    b.members[0].from = at(4_000, 11_000);
    b.members[1].from = at(4_000, 9_000);
    let out = drag(&w, Action::Bundle(b), (14_000, 10_000), Mode::Walkaround);
    assert_eq!(out.status, Status::Reached, "{out:#?}");
    check(&w, &out);
}

#[test]
fn a_line_pushed_onto_something_fixed_goes_around_it() {
    // The head pushes line 1 to the right, onto a pad: line 1 goes around the pad, the head stays.
    let w = world(
        vec![line(1, 5, &[(10_000, 3_000), (10_000, 17_000)])],
        vec![],
        vec![pad(2, 9, (10_800, 10_000), (400, 400))],
    );
    let out = route(&w, head(1, (6_000, 10_000)), (10_000, 10_000), Mode::Shove);
    assert_eq!((out.status, out.fell_back), (Status::Reached, false));
    assert_eq!(out.lines.len(), 1);
    check(&w, &out);
}

#[test]
fn a_segment_is_dragged_parallel_and_pushes() {
    let course = [(4_000, 6_000), (6_000, 8_000), (12_000, 8_000), (14_000, 6_000)];
    let lines = vec![
        line(1, 5, &course),
        line(2, 6, &[(5_000, 9_000), (13_000, 9_000)]),
    ];
    let w = world(lines, vec![], vec![]);
    let action = Action::Segment {
        line: LineId { key: 1, part: 0 },
        vertex: 1,
    };
    let alone = drag(&w, action.clone(), (9_000, 7_000), Mode::Walkaround);
    let p: Vec<Point2> = alone.lines[0].1.iter().map(|v| v.at).collect();
    assert_eq!(
        p,
        [
            at(4_000, 6_000),
            at(5_000, 7_000),
            at(13_000, 7_000),
            at(14_000, 6_000)
        ]
    );
    let push = drag(&w, action, (9_000, 8_800), Mode::Shove);
    assert_eq!((push.lines.len(), push.fell_back), (2, false), "{push:#?}");
    check(&w, &push);
}

#[test]
fn a_via_is_dragged_with_its_lines() {
    let lines = vec![
        line(1, 5, &[(10_000, 10_000), (10_000, 16_000)]),
        on(BOTTOM, 2, 5, &[(10_000, 10_000), (16_000, 10_000)]),
        line(3, 6, &[(8_000, 5_000), (8_000, 15_000)]),
    ];
    let w = world(lines, vec![via(7, 5, (10_000, 10_000))], vec![]);
    let around = drag(&w, Action::Via(ViaId(7)), (8_100, 10_000), Mode::Walkaround);
    assert_eq!(around.status, Status::Short);
    check(&w, &around);
    let push = drag(&w, Action::Via(ViaId(7)), (8_100, 10_000), Mode::Shove);
    assert_eq!((push.status, push.lines.len()), (Status::Reached, 3), "{push:#?}");
    assert_eq!(push.moved_vias, [(ViaId(7), at(8_100, 10_000))]);
    check(&w, &push);
}

#[test]
fn arcs_stay_arcs_outside_the_changed_stretch() {
    let arc = |clockwise| {
        Some(Arc {
            center: at(6_000, 10_000),
            clockwise,
        })
    };
    let mut l = line(1, 5, &[(4_000, 10_000), (6_000, 12_000), (16_000, 12_000)]);
    l.path[0].arc = arc(true);
    let w = world(vec![l.clone()], vec![], vec![]);
    let id = LineId { key: 1, part: 0 };
    assert_eq!(w.line(id).unwrap(), l);
    let out = route(&w, head(1, (12_000, 5_000)), (12_000, 12_100), Mode::Shove);
    assert_eq!(out.lines.len(), 1);
    assert_eq!(out.lines[0].1[0], l.path[0]);
    check(&w, &out);
    // A line keeps its distance from the arc itself, not from its chord.
    let near = route(&w, head(1, (3_000, 14_000)), (4_600, 11_400), Mode::Walkaround);
    check(&w, &near);
}

#[test]
fn distances_depend_on_the_region() {
    /// Twice the clearance right of x = 10 mm.
    struct Region;
    impl Rules for Region {
        fn clearance(&self, a: &Copper, b: &Copper, _layer: usize) -> Nm {
            let right = a.max.x.min(b.max.x) > Nm(um(10_000));
            Nm(um(if right { 400 } else { 200 }))
        }
        fn max_clearance(&self) -> Nm {
            Nm(um(400))
        }
    }
    let solids = vec![
        pad(1, 9, (5_000, 10_000), (1_000, 1_000)),
        pad(2, 9, (15_000, 10_000), (1_000, 1_000)),
    ];
    let w = world(vec![], vec![], solids);
    let out = w.drag(
        &Region,
        &Action::Route(head(1, (2_000, 10_000))),
        at(18_000, 10_000),
        &options(Mode::Walkaround),
    );
    assert_eq!(out.status, Status::Reached);
    assert!(oracle::violations(&w.with(&out), &Region).is_empty());
}

/// Lines, vias and pads of many nets, thinned out until the board is legal.
pub fn random_board(items: &[(u8, i64, i64, i64, i64)]) -> World {
    let (mut lines, mut vias, mut solids) = (Vec::new(), Vec::new(), Vec::new());
    for (i, &(kind, x, y, dx, dy)) in items.iter().enumerate() {
        let (key, net) = (i as u64, 10 + i as u32);
        let (x, y) = (1_000 + x * 50, 1_000 + y * 50);
        let kept = (lines.len(), vias.len(), solids.len());
        match kind % 4 {
            0 | 1 => {
                let to = (x + dx * 100, y + dy * 100);
                let (a, b) = (at(x, y), at(to.0, to.1));
                let mid = walk::legs(a, b, Posture::Diagonal)[0];
                let mut l = line(key, net, &[(x, y), to]);
                if mid != b {
                    l.path.insert(1, mid.into());
                }
                if a != b {
                    lines.push(l);
                }
            }
            2 => {
                vias.push(via(key, net, (x, y)));
                lines.push(on(BOTTOM, key, net, &[(x, y), (x + dx * 100, y)]));
            }
            _ => solids.push(pad(key, net, (x, y), (300 + dx.abs() * 20, 300 + dy.abs() * 20))),
        }
        let bad = |l: &Line| {
            l.path.iter().any(|v| {
                [v.at.x, v.at.y]
                    .iter()
                    .any(|c| *c < Nm(um(500)) || *c > Nm(um(19_500)))
            })
        };
        let w = world(lines.clone(), vias.clone(), solids.clone());
        if lines.iter().any(bad) || !oracle::violations(&w, &Flat).is_empty() {
            lines.truncate(kept.0);
            vias.truncate(kept.1);
            solids.truncate(kept.2);
        }
    }
    world(lines, vias, solids)
}

fn mode_of(i: u8) -> Mode {
    [Mode::Walkaround, Mode::Shove, Mode::Hug][usize::from(i % 3)]
}

proptest! {

    /// On any legal board every drag ends in a legal board by an independent measure, ends stay joined, the
    /// answer repeats, and smoothing keeps all that.
    #[test]
    fn drags_keep_a_legal_board_legal(
        items in prop::collection::vec((any::<u8>(), 0i64..360, 0i64..360, -60i64..60, -60i64..60), 10..60),
        from in (20i64..380, 20i64..380),
        to in (20i64..380, 20i64..380),
        mode in any::<u8>(),
    ) {
        let w = random_board(&items);
        let h = head(1, (from.0 * 50, from.1 * 50));
        let probe = World::new(Parts {
            layers: 2,
            lines: vec![line(1, 1, &[(from.0 * 50, from.1 * 50), (from.0 * 50, from.1 * 50 + 1)])],
            ..Parts::default()
        });
        let start = probe.line(LineId { key: 1, part: 0 }).unwrap();
        let mut with_start = Outcome::new(Status::Reached);
        with_start.heads.push(start);
        prop_assume!(oracle::violations(&w.with(&with_start), &Flat).is_empty());
        let pointer = (to.0 * 50, to.1 * 50);
        let out = route(&w, h, pointer, mode_of(mode));
        check(&w, &out);
        prop_assert_eq!(&route(&w, h, pointer, mode_of(mode)), &out);
        let (after, done) = w.commit(&Flat, &out);
        prop_assert!(oracle::violations(&after, &Flat).is_empty(), "{:?}", done);
        check(&w, &done);
    }

    /// A push moves nothing it could have left where it was.
    #[test]
    fn a_push_moves_only_what_is_in_the_way(
        items in prop::collection::vec((any::<u8>(), 0i64..360, 0i64..360, -60i64..60, -60i64..60), 20..60),
        from in (20i64..380, 20i64..380),
        to in (20i64..380, 20i64..380),
    ) {
        let w = random_board(&items);
        let out = route(&w, head(1, (from.0 * 50, from.1 * 50)), (to.0 * 50, to.1 * 50), Mode::Shove);
        let held = |id: &LineId| {
            let path = w.line(*id).unwrap().path;
            let ends = [path[0].at, path[path.len() - 1].at];
            w.vias().iter().any(|v| ends.contains(&v.at) && out.moved_vias.iter().any(|m| m.0.0 == v.key))
        };
        for (i, (id, _)) in out.lines.iter().enumerate() {
            if held(id) {
                continue;
            }
            let mut less = out.clone();
            less.lines.remove(i);
            prop_assert!(!oracle::violations(&w.with(&less), &Flat).is_empty(), "{:?} of {:?}", id, out);
        }
    }

    /// The same for dragged corners, pieces and vias.
    #[test]
    fn edits_keep_a_legal_board_legal(
        items in prop::collection::vec((any::<u8>(), 0i64..360, 0i64..360, -60i64..60, -60i64..60), 10..60),
        pick in any::<u16>(),
        to in (20i64..380, 20i64..380),
        mode in 0u8..2,
    ) {
        let w = random_board(&items);
        let ids: Vec<LineId> = w.line_ids().collect();
        prop_assume!(!ids.is_empty());
        let line = ids[usize::from(pick) % ids.len()];
        let mut actions = vec![Action::Segment { line, vertex: 0 }, Action::Corner { line, vertex: 1 }];
        actions.extend(w.vias().first().map(|v| Action::Via(ViaId(v.key))));
        for action in actions {
            if matches!(action, Action::Corner { .. }) && w.line(line).is_some_and(|l| l.path.len() < 3) {
                continue;
            }
            let out = drag(&w, action, (to.0 * 50, to.1 * 50), mode_of(mode));
            check(&w, &out);
        }
    }
}
