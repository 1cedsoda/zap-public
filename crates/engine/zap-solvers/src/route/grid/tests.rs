use zap_base::num::{Nm, Point2};

use crate::route::{
    Edge, GridRouter, Obstacle, Problem, Request, Route, Router, Shape, Unrouted, ViaArea, ViaChoice, ViaRule,
};

fn mm(x: f64) -> Nm {
    Nm(zap_base::num::round::round_f64_to_i64(x * 1e6).unwrap_or(0))
}

fn pt(x: f64, y: f64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point2> {
    vec![pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)]
}

fn square(w: f64) -> Vec<Point2> {
    rect(0.0, 0.0, w, w)
}

fn request(from: Point2, to: Point2, net: &str) -> Request {
    Request::on_layer(from, to, 0, mm(0.25), mm(0.2), vec![net.to_owned()])
}

const VIA_DIAMETER: Nm = Nm(600_000);

fn via_rule() -> ViaRule {
    ViaRule {
        choices: vec![ViaChoice {
            from: 0,
            to: 1,
            drill: Nm(300_000),
            diameter: VIA_DIAMETER,
            micro: false,
        }],
        elsewhere: Vec::new(),
        cost: 80,
        spacing: Nm(800_000),
    }
}

fn two_layer(mut r: Request) -> Request {
    r.layers = vec![0, 1];
    r.via = Some(via_rule());
    r
}

fn wall(x0: f64, y0: f64, x1: f64, y1: f64) -> Obstacle {
    Obstacle {
        layer: 0,
        net: None,
        shape: Shape::Polygon(rect(x0, y0, x1, y1)),
        pad: false,
        vias_only: false,
        clearance: Nm::ZERO,
    }
}

/// The clearance oracle: the exact distance (in floating point) between two pieces of copper.
fn seg_seg(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> f64 {
    fn point_seg(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx * dx + dy * dy;
        let t = if len > 0.0 {
            (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
    }
    let cross =
        |o: (f64, f64), p: (f64, f64), q: (f64, f64)| (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0);
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) {
        return 0.0;
    }
    point_seg(a, c, d)
        .min(point_seg(b, c, d))
        .min(point_seg(c, a, b))
        .min(point_seg(d, a, b))
}

fn f(p: Point2) -> (f64, f64) {
    (p.x.0 as f64, p.y.0 as f64)
}

/// `(layer, a, b, half width)`.
type Capsule = (usize, (f64, f64), (f64, f64), f64);

/// Copper of a route as capsules, vias as degenerate ones on both layers.
fn capsules(route: &Route, width: Nm, via: Nm) -> Vec<Capsule> {
    let mut out = Vec::new();
    for piece in &route.pieces {
        for (k, w) in piece.points.windows(2).enumerate() {
            let w_k = piece.widths.get(k).copied().unwrap_or(width);
            out.push((piece.layer, f(w[0]), f(w[1]), w_k.0 as f64 / 2.0));
        }
    }
    for v in &route.vias {
        for l in [v.from, v.to] {
            out.push((l, f(v.at), f(v.at), via.0 as f64 / 2.0));
        }
    }
    out
}

fn obstacle_capsules(o: &Obstacle) -> Vec<Capsule> {
    match &o.shape {
        Shape::Segment { a, b, half_width } => vec![(o.layer, f(*a), f(*b), half_width.0 as f64)],
        Shape::Polygon(ring) => (0..ring.len())
            .map(|i| (o.layer, f(ring[i]), f(ring[(i + 1) % ring.len()]), 0.0))
            .collect(),
    }
}

/// Asserts that every route keeps its clearance to every obstacle of another net and to the routes of
/// the other requests' nets (both with the larger of the two clearances it states).
fn assert_clear(obstacles: &[Obstacle], requests: &[Request], routes: &[Result<Route, Unrouted>]) {
    let copper: Vec<_> = requests
        .iter()
        .zip(routes)
        .filter_map(|(r, route)| {
            route
                .as_ref()
                .ok()
                .map(|route| (r, capsules(route, r.width, VIA_DIAMETER)))
        })
        .collect();
    for (i, (r, caps)) in copper.iter().enumerate() {
        let gap = r.clearance.0 as f64 - 1.0;
        for o in obstacles {
            if o.net.as_ref().is_some_and(|n| r.nets.contains(n)) {
                continue;
            }
            for (l, a, b, hw) in caps {
                for (ol, c, d, ohw) in obstacle_capsules(o) {
                    if *l == ol {
                        let dist = seg_seg(*a, *b, c, d) - hw - ohw;
                        assert!(dist >= gap, "route {i} is {dist} from an obstacle on layer {l}");
                    }
                }
            }
        }
        for (j, (s, other)) in copper.iter().enumerate() {
            if i == j || s.nets.iter().any(|n| r.nets.contains(n)) {
                continue;
            }
            for (l, a, b, hw) in caps {
                for (ol, c, d, ohw) in other {
                    if l == ol {
                        let dist = seg_seg(*a, *b, *c, *d) - hw - ohw;
                        assert!(dist >= gap, "routes {i} and {j} are {dist} apart on layer {l}");
                    }
                }
            }
        }
    }
}

fn pad(x: f64, y: f64, net: &str) -> Obstacle {
    Obstacle {
        layer: 0,
        net: Some(net.to_owned()),
        shape: Shape::Polygon(rect(x - 0.125, y - 0.4, x + 0.125, y + 0.4)),
        pad: true,
        vias_only: false,
        clearance: Nm::ZERO,
    }
}

#[test]
fn a_wide_link_necks_down_only_near_the_pad_it_cannot_leave() {
    // Fine-pitch pads 0.5 mm apart: a 0.5 mm track with 0.15 mm clearance cannot sit next to pad `b`.
    let outline = rect(0.0, 0.0, 20.0, 10.0);
    let obstacles = vec![pad(4.5, 5.0, "a"), pad(5.0, 5.0, "b"), pad(5.5, 5.0, "c")];
    let mut r = Request::on_layer(
        pt(5.0, 5.0),
        pt(15.0, 5.0),
        0,
        mm(0.5),
        mm(0.15),
        vec!["b".to_owned()],
    );
    r.neck = Some(mm(0.2));
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let routes = GridRouter::default().route_all(&problem, std::slice::from_ref(&r));
    let route = routes[0].as_ref().expect("routed");
    assert_eq!(route.width, mm(0.5));
    let piece = &route.pieces[0];
    assert_eq!(piece.widths.len(), piece.points.len() - 1);
    let start = f(pt(5.0, 5.0));
    let mut necked = 0.0;
    let mut wide = 0.0;
    for (k, w) in piece.points.windows(2).enumerate() {
        let (a, b) = (f(w[0]), f(w[1]));
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let far = (a.0 - start.0).abs().max((a.1 - start.1).abs());
        if piece.widths[k] == mm(0.2) {
            necked += len;
            assert!(far <= 1.2e6, "a necked segment starts {far} nm from the pad");
        } else {
            assert_eq!(piece.widths[k], mm(0.5));
            wide += len;
        }
    }
    assert!(necked > 0.0 && necked < 2.0e6, "necked length {necked}");
    assert!(wide > 8.0e6, "wide length {wide}");
    assert_clear(&obstacles, std::slice::from_ref(&r), &routes);
    // The runs of one width: narrow, then wide.
    let runs = piece.runs(route.width);
    assert_eq!(
        runs.iter().map(|r| r.0).collect::<Vec<_>>(),
        vec![mm(0.2), mm(0.5)]
    );
}

#[test]
fn straight_without_obstacles() {
    let outline = square(10.0);
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &[],
    };
    let route = GridRouter::default()
        .route(&problem, &request(pt(1.0, 5.0), pt(9.0, 5.0), "a"))
        .expect("route");
    assert_eq!(route.points(), vec![pt(1.0, 5.0), pt(9.0, 5.0)]);
    assert!(route.vias.is_empty());
}

/// A track wider than the pad it ends on, beside one that asks for less clearance: the larger of the two holds, and
/// the pad does not hide what is too close to the track on it.
#[test]
fn a_wide_track_keeps_its_clearance_on_its_own_pad() {
    let outline = rect(0.0, 0.0, 40.0, 30.0);
    let end = Obstacle {
        shape: Shape::Polygon(rect(18.5, 14.0, 21.5, 16.0)),
        ..pad(20.0, 15.0, "surge")
    };
    let wide = |from, to, clearance: f64, net: &str| {
        Request::on_layer(from, to, 0, mm(3.0), mm(clearance), vec![net.to_owned()])
    };
    let requests = [
        wide(pt(5.0, 15.0), pt(20.0, 15.0), 2.3, "surge"),
        wide(pt(22.0, 27.0), pt(22.0, 3.0), 0.9, "line"),
    ];
    let problem = Problem {
        edge: Edge::new(&outline),
        obstacles: std::slice::from_ref(&end),
        distances: None,
    };
    let routes = GridRouter::default().route_all(&problem, &requests);
    assert!(routes.iter().all(Result::is_ok), "{routes:?}");
    assert_clear(&[], &requests, &routes);
}

#[test]
fn walks_around_other_nets_with_clearance_octilinear_and_deterministic() {
    let outline = square(10.0);
    let obstacles = [Obstacle {
        layer: 0,
        net: Some("b".to_owned()),
        shape: Shape::Segment {
            a: pt(5.0, 0.0),
            b: pt(5.0, 8.0),
            half_width: mm(0.2),
        },
        pad: false,
        vias_only: false,
        clearance: Nm::ZERO,
    }];
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let req = request(pt(2.0, 2.0), pt(8.0, 2.0), "a");
    let router = GridRouter::default();
    let route = router.route(&problem, &req).expect("route");
    let points = route.points();
    assert!(points.len() > 2, "{points:?}");
    assert_clear(&obstacles, std::slice::from_ref(&req), &[Ok(route.clone())]);
    for pair in points.windows(2) {
        let (dx, dy) = (pair[1].x.0 - pair[0].x.0, pair[1].y.0 - pair[0].y.0);
        assert!(dx == 0 || dy == 0 || dx.abs() == dy.abs(), "{pair:?}");
    }
    // Pulled taut: up to the wall's end and down again, not wandering (the shortest octilinear way is
    // about 6 + 2 * 6.5 mm).
    assert!(route.length() < 1.15 * 19e6, "{}", route.length());
    assert_eq!(router.route(&problem, &req), Ok(route));
}

#[test]
fn same_net_copper_is_no_obstacle() {
    let outline = square(10.0);
    let mut w = wall(4.8, 0.0, 5.2, 8.0);
    w.net = Some("a".to_owned());
    let obstacles = [w];
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let route = GridRouter::default()
        .route(&problem, &request(pt(2.0, 2.0), pt(8.0, 2.0), "a"))
        .expect("route");
    assert_eq!(route.points().len(), 2);
}

#[test]
fn a_track_wider_than_its_via_keeps_clear_where_it_lands() {
    let outline = square(12.0);
    let mut req = two_layer(request(pt(2.0, 6.0), pt(10.0, 6.0), "a"));
    req.width = mm(1.6);
    // Behind the wall on the first layer the via fits from x = 6, the track only from x = 6.5; the wall on the second
    // one ends the track there at `until` less 1 mm.
    let route = |until: f64| {
        let obstacles = [
            wall(4.5, -1.0, 5.5, 13.0),
            Obstacle {
                layer: 1,
                ..wall(until, -1.0, 11.0, 13.0)
            },
        ];
        let problem = Problem {
            distances: None,
            edge: Edge::new(&outline),
            obstacles: &obstacles,
        };
        let route = GridRouter::default().route(&problem, &req);
        assert_clear(
            &obstacles,
            std::slice::from_ref(&req),
            std::slice::from_ref(&route),
        );
        route
    };
    assert_eq!(route(7.2), Err(Unrouted::NoPath));
    assert_eq!(route(8.0).expect("route").vias.len(), 2);
}

#[test]
fn a_wall_on_one_layer_is_crossed_with_two_vias() {
    let outline = square(10.0);
    let obstacles = [wall(4.5, -1.0, 5.5, 11.0)];
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let req = request(pt(2.0, 2.0), pt(8.0, 2.0), "a");
    assert_eq!(GridRouter::default().route(&problem, &req), Err(Unrouted::NoPath));
    let req = two_layer(req);
    let route = GridRouter::default().route(&problem, &req).expect("route");
    assert_eq!(route.vias.len(), 2, "{route:?}");
    assert_eq!(
        route.pieces.iter().map(|p| p.layer).collect::<Vec<_>>(),
        vec![0, 1, 0]
    );
    assert!(route.vias.iter().all(|v| v.at.x < mm(4.5) || v.at.x > mm(5.5)));
    assert_clear(&obstacles, std::slice::from_ref(&req), &[Ok(route.clone())]);
    // Ends on different layers need one via; without obstacles none is put down otherwise.
    let mut req = two_layer(request(pt(2.0, 2.0), pt(8.0, 2.0), "a"));
    req.to_layers = vec![1];
    let free = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &[],
    };
    let route = GridRouter::default().route(&free, &req).expect("route");
    assert_eq!(route.vias.len(), 1);
    let req = two_layer(request(pt(2.0, 2.0), pt(8.0, 2.0), "a"));
    assert!(
        GridRouter::default()
            .route(&free, &req)
            .expect("route")
            .vias
            .is_empty()
    );
}

#[test]
fn no_via_on_a_pad_of_its_own_net() {
    let outline = square(10.0);
    // The start pad is large: a via may not sit on it, so the route leaves it before it changes layer.
    let obstacles = [
        Obstacle {
            layer: 0,
            net: Some("a".to_owned()),
            shape: Shape::Polygon(rect(1.0, 1.0, 3.0, 3.0)),
            pad: true,
            vias_only: false,
            clearance: Nm::ZERO,
        },
        wall(4.5, -1.0, 5.5, 11.0),
    ];
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let req = two_layer(request(pt(2.0, 2.0), pt(8.0, 2.0), "a"));
    let route = GridRouter::default().route(&problem, &req).expect("route");
    for v in &route.vias {
        assert!(v.at.x > mm(3.3) || v.at.y > mm(3.3), "{v:?}");
    }
}

#[test]
fn ends_outside_and_grids_too_large_are_reported() {
    let outline = square(10.0);
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &[],
    };
    assert_eq!(
        GridRouter::default().route(&problem, &request(pt(-1.0, 2.0), pt(8.0, 2.0), "a")),
        Err(Unrouted::OutsideOutline)
    );
    let router = GridRouter {
        max_cells: 100,
        ..GridRouter::default()
    };
    assert!(matches!(
        router.route(&problem, &request(pt(1.0, 2.0), pt(8.0, 2.0), "a")),
        Err(Unrouted::TooLarge { .. })
    ));
}

/// A closed corridor (walls around x = 10 from y = 3 to y = 17) with doors in its sides at y = 10: `b`
/// runs inside it, `a` across the board through the doors or around the corridor.
fn corridor() -> (Vec<Point2>, Vec<Obstacle>, Request, Request) {
    let outline = rect(0.0, 0.0, 20.0, 20.0);
    let obstacles = vec![
        wall(9.0, 3.0, 9.3, 9.5),
        wall(9.0, 10.5, 9.3, 17.0),
        wall(10.7, 3.0, 11.0, 9.5),
        wall(10.7, 10.5, 11.0, 17.0),
        wall(9.0, 2.7, 11.0, 3.0),
        wall(9.0, 17.0, 11.0, 17.3),
    ];
    let mut a = request(pt(2.0, 10.0), pt(18.0, 10.0), "a");
    a.priority = 1;
    let b = request(pt(10.0, 4.0), pt(10.0, 16.0), "b");
    (outline, obstacles, a, b)
}

#[test]
fn rip_up_and_reroute_frees_a_blocked_connection() {
    let (outline, obstacles, a, b) = corridor();
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let router = GridRouter::default();
    // One after the other, `a` takes the doors and `b` has no way left.
    let first = router.route(&problem, &a).expect("a alone");
    let mut walls = obstacles.clone();
    for piece in &first.pieces {
        for w in piece.points.windows(2) {
            walls.push(Obstacle {
                layer: piece.layer,
                net: Some("a".to_owned()),
                shape: Shape::Segment {
                    a: w[0],
                    b: w[1],
                    half_width: Nm(a.width.0 / 2),
                },
                pad: false,
                vias_only: false,
                clearance: Nm::ZERO,
            });
        }
    }
    let blocked = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &walls,
    };
    assert_eq!(router.route(&blocked, &b), Err(Unrouted::NoPath));
    // Together, `a` gives way and goes around the corridor.
    let requests = [a.clone(), b.clone()];
    let routes = router.route_all(&problem, &requests);
    assert!(routes.iter().all(Result::is_ok), "{routes:?}");
    assert_clear(&obstacles, &requests, &routes);
    let b_route = routes[1].as_ref().expect("b");
    assert_eq!(b_route.points(), vec![b.from, b.to]);
}

#[test]
fn the_result_does_not_depend_on_the_order_of_the_requests() {
    let (outline, mut obstacles, a, b) = corridor();
    obstacles.push(wall(4.0, 12.0, 6.0, 14.0));
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let requests = vec![
        a,
        b,
        two_layer(request(pt(1.0, 1.0), pt(19.0, 19.0), "c")),
        request(pt(1.0, 19.0), pt(19.0, 1.0), "d"),
        request(pt(3.0, 13.0), pt(7.0, 13.0), "e"),
        request(pt(1.0, 5.0), pt(8.0, 5.0), "d"),
    ];
    let router = GridRouter::default();
    let forward = router.route_all(&problem, &requests);
    assert!(forward.iter().all(Result::is_ok), "{forward:?}");
    assert_clear(&obstacles, &requests, &forward);
    for perm in [[5, 4, 3, 2, 1, 0], [3, 0, 5, 1, 4, 2], [2, 5, 0, 4, 1, 3]] {
        let shuffled: Vec<Request> = perm.iter().map(|k| requests[*k].clone()).collect();
        let routes = router.route_all(&problem, &shuffled);
        let mut back = forward.clone();
        for (i, k) in perm.iter().enumerate() {
            back[*k] = routes[i].clone();
        }
        assert_eq!(forward, back, "{perm:?}");
    }
    // And again the same: deterministic.
    assert_eq!(router.route_all(&problem, &requests), forward);
}

/// A board of `n` crossing connections between two rows of pads, every one of a different net: the
/// clearance oracle checks all of them, and the whole batch stays fast.
fn fanout(n: usize) -> (Vec<Point2>, Vec<Obstacle>, Vec<Request>) {
    let outline = rect(0.0, 0.0, 60.0, 40.0);
    let mut obstacles = Vec::new();
    let mut requests = Vec::new();
    for k in 0..n {
        let x = 5.0 + 50.0 * k as f64 / n as f64;
        let y_top = 35.0;
        let x_bottom = 55.0 - 50.0 * ((k * 7) % n) as f64 / n as f64;
        let net = format!("n{k}");
        for (px, py) in [(x, y_top), (x_bottom, 5.0)] {
            obstacles.push(Obstacle {
                layer: 0,
                net: Some(net.clone()),
                shape: Shape::Polygon(rect(px - 0.2, py - 0.4, px + 0.2, py + 0.4)),
                pad: true,
                vias_only: false,
                clearance: Nm::ZERO,
            });
        }
        let mut r = two_layer(request(pt(x, y_top), pt(x_bottom, 5.0), &net));
        r.width = mm(0.2);
        r.clearance = mm(0.15);
        requests.push(r);
    }
    // Some blocks in the middle.
    for k in 0..6 {
        let x = 8.0 + 8.0 * k as f64;
        obstacles.push(wall(x, 18.0, x + 3.0, 22.0));
    }
    (outline, obstacles, requests)
}

#[test]
fn crossing_connections_keep_their_clearance_on_two_layers_in_time() {
    let (outline, obstacles, requests) = fanout(24);
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let started = std::time::Instant::now();
    let routes = GridRouter::default().route_all(&problem, &requests);
    let took = started.elapsed();
    assert!(routes.iter().all(Result::is_ok), "{routes:?}");
    assert_clear(&obstacles, &requests, &routes);
    assert!(routes.iter().flatten().any(|r| !r.vias.is_empty()));
    // Generous for unoptimized test builds.
    assert!(took.as_secs() < 60, "{took:?}");
}

#[test]
fn a_memo_gives_the_same_routes_and_answers_repeated_searches() {
    let (outline, mut obstacles, requests) = fanout(16);
    let router = GridRouter::default();
    let mut memo = crate::route::Memo::default();
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let cold = router.route_all(&problem, &requests);
    assert_eq!(router.route_all_memo(&problem, &requests, &mut memo), cold);
    memo.sweep();
    let misses = memo.misses;
    assert_eq!(router.route_all_memo(&problem, &requests, &mut memo), cold);
    assert_eq!(
        memo.misses, misses,
        "an unchanged batch is answered from the memo"
    );
    assert!(memo.hits > 0);
    memo.sweep();
    // Move one block: the searches whose window saw it run again, the result equals a cold batch.
    for k in [2, 5] {
        let moved = obstacles.len() - 6 + k;
        obstacles[moved] = wall(9.0 + 8.0 * k as f64, 17.0, 12.0 + 8.0 * k as f64, 21.0);
        let problem = Problem {
            distances: None,
            edge: Edge::new(&outline),
            obstacles: &obstacles,
        };
        let cold = router.route_all(&problem, &requests);
        let before = (memo.hits, memo.misses);
        assert_eq!(router.route_all_memo(&problem, &requests, &mut memo), cold, "{k}");
        assert!(memo.hits > before.0 && memo.misses > before.1, "{k}");
        memo.sweep();
    }
    // Another request set on the same memo.
    let fewer = &requests[..9];
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    assert_eq!(
        router.route_all_memo(&problem, fewer, &mut memo),
        router.route_all(&problem, fewer)
    );
}

/// The least distance of the route's copper to a segment.
fn gap_to(route: &Route, a: Point2, b: Point2) -> f64 {
    let pieces = route.pieces.iter().flat_map(|p| p.points.windows(2));
    let gaps = pieces.map(|w| seg_seg(f(w[0]), f(w[1]), f(a), f(b)));
    gaps.fold(f64::INFINITY, f64::min) - route.width.0 as f64 / 2.0
}

#[test]
fn a_route_keeps_the_gap_of_the_fab_to_the_edge_and_to_cutouts() {
    let outline = square(20.0);
    let cutouts = [rect(8.0, 4.0, 12.0, 20.0)];
    // The wall leaves a way of 4 mm between itself and the lower edge, under the cutout.
    let request = request(pt(3.0, 10.0), pt(17.0, 10.0), "a");
    let route = |clearance: Nm, of_net: Nm| {
        let request = Request {
            clearance: of_net,
            ..request.clone()
        };
        let edge = Edge {
            outline: &outline,
            cutouts: &cutouts,
            clearance,
        };
        let problem = Problem {
            distances: None,
            edge,
            obstacles: &[],
        };
        GridRouter::default()
            .route(&problem, &request)
            .expect("a way under the cutout")
    };
    for (stated, kept) in [(mm(0.2), 0.2e6), (mm(0.8), 0.8e6)] {
        let route = route(stated, mm(0.2));
        let sides = Edge {
            outline: &outline,
            cutouts: &cutouts,
            clearance: stated,
        };
        let gap = sides.sides().map(|(a, b)| gap_to(&route, a, b));
        let gap = gap.fold(f64::INFINITY, f64::min);
        assert!(gap >= kept && gap < kept + 0.2e6, "{stated:?}: {gap}");
    }
    // What a net keeps to other nets says nothing about an edge: the way under the cutout is 4 mm wide.
    assert_eq!(route(mm(0.2), mm(2.3)), route(mm(0.2), mm(0.2)));
}

#[test]
fn a_route_takes_the_vias_of_the_area_it_is_in() {
    let outline = square(20.0);
    let choice = |from, to| ViaChoice {
        from,
        to,
        drill: Nm(200_000),
        diameter: Nm(400_000),
        micro: false,
    };
    // Four layers on the left; on the right only the inner two, where a via through all of them cannot be.
    let right = rect(10.0, 0.0, 20.0, 20.0);
    let absent = [0, 3].map(|layer| Obstacle {
        layer,
        ..wall(10.0, 0.0, 20.0, 20.0)
    });
    let mut request = request(pt(12.0, 10.0), pt(18.0, 10.0), "a");
    request.from_layers = vec![1];
    request.to_layers = vec![2];
    request.layers = vec![0, 1, 2, 3];
    let mut rule = ViaRule {
        choices: vec![choice(0, 3)],
        ..via_rule()
    };
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &absent,
    };
    let routed = |rule: &ViaRule| {
        let mut request = request.clone();
        request.via = Some(rule.clone());
        GridRouter::default().route(&problem, &request)
    };
    let around = routed(&rule);
    assert!(around.is_err() || around.is_ok_and(|r| r.vias.iter().all(|v| v.at.x < mm(10.0))));
    rule.elsewhere = vec![ViaArea {
        pieces: vec![right].into(),
        choices: vec![choice(1, 2)],
    }];
    let route = routed(&rule).expect("a via of the right half");
    let [via] = route.vias[..] else {
        panic!("{:?}", route.vias)
    };
    assert!(via.at.x > mm(10.0));
    assert_eq!(rule.between(via.at, via.from, via.to), Some(&choice(1, 2)));
    assert_eq!(rule.between(pt(2.0, 2.0), 1, 2), Some(&choice(0, 3)));
}

#[test]
fn a_route_keeps_the_clearance_that_other_copper_asks_for() {
    let outline = square(20.0);
    let request = request(pt(3.0, 10.0), pt(17.0, 10.0), "a");
    let (low, high) = (pt(10.0, 8.0), pt(10.0, 12.0));
    for (asked, kept) in [(mm(0.0), 0.2e6), (mm(1.0), 1.0e6)] {
        let post = Obstacle {
            shape: Shape::Segment {
                a: low,
                b: high,
                half_width: Nm::ZERO,
            },
            clearance: asked,
            ..wall(0.0, 0.0, 1.0, 1.0)
        };
        let problem = Problem {
            distances: None,
            edge: Edge::new(&outline),
            obstacles: &[post],
        };
        let route = GridRouter::default()
            .route(&problem, &request)
            .expect("a way round the post");
        let gap = gap_to(&route, low, high);
        assert!(gap >= kept && gap < kept + 0.2e6, "{asked:?}: {gap}");
    }
}
