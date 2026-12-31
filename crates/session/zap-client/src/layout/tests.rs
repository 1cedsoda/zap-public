use zap_base::color::Rgba;
use zap_base::diag::{Arg, Report, Severity, Value};
use zap_base::num::{Angle, Nm, Point2};
use zap_protocol::op::{Area, Axis, LayoutStatement, Operation, Side};
use zap_protocol::query::{LayoutInfo, NodeInfo, QueryResult, RouteEnd, TrackInfo};
use zap_protocol::routing::{LayerChange, PreviewLine, RoutePreview, RouteStatus, RouteTool};
use zap_protocol::scene::{Pick, PickKind, PlacedObject};
use zap_protocol::{
    Answer, ClientMessage, Hello, Query, Reply, Request, RequestId, Revision, Role, SceneSnapshot,
    ServerMessage, Snapshot, Subscription, ViewKey,
};
use zap_scene::{Item, Layer, LayerId, LayerRole, PickId, Polygon, Polyline, Scene};

use super::*;
use crate::{Connection, ConnectionError, Event, Tool};

#[derive(Debug, Default)]
struct Recorder {
    sent: Vec<ClientMessage>,
}

impl Connection for Recorder {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError> {
        self.sent.push(message);
        Ok(())
    }
}

fn mm(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000))
}

fn pick(kind: PickKind, name: &str) -> Pick {
    Pick {
        kind,
        name: name.to_owned(),
    }
}

fn square(center: Point2) -> Item {
    let h = 500_000;
    let (x, y) = (center.x.0, center.y.0);
    Item::new(Polygon {
        holes: Vec::new(),
        outer: vec![
            Point2::new(Nm(x - h), Nm(y - h)),
            Point2::new(Nm(x + h), Nm(y - h)),
            Point2::new(Nm(x + h), Nm(y + h)),
            Point2::new(Nm(x - h), Nm(y + h)),
        ]
        .into(),
    })
}

/// `r1` at the origin with pad `r1.a`, `r2` at (10mm, 2mm) with pad `r2.b`, one ratsnest line.
fn board() -> SceneSnapshot {
    let mut scene = Scene::new(Rgba::WHITE);
    let mut copper = Layer::new("F.Cu", LayerRole::Copper, Rgba::BLACK, 1);
    copper.items.push(square(mm(0, 0)).with_pick(PickId(1)));
    copper.items.push(square(mm(10, 2)).with_pick(PickId(2)));
    // The pad of a via, and a pour.
    copper.items.push(square(mm(20, 20)).with_pick(PickId(3)));
    let mut pour = square(mm(30, 20)).with_pick(PickId(3));
    pour.style.color = Some(Rgba::BLACK.with_alpha(150));
    copper.items.push(pour);
    scene.layers.insert(LayerId(1), copper);
    let mut rats = Layer::new("Ratsnest", LayerRole::Custom("Ratsnest".into()), Rgba::BLACK, 2);
    rats.items.push(Item::new(Polyline {
        points: vec![mm(0, 0), mm(10, 2)],
        width: Nm(1),
        cap: zap_scene::Cap::Round,
        closed: false,
    }));
    scene.layers.insert(LayerId(2), rats);
    let object = |path: &str, at: Point2| PlacedObject {
        path: path.to_owned(),
        at,
        rotation: Angle::ZERO,
        automatic: false,
        bottom: false,
        locked: false,
        mirror: false,
        designator: None,
        assembly_designator: None,
        print_designator: None,
        place_as: None,
        aside: Point2::ORIGIN,
        open: false,
    };
    SceneSnapshot::new(
        ViewKey::Board,
        &scene,
        vec![
            (PickId(1), pick(PickKind::Pad, "r1.a")),
            (PickId(2), pick(PickKind::Pad, "r2.b")),
            (PickId(3), pick(PickKind::Net, "gnd")),
        ],
        vec![
            object("r1", mm(0, 0)),
            object("r2", mm(10, 2)),
            object("r3", mm(4, 7)),
        ],
    )
}

fn joined() -> Client<Recorder> {
    let mut client = Client::new(Recorder::default());
    client.hello(Hello::new("me", Role::Writer)).unwrap();
    client.subscribe(Subscription::all(vec![ViewKey::Board])).unwrap();
    client.receive(ServerMessage::Snapshot {
        id: RequestId(2),
        snapshot: Snapshot {
            revision: Revision(0),
            files: Some(Vec::new()),
            findings: Some(Vec::new()),
            scenes: vec![std::sync::Arc::new(board())],
            proposals: Vec::new(),
            checking: false,
        },
    });
    client
}

fn last(client: &Client<Recorder>) -> (RequestId, Request) {
    let m = client.connection().sent.last().unwrap();
    (m.id, m.request.clone())
}

fn last_ops(client: &Client<Recorder>) -> Vec<Operation> {
    match last(client).1 {
        Request::Apply(apply) => apply.ops,
        other => panic!("{other:?}"),
    }
}

fn answer(client: &mut Client<Recorder>, id: RequestId, result: QueryResult) {
    client.receive(ServerMessage::Answer {
        id,
        answer: Box::new(Answer {
            revision: Revision(0),
            current: true,
            result,
        }),
    });
}

/// A line on the board as the server answers it, with a via to the bottom on offer.
fn preview(points: &[(i64, i64)], ops: Vec<Operation>) -> QueryResult {
    let mut preview = RoutePreview::refused("");
    preview.error = None;
    preview.status = RouteStatus::Reached;
    preview.lines.push(PreviewLine {
        layer: "top".to_owned(),
        net: Some("vout".to_owned()),
        width_nm: 250_000,
        points: points
            .iter()
            .map(|(x, y)| (x * 1_000_000, y * 1_000_000))
            .collect(),
        was: Vec::new(),
    });
    preview.changes.push(LayerChange {
        to: "bottom".to_owned(),
        span: ("top".to_owned(), "bottom".to_owned()),
        kind: "through".to_owned(),
    });
    preview.ops = ops;
    QueryResult::RouteDrag(Box::new(preview))
}

fn place(x: i64, y: i64) -> RouteEnd {
    RouteEnd::Point {
        x_nm: x * 1_000_000,
        y_nm: y * 1_000_000,
    }
}

/// What a question about a drag asks: the starts, the pointer, the corners with their vias, and whether it ends.
fn asked(request: Request) -> (Vec<RouteEnd>, Option<RouteEnd>, Vec<Option<String>>, bool) {
    let Request::Query(Query::RouteDrag {
        from,
        to,
        legs,
        finish,
        ..
    }) = request
    else {
        panic!("{request:?}")
    };
    let legs = legs.unwrap_or_default().into_iter().map(|l| l.via_to).collect();
    (from.unwrap_or_default(), to, legs, finish == Some(true))
}

fn set_layout(statement: LayoutStatement) -> Operation {
    Operation::SetLayout {
        in_component: Some("Main".to_owned()),
        replace: None,
        statement,
    }
}

#[test]
fn a_track_is_routed_leg_by_leg_through_a_via() {
    let mut c = joined();
    c.set_tool(Tool::Route);
    assert_eq!(c.route_click(None, mm(3, 3)).unwrap(), None);
    assert!(c.layout.message.is_some());
    c.route_click(Some(&pick(PickKind::Pad, "r1.a")), mm(0, 0))
        .unwrap();
    // The pointer moves: one question about the whole line.
    c.route_hover(None, mm(5, 3)).unwrap().unwrap();
    let start = vec![RouteEnd::Pin {
        path: "r1.a".to_owned(),
    }];
    let (id, request) = last(&c);
    assert_eq!(
        asked(request),
        (start.clone(), Some(place(5, 3)), Vec::new(), false)
    );
    // While it is out the pointer goes on: only where it is then is asked about.
    assert_eq!(c.route_hover(None, mm(6, 3)).unwrap(), None);
    assert_eq!(c.route_hover(None, mm(7, 3)).unwrap(), None);
    answer(&mut c, id, preview(&[(0, 0), (3, 3), (5, 3)], Vec::new()));
    let (id, request) = last(&c);
    assert_eq!(asked(request).1, Some(place(7, 3)));
    answer(&mut c, id, preview(&[(0, 0), (3, 3), (7, 3)], Vec::new()));
    let drawn = c.scene(&ViewKey::Board).unwrap();
    assert!(drawn.layers.values().any(|l| l.name == "layout tools"));
    // `v` puts a via down at the pointer and goes on at the bottom; escape takes it back.
    c.switch_layer().unwrap().unwrap();
    assert_eq!(c.layout.layer, CopperSide::Bottom);
    let (id, request) = last(&c);
    assert_eq!(asked(request).2, [Some("bottom".to_owned())]);
    c.cancel();
    assert_eq!(c.layout.layer, CopperSide::Top);
    answer(&mut c, id, preview(&[(7, 3)], Vec::new()));
    let (id, _) = last(&c);
    answer(&mut c, id, preview(&[(0, 0), (3, 3), (7, 3)], Vec::new()));
    // The pad at the end finishes: the server's operations are one transaction, and the draft is gone.
    let pad = pick(PickKind::Pad, "r2.b");
    c.route_click(Some(&pad), mm(10, 2)).unwrap().unwrap();
    let (id, request) = last(&c);
    let end = RouteEnd::Pin {
        path: "r2.b".to_owned(),
    };
    assert_eq!(asked(request), (start, Some(end), Vec::new(), true));
    let ops = vec![Operation::SetFact {
        in_component: None,
        facet: Some("layout".to_owned()),
        statement: "let t = track([r1.a, r2.b])".to_owned(),
    }];
    answer(&mut c, id, preview(&[(0, 0), (10, 2)], ops.clone()));
    assert_eq!(last_ops(&c), ops);
    assert!(c.layout.routing.draft.is_none());
}

#[test]
fn enter_after_a_corner_ends_the_line_there() {
    let mut c = joined();
    c.set_tool(Tool::Route);
    c.route_click(Some(&pick(PickKind::Pad, "r1.a")), mm(0, 0))
        .unwrap();
    c.route_click(None, mm(5, 3)).unwrap().unwrap();
    let (id, request) = last(&c);
    let start = vec![RouteEnd::Pin {
        path: "r1.a".to_owned(),
    }];
    assert_eq!(asked(request).2, [None]);
    answer(&mut c, id, preview(&[(0, 0), (3, 3), (5, 3)], Vec::new()));
    c.route_finish().unwrap().unwrap();
    let (_, request) = last(&c);
    assert_eq!(asked(request), (start, Some(place(5, 3)), Vec::new(), true));
}

#[test]
fn the_whole_pad_of_a_via_is_copper_to_take_and_a_pour_is_not() {
    let c = joined();
    let near = |x: i64, y: i64, tolerance: i64| {
        let copper = c.copper_at(Point2::new(Nm(x), Nm(y)), Nm(tolerance));
        copper.map(|p| p.name)
    };
    let at = |x: i64, y: i64| near(x, y, 0);
    assert_eq!(at(20_400_000, 20_400_000), Some("gnd".to_owned()));
    assert_eq!(at(20_600_000, 20_400_000), None);
    // Beside it, as near as a track is taken.
    assert_eq!(near(20_600_000, 20_400_000, 200_000), Some("gnd".to_owned()));
    assert_eq!(at(30_000_000, 20_000_000), None);
}

#[test]
fn a_drag_ends_with_the_button_and_escape_drops_it() {
    let mut c = joined();
    c.set_tool(Tool::Drag);
    assert!(!c.route_grab(None, mm(3, 3)));
    let copper = pick(PickKind::Net, "vout");
    assert!(c.route_grab(Some(&copper), mm(3, 3)));
    c.route_hover(None, mm(3, 4)).unwrap().unwrap();
    let (first, _) = last(&c);
    // Let go before the answer: the end is asked for as soon as it is there.
    assert_eq!(c.route_finish().unwrap(), None);
    answer(&mut c, first, preview(&[(0, 0), (3, 4)], Vec::new()));
    let (id, request) = last(&c);
    assert_eq!(
        asked(request),
        (vec![place(3, 3)], Some(place(3, 4)), Vec::new(), true)
    );
    // Nothing would change: nothing is sent, and the drag is over.
    answer(&mut c, id, preview(&[], Vec::new()));
    assert_eq!(last(&c).0, id);
    assert_eq!(c.layout.message, Some(Notice::NothingToWrite));
    assert!(c.layout.routing.draft.is_none());

    assert!(c.route_grab(Some(&copper), mm(3, 3)));
    c.route_hover(None, mm(3, 5)).unwrap().unwrap();
    let (id, _) = last(&c);
    c.cancel();
    answer(&mut c, id, preview(&[(0, 0), (3, 5)], Vec::new()));
    assert!(c.layout.routing.draft.is_none());
    // The next one is asked again, though it is the same question.
    assert!(c.route_grab(Some(&copper), mm(3, 3)));
    assert!(c.route_hover(None, mm(3, 5)).unwrap().is_some());
}

#[test]
fn a_bundle_gathers_its_nets_and_the_settings_go_along() {
    let mut c = joined();
    c.set_tool(Tool::MultiRoute);
    c.route_click(Some(&pick(PickKind::Pad, "r1.a")), mm(0, 0))
        .unwrap();
    // One line is no bundle.
    c.route_click(None, mm(5, 5)).unwrap();
    assert_eq!(c.layout.message, Some(Notice::BundleStart));
    c.set_route(|s| s.width = Some(Nm(300_000))).unwrap();
    assert_eq!(c.layout.routing.settings.width, Some(Nm(300_000)));
    // A second click on the pad puts it back.
    c.route_click(Some(&pick(PickKind::Pad, "r1.a")), mm(0, 0))
        .unwrap();
    assert!(c.layout.routing.draft.is_none());
    assert_eq!(
        RouteTool::MultiRoute,
        routing::route_tool(Tool::MultiRoute).unwrap()
    );
}

#[test]
fn layers_have_the_names_of_the_source() {
    for side in [CopperSide::Top, CopperSide::Inner(2), CopperSide::Bottom] {
        assert_eq!(CopperSide::parse(&side.name()), Some(side));
    }
    assert_eq!(CopperSide::parse("middle"), None);
    assert!(CopperSide::Top < CopperSide::Inner(1) && CopperSide::Inner(9) < CopperSide::Bottom);
}

#[test]
fn placement_commands_write_constraints() {
    let mut c = joined();
    c.view.selection = ["r1", "r2", "r3"].iter().map(|s| (*s).to_owned()).collect();
    c.align_selection(Axis::Y).unwrap().unwrap();
    assert_eq!(
        last_ops(&c),
        vec![set_layout(LayoutStatement::Align {
            axis: Axis::Y,
            anchors: vec!["r1".into(), "r2".into(), "r3".into()],
        })]
    );
    c.distribute_selection(false).unwrap().unwrap();
    assert_eq!(
        last_ops(&c),
        vec![set_layout(LayoutStatement::Pattern {
            parts: vec!["r1".into(), "r3".into(), "r2".into()],
            column: false,
            pitch_nm: 5_000_000,
        })]
    );
    c.flip_selection().unwrap().unwrap();
    assert!(last_ops(&c).iter().all(|op| matches!(
        op,
        Operation::SetPlacement {
            side: Side::Bottom,
            ..
        }
    )));
    c.lock_selection().unwrap().unwrap();
    assert!(
        last_ops(&c)
            .iter()
            .all(|op| matches!(op, Operation::SetPlacement { locked: true, .. }))
    );
    c.view.selection = ["r1".to_owned()].into_iter().collect();
    assert_eq!(c.align_selection(Axis::X).unwrap(), None);
    // `near`: the part, then the pad of another part.
    c.set_tool(Tool::Near);
    c.near_click(Some(&pick(PickKind::Instance, "r3")), Some("r3"))
        .unwrap();
    c.near_click(Some(&pick(PickKind::Pad, "r1.a")), Some("r1"))
        .unwrap()
        .unwrap();
    assert_eq!(
        last_ops(&c),
        vec![set_layout(LayoutStatement::Near {
            part: "r3".into(),
            anchor: "r1.a".into(),
            within_nm: None,
        })]
    );
}

#[test]
fn zones_nodes_and_statement_lengths() {
    let mut c = joined();
    c.set_tool(Tool::Zone);
    c.layout.layer = CopperSide::Bottom;
    c.zone_press(mm(-2, -2));
    c.zone_drag(mm(12, 6));
    c.zone_finish("gnd").unwrap().unwrap();
    assert_eq!(
        last_ops(&c),
        vec![set_layout(LayoutStatement::Zone {
            net: "gnd".into(),
            side: Side::Bottom,
            area: Area::Rect {
                width_nm: 14_000_000,
                height_nm: 8_000_000,
                x_nm: 5_000_000,
                y_nm: 2_000_000,
            },
            clearance_nm: None,
        })]
    );
    // A polygon needs three corners.
    c.zone_press(mm(0, 0));
    c.zone_press(mm(5, 0));
    assert_eq!(c.zone_finish("gnd").unwrap(), None);
    c.zone_press(mm(5, 5));
    c.zone_finish("gnd").unwrap().unwrap();
    assert!(matches!(
        &last_ops(&c)[0],
        Operation::SetLayout { statement: LayoutStatement::Zone { area: Area::Polygon(p), .. }, .. } if p.len() == 3
    ));
    // The layout answer gives the tools the tracks: a node is grabbed and dragged.
    c.refresh_layout().unwrap().unwrap();
    let (id, _) = last(&c);
    let node = |name: &str, at: (i64, i64), pad: bool| NodeInfo {
        name: name.to_owned(),
        at: Some(at),
        pad,
        via: false,
    };
    answer(
        &mut c,
        id,
        QueryResult::Layout(Box::new(LayoutInfo {
            statements: Vec::new(),
            tracks: vec![TrackInfo {
                name: "t1".to_owned(),
                net: Some("vout".to_owned()),
                width_nm: None,
                nodes: vec![
                    node("r1.a", (0, 0), true),
                    node("n1", (3_000_000, 3_000_000), false),
                    node("r2.b", (10_000_000, 2_000_000), true),
                ],
                complete: true,
            }],
            layers: vec!["top".to_owned(), "bottom".to_owned()],
            conflicts: Vec::new(),
        })),
    );
    assert_eq!(c.node_at(mm(0, 0), Nm(100_000)), None);
    let (track, node_name, _) = c
        .node_at(Point2::new(Nm(3_050_000), Nm(3_000_000)), Nm(100_000))
        .unwrap();
    assert!(c.begin_node_drag(&track, &node_name));
    c.node_drag_to(Point2::new(Nm(4_001_000), Nm(2_999_000)));
    let (_, judged) = asked_rules(&mut c);
    c.end_node_drag().unwrap().unwrap();
    assert_eq!(last_ops(&c), judged);
    assert_eq!(
        last_ops(&c),
        vec![Operation::SetTrackNode {
            in_component: Some("Main".to_owned()),
            track: "t1".to_owned(),
            node: "n1".to_owned(),
            x_nm: 4_000_000,
            y_nm: 3_000_000,
        }]
    );
    c.remove_tracks_of("vout").unwrap().unwrap();
    assert_eq!(
        last_ops(&c),
        vec![Operation::RemoveTrack {
            in_component: Some("Main".to_owned()),
            track: "t1".to_owned(),
        }]
    );
    c.set_statement_length("dist(r1, r2, max: 12mm)", 8_000_000)
        .unwrap()
        .unwrap();
    assert_eq!(
        last_ops(&c),
        vec![Operation::SetLayout {
            in_component: Some("Main".to_owned()),
            replace: Some("dist(r1, r2, max: 12mm)".to_owned()),
            statement: LayoutStatement::Text("dist(r1, r2, max: 8mm)".to_owned()),
        }]
    );
    c.route_net_auto(Some("vout"), Some(200_000), None).unwrap();
    assert_eq!(
        last_ops(&c),
        vec![set_layout(LayoutStatement::Route {
            net: Some("vout".into()),
            width_nm: Some(200_000),
            clearance_nm: None,
        })]
    );
}

/// A finding of a rule at `(x, y)` in millimeters.
fn finding(code: &str, at: Option<(f64, f64)>) -> Report {
    let mut report = Report {
        severity: Severity::Error,
        code: code.to_owned(),
        message: "too close".to_owned(),
        location: None,
        labels: Vec::new(),
        hints: Vec::new(),
        fixes: Vec::new(),
        path: None,
        trace: Vec::new(),
        args: Vec::new(),
    };
    if let Some((x, y)) = at {
        for (name, value) in [("x", x), ("y", y), ("width", 1.0), ("height", 0.5)] {
            report.args.push(Arg::new(name, Value::Number(value.to_string())));
        }
    }
    report
}

fn judge(c: &mut Client<Recorder>, id: RequestId, findings: Vec<Report>) {
    let reply = Reply::Done {
        revision: Revision(0),
        findings,
        written: Vec::new(),
        notes: Vec::new(),
    };
    let events = c.receive(ServerMessage::Reply { id, reply });
    assert_eq!(events, [Event::Judged]);
}

/// Asks what the edit in hand would break and returns the operations asked about.
fn asked_rules(c: &mut Client<Recorder>) -> (RequestId, Vec<Operation>) {
    let id = c.ask_rules().unwrap().expect("a question");
    let Request::Apply(apply) = last(c).1 else {
        panic!("no operations")
    };
    assert!(apply.dry_run);
    (id, apply.ops)
}

#[test]
fn a_dragged_part_is_judged_one_question_at_a_time() {
    let mut c = joined();
    assert!(c.begin_drag(&ViewKey::Board, "r1"));
    assert_eq!(c.ask_rules().unwrap(), None, "it did not move yet");
    c.drag_to(Nm(8_000_000), Nm(0));
    let (first, _) = asked_rules(&mut c);
    c.drag_to(Nm(9_000_000), Nm(0));
    assert_eq!(c.ask_rules().unwrap(), None, "one is out");
    judge(&mut c, first, vec![finding("drc.clearance", Some((8.0, 0.0)))]);
    assert_eq!(c.broken(), None, "that was of another place");
    let (second, ops) = asked_rules(&mut c);
    let found = vec![
        finding("drc.clearance", Some((9.0, 0.5))),
        finding("erc.short", None),
    ];
    judge(&mut c, second, found);
    assert_eq!(c.ask_rules().unwrap(), None, "it is known");
    let broken = c.broken().unwrap();
    assert_eq!(broken.markers.len(), 1);
    assert_eq!(broken.markers[0].min, (9_000_000, 500_000));
    assert_eq!(broken.markers[0].max, (10_000_000, 1_000_000));
    assert_eq!(broken.refused.as_deref(), Some("too close"));
    // What is sent in the end is what was judged.
    c.end_drag().unwrap().unwrap();
    assert_eq!(last_ops(&c), ops);
    assert_eq!(c.broken(), None);
}

#[test]
fn a_refused_edit_says_why() {
    let mut c = joined();
    assert!(c.begin_drag(&ViewKey::Board, "r1"));
    c.drag_to(Nm(8_000_000), Nm(0));
    let (id, _) = asked_rules(&mut c);
    let reply = Reply::Failed {
        code: "op.locked".to_owned(),
        message: "the part is locked".to_owned(),
        findings: Vec::new(),
    };
    c.receive(ServerMessage::Reply { id, reply });
    let broken = c.broken().unwrap();
    assert_eq!(broken.refused.as_deref(), Some("the part is locked"));
}

#[test]
fn zones_and_near_are_judged_as_they_would_be_written() {
    let mut c = joined();
    c.set_tool(Tool::Zone);
    c.zone_press(mm(-2, -2));
    c.zone_drag(mm(12, 6));
    assert_eq!(c.ask_rules().unwrap(), None, "no net to pour");
    c.set_tool(Tool::Near);
    c.near_click(Some(&pick(PickKind::Instance, "r3")), Some("r3"))
        .unwrap();
    assert_eq!(c.ask_rules().unwrap(), None);
    c.near_hover(Some(&pick(PickKind::Pad, "r3.a")), Some("r3"));
    assert_eq!(c.ask_rules().unwrap(), None, "not to itself");
    c.near_hover(Some(&pick(PickKind::Pad, "r1.a")), Some("r1"));
    let (_, ops) = asked_rules(&mut c);
    c.near_click(Some(&pick(PickKind::Pad, "r1.a")), Some("r1"))
        .unwrap()
        .unwrap();
    assert_eq!(last_ops(&c), ops);
}

#[test]
fn helpers() {
    assert_eq!(unrouted(&board()), 1);
    assert_eq!(pad_center(&board(), "r2.b"), Some(mm(10, 2)));
    assert_eq!(mm_text(2_540_000), " 2.54mm");
    assert_eq!(mm_text(3_000_000), " 3mm");
}
