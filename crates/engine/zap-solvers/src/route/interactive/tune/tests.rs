use proptest::prelude::*;

use zap_base::num::{Nm, Point2};

use super::super::tests::{Flat, at, line, oracle, pad, random_board, um, via, world};
use super::super::{Action, LineId, Mode, Options, Status, Vertex, World, exact};
use super::*;

const SHAPES: [Shape; 3] = [Shape::Trombone, Shape::Accordion, Shape::Sawtooth];

fn corners() -> [Corner; 3] {
    [
        Corner::Square,
        Corner::Chamfer(Nm(um(150))),
        Corner::Round(Nm(um(250))),
    ]
}

fn style(shape: Shape) -> Style {
    Style {
        shape,
        amplitude: Nm(um(1_200)),
        spacing: Nm(um(300)),
        corner: Corner::Chamfer(Nm(um(150))),
        side: Side::Both,
    }
}

fn id(key: u64) -> LineId {
    LineId { key, part: 0 }
}

fn signal(keys: &[u64]) -> Signal {
    Signal {
        lines: keys.iter().map(|k| id(*k)).collect(),
        added: Reading::default(),
    }
}

fn length_target(to: Option<i64>, tolerance: i64) -> Target {
    Target::Length {
        to: to.map(|v| Nm(um(v))),
        tolerance: Nm(um(tolerance)),
    }
}

fn request(members: Vec<Member>, target: Target, style: Style) -> Request {
    Request {
        members,
        target,
        style,
        stretches: Vec::new(),
        medium: Medium::default(),
    }
}

/// The length measured without the engine: floating point, arcs from chord and radius.
fn measured(path: &[Vertex]) -> f64 {
    path.windows(2)
        .map(|w| {
            let d = |a: Point2, b: Point2| ((a.x.0 - b.x.0) as f64).hypot((a.y.0 - b.y.0) as f64);
            let chord = d(w[0].at, w[1].at);
            match w[0].arc {
                None => chord,
                Some(arc) => {
                    // Corners are a quarter turn at most.
                    let r = d(w[0].at, arc.center);
                    2.0 * r * (chord / (2.0 * r)).asin()
                }
            }
        })
        .sum()
}

fn dense(path: &[Vertex]) -> Vec<(Point2, Point2)> {
    super::super::path::Path::new(path)
        .points()
        .windows(2)
        .map(|w| (w[0], w[1]))
        .collect()
}

/// The least distance between parts of the line that lie at least `apart` from each other along it.
fn own_distance(path: &[Vertex], apart: f64) -> f64 {
    let pieces = dense(path);
    let long = |a: Point2, b: Point2| exact::dist_sq(a, b) as f64;
    let mut start = vec![0.0];
    for (a, b) in &pieces {
        start.push(start[start.len() - 1] + long(*a, *b).sqrt());
    }
    let mut best = f64::INFINITY;
    for i in 0..pieces.len() {
        for j in i + 1..pieces.len() {
            if start[j] - start[i + 1] < apart {
                continue;
            }
            let ((a, b), (c, d)) = (pieces[i], pieces[j]);
            if exact::crosses(a, b, c, d) {
                return 0.0;
            }
            let to = crate::route::dist_sq_point_segment;
            let least = [to(a, c, d), to(b, c, d), to(c, a, b), to(d, a, b)];
            best = best.min(least.into_iter().min().unwrap() as f64);
        }
    }
    best.sqrt()
}

/// Checks a result against everything it promises and gives the board with it.
fn verify(w: &World, r: &Request, out: &Tuning) -> World {
    let after = w.with(&out.outcome());
    let bad = oracle::violations(&after, &Flat);
    assert!(bad.is_empty(), "{bad:?}\n{out:#?}");
    // The meanders alone give the same lines.
    let mut lines: Vec<(LineId, Line)> = Vec::new();
    for m in &out.meanders {
        let bases: Vec<Line> = m
            .lines
            .iter()
            .map(|l| {
                let known = lines.iter().find(|k| k.0 == *l);
                known.map_or_else(|| w.line(*l).unwrap(), |k| k.1.clone())
            })
            .collect();
        for ((l, mut base), path) in m
            .lines
            .iter()
            .zip(bases)
            .zip(m.lay(&lines_of(w, &lines, m)).unwrap())
        {
            base.path = path;
            lines.retain(|k| k.0 != *l);
            lines.push((*l, base));
        }
    }
    lines.sort_by_key(|l| l.0);
    let laid: Vec<_> = lines.into_iter().map(|(l, line)| (l, line.path)).collect();
    assert_eq!(laid, out.lines);
    for (l, path) in &out.lines {
        let old = w.line(*l).unwrap();
        assert_eq!(
            (path[0].at, path[path.len() - 1].at),
            (old.path[0].at, old.path[old.path.len() - 1].at)
        );
        let kept = (r.style.spacing.0 + old.width.0) as f64;
        let own = own_distance(path, 2.0 * kept);
        assert!(own >= kept - 3.0, "{own} < {kept}: {path:?}");
        assert!(measured(path) >= measured(&old.path));
    }
    if let Target::Length { tolerance, .. } = r.target {
        let Quantity::Length(goal) = out.target else {
            panic!("{:?}", out.target)
        };
        let all: Vec<&Signal> = r
            .members
            .iter()
            .flat_map(|m| match m {
                Member::Single(s) => vec![s],
                Member::Pair { signals, .. } => signals.iter().collect(),
            })
            .collect();
        for (s, tuned) in all.into_iter().zip(&out.signals) {
            let real: f64 = s
                .lines
                .iter()
                .map(|l| {
                    let path = out.lines.iter().find(|k| k.0 == *l).map(|k| k.1.clone());
                    measured(&path.unwrap_or_else(|| w.line(*l).unwrap().path))
                })
                .sum();
            assert!(
                (real - tuned.after.length.0 as f64).abs() < 3.0,
                "{real} {tuned:?}"
            );
            let off = (goal.0 - tuned.after.length.0).abs();
            assert_eq!(tuned.verdict == Verdict::Met, off <= tolerance.0);
            if tuned.after != tuned.before {
                assert!(tuned.after.length.0 <= goal.0 + 1, "{tuned:?}");
            }
        }
    }
    after
}

fn lines_of(w: &World, known: &[(LineId, Line)], m: &Meander) -> Vec<Line> {
    m.lines
        .iter()
        .map(|l| {
            let k = known.iter().find(|k| k.0 == *l);
            k.map_or_else(|| w.line(*l).unwrap(), |k| k.1.clone())
        })
        .collect()
}

#[test]
fn every_shape_meets_a_length_in_every_direction() {
    let ways = [
        ((2_000, 10_000), (18_000, 10_000)),
        ((10_000, 18_000), (10_000, 2_000)),
        ((3_000, 3_000), (15_000, 15_000)),
        ((15_000, 4_000), (4_000, 15_000)),
        // In none of the eight directions.
        ((3_000, 5_000), (16_000, 12_000)),
    ];
    for (a, b) in ways {
        let w = world(vec![line(1, 5, &[a, b])], vec![], vec![]);
        let long = line_length(&w.line(id(1)).unwrap().path).0 / 1_000;
        for shape in SHAPES {
            for corner in corners() {
                for more in [120, 700, 2_500, 6_000] {
                    if shape == Shape::Sawtooth && more > 2_500 {
                        continue;
                    }
                    let r = request(
                        vec![Member::Single(signal(&[1]))],
                        length_target(Some(long + more), 50),
                        Style {
                            corner,
                            ..style(shape)
                        },
                    );
                    let out = w.tune(&Flat, &r);
                    assert!(out.met, "{shape:?} {corner:?} +{more} {a:?}: {:?}", out.signals);
                    verify(&w, &r, &out);
                    // To a few nanometres, not only within the tolerance.
                    let off = um(long + more) - out.signals[0].after.length.0;
                    assert!((0..60).contains(&off), "{shape:?} {corner:?} +{more}: {off}");
                    assert_eq!(w.tune(&Flat, &r), out);
                }
            }
        }
    }
}

#[test]
fn lobes_have_one_size_and_stay_within_the_amplitude() {
    let w = world(
        vec![line(1, 5, &[(2_000, 10_000), (18_000, 10_000)])],
        vec![],
        vec![],
    );
    let r = request(
        vec![Member::Single(signal(&[1]))],
        length_target(Some(24_000), 100),
        style(Shape::Accordion),
    );
    let out = w.tune(&Flat, &r);
    let lobes = &out.meanders[0].lobes;
    let sizes: Vec<i64> = lobes.iter().map(|l| l.size).collect();
    let (min, max) = (sizes.iter().min().unwrap(), sizes.iter().max().unwrap());
    assert!(max - min <= 1 && *max <= um(1_200), "{sizes:?}");
    // On both sides in turn.
    assert!(lobes.windows(2).all(|l| l[0].left != l[1].left), "{lobes:?}");
    verify(&w, &r, &out);
    let one_side = Request {
        style: Style {
            side: Side::Right,
            ..r.style
        },
        ..r
    };
    let out = w.tune(&Flat, &one_side);
    assert!(out.met && out.lines[0].1.iter().all(|v| v.at.y <= Nm(um(10_000))));
    verify(&w, &one_side, &out);
}

#[test]
fn a_trombone_folds_the_line_beside_itself() {
    let w = world(
        vec![line(1, 5, &[(2_000, 10_000), (18_000, 10_000)])],
        vec![],
        vec![],
    );
    let r = request(
        vec![Member::Single(signal(&[1]))],
        length_target(Some(30_000), 100),
        style(Shape::Trombone),
    );
    let out = w.tune(&Flat, &r);
    assert_eq!(out.meanders[0].lobes.len(), 1, "{out:#?}");
    assert_eq!(out.meanders[0].lobes[0].folds, 1);
    verify(&w, &r, &out);
}

#[test]
fn lobes_keep_clear_of_other_copper() {
    let solids = vec![
        pad(10, 9, (6_000, 10_800), (1_000, 600)),
        pad(11, 9, (12_000, 9_000), (3_000, 800)),
        // A pad of its own net would shorten the line.
        pad(12, 5, (15_000, 11_000), (600, 600)),
    ];
    let lines = vec![
        line(1, 5, &[(2_000, 10_000), (18_000, 10_000)]),
        line(2, 6, &[(2_000, 11_600), (18_000, 11_600)]),
    ];
    let w = world(lines, vec![], solids);
    for shape in SHAPES {
        let more = if shape == Shape::Sawtooth { 1_000 } else { 4_000 };
        let r = request(
            vec![Member::Single(signal(&[1]))],
            length_target(Some(16_000 + more), 50),
            style(shape),
        );
        let out = w.tune(&Flat, &r);
        assert!(out.met, "{shape:?} {:?}", out.signals);
        let after = verify(&w, &r, &out);
        let path = after.line(id(1)).unwrap().path;
        let own = oracle::nearest_own(&after, 1, 12);
        assert!(own >= um(300) as f64 - 2.0, "{shape:?} {own}: {path:?}");
    }
}

#[test]
fn what_needs_nothing_or_has_no_room_says_so() {
    let mut walls = vec![pad(10, 9, (10_000, 10_500), (19_000, 400))];
    walls.push(pad(11, 9, (10_000, 9_500), (19_000, 400)));
    let w = world(
        vec![line(1, 5, &[(2_000, 10_000), (18_000, 10_000)])],
        vec![],
        walls,
    );
    let ask = |to: i64| {
        request(
            vec![Member::Single(signal(&[1]))],
            length_target(Some(to), 100),
            style(Shape::Accordion),
        )
    };
    let near = w.tune(&Flat, &ask(16_090));
    assert!(near.met && near.lines.is_empty());
    let long = w.tune(&Flat, &ask(15_000));
    assert!(!long.met && long.lines.is_empty());
    assert_eq!(long.signals[0].verdict, Verdict::Long);
    let short = w.tune(&Flat, &ask(20_000));
    assert!(!short.met && short.lines.is_empty());
    assert_eq!(short.signals[0].verdict, Verdict::Short);
    assert_eq!(short.outcome().status, Status::Short);
}

#[test]
fn a_stretch_bounds_the_lobes_and_grows_with_the_pointer() {
    let w = world(
        vec![line(1, 5, &[(2_000, 10_000), (18_000, 10_000)])],
        vec![],
        vec![],
    );
    let mut got = Vec::new();
    for x in [5_000, 8_000, 12_000, 8_000] {
        let r = Request {
            stretches: vec![Stretch {
                line: id(1),
                from: at(4_000, 10_300),
                to: at(x, 9_000),
            }],
            ..request(
                vec![Member::Single(signal(&[1]))],
                length_target(Some(60_000), 100),
                style(Shape::Accordion),
            )
        };
        let out = w.tune(&Flat, &r);
        assert_eq!(out.signals[0].verdict, Verdict::Short);
        for v in out
            .lines
            .iter()
            .flat_map(|l| &l.1)
            .filter(|v| v.at.y != Nm(um(10_000)))
        {
            assert!(v.at.x >= Nm(um(4_000)) && v.at.x <= Nm(um(x)), "{v:?}");
        }
        verify(&w, &r, &out);
        got.push(out);
    }
    assert!(got[0].signals[0].after.length < got[1].signals[0].after.length);
    assert!(got[1].signals[0].after.length < got[2].signals[0].after.length);
    // Back at a place the answer is the same.
    assert_eq!(got[1], got[3]);
}

fn pair_board(more: i64) -> World {
    let lines = vec![
        line(1, 5, &[(2_000, 10_000), (12_000, 10_000), (16_000, 14_000)]),
        // 0.4 mm to the right, exactly on the straight run and a little farther on the diagonal one.
        line(2, 6, &[(2_000 - more, 9_600), (12_166, 9_600), (16_283, 13_717)]),
    ];
    world(lines, vec![], vec![])
}

fn pair(skew: Option<i64>) -> Member {
    Member::Pair {
        signals: [signal(&[1]), signal(&[2])],
        skew: skew.map(|s| Quantity::Length(Nm(um(s)))),
    }
}

#[test]
fn a_pair_meets_a_length_with_coupled_lobes() {
    let w = pair_board(300);
    for shape in SHAPES {
        for corner in corners() {
            for side in [Side::Both, Side::Left, Side::Right] {
                if side != Side::Both && corner == corners()[2] {
                    continue;
                }
                let more = if shape == Shape::Sawtooth { 1_600 } else { 5_000 };
                let r = request(
                    vec![pair(Some(20))],
                    length_target(Some(15_700 + more), 50),
                    Style {
                        corner,
                        side,
                        amplitude: Nm(um(1_800)),
                        ..style(shape)
                    },
                );
                let out = w.tune(&Flat, &r);
                assert!(out.met, "{shape:?} {corner:?} {side:?}: {:#?}", out.signals);
                verify(&w, &r, &out);
                assert_eq!(
                    out.meanders[0].lines,
                    [id(1), id(2)],
                    "{shape:?} {corner:?} {side:?}"
                );
                let apart = out.signals[0].after.length.0 - out.signals[1].after.length.0;
                assert!(apart.abs() < 100, "{shape:?} {corner:?}: {apart}");
            }
        }
    }
}

#[test]
fn a_pair_keeps_its_gap_through_coupled_lobes() {
    let w = world(
        vec![
            line(1, 5, &[(2_000, 10_000), (18_000, 10_000)]),
            line(2, 6, &[(2_000, 9_600), (18_000, 9_600)]),
        ],
        vec![],
        vec![],
    );
    for corner in corners() {
        let r = request(
            vec![pair(None)],
            length_target(Some(24_000), 50),
            Style {
                corner,
                ..style(Shape::Accordion)
            },
        );
        let out = w.tune(&Flat, &r);
        assert!(out.met, "{:?}", out.signals);
        verify(&w, &r, &out);
        // Every corner of one line has the other 0.4 mm away, up to what a chamfer and rounding change.
        let (a, b) = (dense(&out.lines[0].1), dense(&out.lines[1].1));
        for (p, _) in &a[1..] {
            let to = b
                .iter()
                .map(|s| crate::route::dist_sq_point_segment(*p, s.0, s.1))
                .min()
                .unwrap() as f64;
            let most = if corner == Corner::Square { 570.0 } else { 440.0 };
            // Measured to chords, which lie up to a micrometre inside their arc.
            assert!(
                to.sqrt() >= 398_990.0 && to.sqrt() <= most * 1e3,
                "{corner:?} {p:?} {}",
                to.sqrt()
            );
        }
    }
}

#[test]
fn skew_is_made_up_on_the_shorter_member_away_from_the_other() {
    let w = pair_board(1_100);
    for shape in SHAPES {
        let r = request(vec![pair(Some(20))], length_target(None, 100), style(shape));
        let out = w.tune(&Flat, &r);
        assert!(out.met, "{shape:?} {:?}", out.signals);
        assert_eq!(out.lines.len(), 1);
        assert_eq!(out.lines[0].0, id(1), "the shorter one");
        verify(&w, &r, &out);
        let m = &out.meanders[0];
        assert!(
            m.lobes.iter().all(|l| l.left),
            "the other runs on the right: {m:?}"
        );
    }
}

#[test]
fn a_group_is_as_long_as_its_longest() {
    let mut lines = Vec::new();
    for i in 0..5i64 {
        let y = 4_000 + 2_600 * i;
        lines.push(line(
            i as u64,
            10 + i as u32,
            &[(2_000 + 700 * i, y), (18_000, y)],
        ));
    }
    let w = world(lines, vec![], vec![]);
    let members = (0..5).map(|k| Member::Single(signal(&[k]))).collect();
    let r = request(members, length_target(None, 25), style(Shape::Accordion));
    let out = w.tune(&Flat, &r);
    assert!(out.met, "{:?}", out.signals);
    assert_eq!(out.target, Quantity::Length(Nm(um(16_000))));
    assert_eq!(out.lines.len(), 4);
    verify(&w, &r, &out);
}

#[test]
fn a_pair_and_a_single_make_a_group() {
    let mut lines: Vec<Line> = pair_board(0)
        .line_ids()
        .filter_map(|l| pair_board(0).line(l))
        .collect();
    lines.push(line(3, 7, &[(1_000, 4_000), (19_000, 4_000)]));
    let w = world(lines, vec![], vec![]);
    let members = vec![pair(Some(20)), Member::Single(signal(&[3]))];
    let r = request(members, length_target(None, 25), style(Shape::Accordion));
    let out = w.tune(&Flat, &r);
    assert!(out.met, "{:?}", out.signals);
    verify(&w, &r, &out);
}

/// A signal over two layers with a via, tuned by time: the slower layer counts more, the barrel counts.
#[test]
fn delay_counts_layers_and_barrels() {
    use crate::pcb::si::{Above, Dielectric, Method, impedance};
    let slowness = |above: Above| {
        let line = crate::pcb::si::Line {
            width: Nm(200_000),
            thickness: Nm(35_000),
            pair_gap: None,
            coplanar_gap: None,
            below: Dielectric {
                height: Nm(210_000),
                er: 4.4,
            },
            above,
        };
        let mode = *impedance(&line, Method::Auto).unwrap().signal_mode();
        Slowness::from_seconds_per_metre(mode.delay_per_metre.nominal).unwrap()
    };
    let outer = slowness(Above::Open(None));
    let inner = slowness(Above::Plane(Dielectric {
        height: Nm(210_000),
        er: 4.4,
    }));
    assert!(
        outer < inner && inner.0 > 6_000_000 && inner.0 < 8_000_000,
        "{outer:?} {inner:?}"
    );
    let mut second = line(2, 5, &[(10_000, 10_000), (10_000, 2_000)]);
    second.layer = 1;
    let w = world(
        vec![line(1, 5, &[(2_000, 10_000), (10_000, 10_000)]), second],
        vec![via(7, 5, (10_000, 10_000))],
        vec![],
    );
    let medium = Medium {
        depth: vec![Nm(0), Nm(um(1_000))],
        slowness: vec![outer, inner],
        barrel: inner,
    };
    let s = signal(&[1, 2]);
    let now = w.reading(&medium, &s);
    assert_eq!(now.length, Nm(um(17_000)));
    let by_hand = 8.0 * outer.0 as f64 + 9.0 * inner.0 as f64;
    assert!((now.delay.0 as f64 - by_hand).abs() < 5.0, "{now:?} {by_hand}");
    let to = Delay(now.delay.0 + 20_000_000);
    let r = Request {
        medium,
        ..request(
            vec![Member::Single(s)],
            Target::Delay {
                to: Some(to),
                tolerance: Delay(100_000),
            },
            style(Shape::Accordion),
        )
    };
    let out = w.tune(&Flat, &r);
    assert!(out.met, "{:?}", out.signals);
    assert!(
        (to.0 - out.signals[0].after.delay.0).abs() < 1_000,
        "{:?}",
        out.signals
    );
    verify(&w, &r, &out);
}

#[test]
fn a_tuned_line_can_be_pushed_and_stays_legal() {
    let w = world(
        vec![line(1, 5, &[(2_000, 10_000), (18_000, 10_000)])],
        vec![],
        vec![],
    );
    let r = request(
        vec![Member::Single(signal(&[1]))],
        length_target(Some(20_000), 100),
        style(Shape::Accordion),
    );
    let after = verify(&w, &r, &w.tune(&Flat, &r));
    let head = super::super::tests::head(1, (10_000, 4_000));
    let options = Options {
        mode: Mode::Shove,
        ..Options::default()
    };
    let out = after.drag(&Flat, &Action::Route(head), at(10_000, 9_000), &options);
    assert!(oracle::violations(&after.with(&out), &Flat).is_empty());
}

/// The lobes of both lines could take the whole run, and the shorter line found no room for what it lacks alone: 38 µm
/// short in the first case, which `pairs_come_out_legal_and_equal` found.
#[test]
fn a_pair_near_the_end_of_its_room_still_comes_out_equal() {
    for (gap, ahead, more) in [(390, 321, 2_966), (371, 424, 2_990), (390, 318, 2_990)] {
        for dir in 0..8 {
            let (ux, uy) = exact::unit(dir);
            let on = |u: i64, v: i64| (10_000 + ux * u - uy * v, 10_000 + uy * u + ux * v);
            let pitch = 200 + gap;
            let lines = vec![
                line(1_001, 1, &[on(-5_000, 0), on(5_000, 0)]),
                line(1_002, 2, &[on(-5_000 + ahead, pitch), on(5_000, pitch)]),
            ];
            let w = world(lines, vec![], vec![]);
            let long = line_length(&w.line(id(1_001)).unwrap().path).0;
            let member = Member::Pair {
                signals: [signal(&[1_001]), signal(&[1_002])],
                skew: None,
            };
            let target = Target::Length {
                to: Some(Nm(long + um(more))),
                tolerance: Nm(um(20)),
            };
            let style = Style {
                corner: Corner::Round(Nm(um(250))),
                ..style(Shape::Trombone)
            };
            let r = request(vec![member], target, style);
            let out = w.tune(&Flat, &r);
            assert!(out.met, "{gap} {ahead} {more} {dir}: {:?}", out.signals);
            verify(&w, &r, &out);
        }
    }
}
proptest! {
    /// On any legal board any tuning ends in a legal board by an independent measure, keeps its own
    /// spacing, never goes beyond the target, says truly whether it met it, and is made again from its
    /// parameters.
    #[test]
    fn tuning_keeps_a_legal_board_legal(
        items in prop::collection::vec((any::<u8>(), 0i64..360, 0i64..360, -60i64..60, -60i64..60), 10..50),
        pick in any::<u16>(),
        more in 50i64..8_000,
        amplitude in 300i64..2_500,
        spacing in 200i64..600,
        shape in 0usize..3,
        corner in 0usize..3,
        count in 1usize..4,
    ) {
        let w = random_board(&items);
        let ids: Vec<LineId> = w.line_ids().collect();
        prop_assume!(!ids.is_empty());
        let start = usize::from(pick);
        let mut members = Vec::new();
        let mut longest = 0;
        for k in 0..count.min(ids.len()) {
            let l = ids[(start + k) % ids.len()];
            longest = longest.max(line_length(&w.line(l).unwrap().path).0);
            members.push(Member::Single(Signal { lines: vec![l], added: Reading::default() }));
        }
        let style = Style {
            shape: SHAPES[shape],
            amplitude: Nm(um(amplitude)),
            spacing: Nm(um(spacing)),
            corner: corners()[corner],
            side: Side::Both,
        };
        let target = Target::Length { to: Some(Nm(longest + um(more))), tolerance: Nm(um(20)) };
        let r = request(members, target, style);
        let out = w.tune(&Flat, &r);
        verify(&w, &r, &out);
        prop_assert_eq!(w.tune(&Flat, &r), out);
    }

    /// The same for pairs of any gap and direction between pads.
    #[test]
    fn pairs_come_out_legal_and_equal(
        items in prop::collection::vec((any::<u8>(), 0i64..360, 0i64..360, -60i64..60, -60i64..60), 0..20),
        dir in 0u8..8,
        gap in 200i64..500,
        ahead in 0i64..800,
        more in 500i64..6_000,
        shape in 0usize..3,
        corner in 0usize..3,
    ) {
        let (ux, uy) = exact::unit(dir);
        let on = |u: i64, v: i64| (10_000 + ux * u - uy * v, 10_000 + uy * u + ux * v);
        let pitch = 200 + gap;
        let two = vec![
            line(1_001, 1, &[on(-5_000, 0), on(5_000, 0)]),
            line(1_002, 2, &[on(-5_000 + ahead, pitch), on(5_000, pitch)]),
        ];
        let others = random_board(&items);
        let mut lines = two.clone();
        lines.extend(others.line_ids().filter_map(|l| others.line(l)));
        let mut w = world(two, vec![], vec![]);
        let full = World::new(super::super::Parts {
            layers: 2,
            lines,
            vias: others.vias().to_vec(),
            solids: others.solids().to_vec(),
        });
        if oracle::violations(&full, &Flat).is_empty() {
            w = full;
        }
        let long = line_length(&w.line(id(1_001)).unwrap().path).0;
        let member = Member::Pair { signals: [signal(&[1_001]), signal(&[1_002])], skew: None };
        let target = Target::Length { to: Some(Nm(long + um(more))), tolerance: Nm(um(20)) };
        let style = Style { corner: corners()[corner], ..style(SHAPES[shape]) };
        let r = request(vec![member], target, style);
        let out = w.tune(&Flat, &r);
        // Alone on the board, 10 mm hold 3 mm more in every direction and shape but the flat one.
                if w.line_ids().count() == 2 && more < 3_000 && shape < 2 {
                    prop_assert!(out.met, "{:?}", out.signals);
                }
        verify(&w, &r, &out);
    }
}
