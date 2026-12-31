use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::scene::{Pick, PickKind, PlacedObject, diff};
use zap_protocol::{
    Cause, Change, ClientMessage, Delta, FileDelta, FileState, Hello, Participant, Presence, Reply, Request,
    RequestId, Revision, Role, SceneSnapshot, ServerMessage, SessionInfo, Snapshot, Subscription, TextRange,
    ViewKey,
};
use zap_scene::{Circle, Item, Layer, LayerId, LayerRole, PickId, Scene, Shape};

use super::*;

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

fn board(at: i64) -> SceneSnapshot {
    let mut scene = Scene::new(Rgba::WHITE);
    let mut layer = Layer::new("F.Fab", LayerRole::Fab, Rgba::BLACK, 1);
    layer.items.push(
        Item::new(Circle {
            center: Point2 { x: Nm(at), y: Nm(0) },
            radius: Nm(1_000),
        })
        .with_pick(PickId(1)),
    );
    layer.items.push(
        Item::new(Circle {
            center: Point2 {
                x: Nm(50_000),
                y: Nm(0),
            },
            radius: Nm(1_000),
        })
        .with_pick(PickId(2)),
    );
    scene.layers.insert(LayerId(1), layer);
    SceneSnapshot::new(
        ViewKey::Board,
        &scene,
        vec![
            (
                PickId(1),
                Pick {
                    kind: PickKind::Instance,
                    name: "r1".to_owned(),
                },
            ),
            (
                PickId(2),
                Pick {
                    kind: PickKind::Instance,
                    name: "r10".to_owned(),
                },
            ),
        ],
        vec![PlacedObject {
            path: "r1".to_owned(),
            at: Point2 { x: Nm(at), y: Nm(0) },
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
        }],
    )
}

fn info() -> Box<SessionInfo> {
    let you = Participant {
        name: "me".to_owned(),
        role: Role::Writer,
        kind: zap_protocol::ParticipantKind::Human,
        color: Rgba::BLACK,
        presence: Presence::default(),
        rights: zap_protocol::Rights::of(zap_protocol::Level::Write),
    };
    Box::new(SessionInfo {
        protocol: zap_protocol::PROTOCOL_VERSION,
        project: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        root_component: "Main".to_owned(),
        you: you.clone(),
        revision: Revision(0),
        participants: vec![you],
        grids: zap_base::grid::ViewGrids::default(),
    })
}

fn joined() -> Client<Recorder> {
    let mut client = Client::new(Recorder::default());
    client.hello(Hello::new("me", Role::Writer)).unwrap();
    client.receive(ServerMessage::Welcome {
        id: RequestId(1),
        info: info(),
    });
    client.subscribe(Subscription::all(vec![ViewKey::Board])).unwrap();
    client.receive(ServerMessage::Snapshot {
        id: RequestId(2),
        snapshot: Snapshot {
            revision: Revision(0),
            files: Some(vec![FileState {
                path: "src/main.zap".to_owned(),
                text: "abc".to_owned(),
            }]),
            findings: Some(Vec::new()),
            scenes: vec![std::sync::Arc::new(board(0))],
            proposals: Vec::new(),
            checking: false,
        },
    });
    client
}

fn first_center(scene: &Scene, pick: u64) -> Point2 {
    scene
        .layers
        .values()
        .flat_map(|l| &l.items)
        .find_map(|i| match (&i.shape, i.pick) {
            (Shape::Circle(c), Some(PickId(p))) if p == pick => Some(c.center),
            _ => None,
        })
        .unwrap()
}

fn delta(base: u64, files: Vec<FileDelta>, scenes: Vec<zap_protocol::SceneDelta>) -> Delta {
    Delta {
        base: Revision(base),
        revision: Revision(base + 1),
        cause: Cause::Disk,
        files,
        findings: None,
        proposals: None,
        checking: false,
        scenes,
    }
}

#[test]
fn text_deltas_keep_the_replica_current() {
    let mut client = joined();
    let events = client.receive(ServerMessage::Delta(delta(
        0,
        vec![FileDelta {
            path: "src/main.zap".to_owned(),
            change: Change::Edit {
                edits: vec![TextRange {
                    start: 1,
                    end: 2,
                    insert: "XY".to_owned(),
                }],
            },
        }],
        Vec::new(),
    )));
    assert!(matches!(events.as_slice(), [Event::Changed(_)]));
    assert_eq!(client.replica().text("src/main.zap"), Some("aXYc"));
    assert_eq!(client.replica().revision, Revision(1));
}

#[test]
fn a_delta_from_another_revision_resubscribes() {
    let mut client = joined();
    let before = client.connection().sent.len();
    let events = client.receive(ServerMessage::Delta(delta(5, Vec::new(), Vec::new())));
    assert_eq!(events, vec![Event::Resync]);
    let sent = client.connection().sent.get(before).unwrap();
    assert!(matches!(sent.request, Request::Subscribe(_)));
    assert_eq!(client.replica().revision, Revision(0));
}

/// A window that shows 3D keeps its bodies while a new snapshot is on its way: the server sends the new ones after it.
#[test]
fn solids_stay_until_those_of_a_new_snapshot_come() {
    let body = |mesh| zap_scene::Body {
        mesh: zap_scene::MeshId(mesh),
        transform: zap_scene::Transform3::IDENTITY,
        color: Rgba::WHITE,
        visible: true,
        pick: None,
        source: None,
    };
    let solids = |mesh| ServerMessage::Solids {
        id: RequestId(3),
        solids: vec![std::sync::Arc::new(zap_protocol::Solids {
            view: ViewKey::Board,
            meshes: vec![(zap_scene::MeshId(mesh), zap_scene::Mesh::default().into())],
            bodies: vec![body(mesh)],
        })],
    };
    let shown = |client: &Client<Recorder>| client.scene(&ViewKey::Board).unwrap().bodies;
    let mut client = joined();
    assert_eq!(shown(&client), []);
    client.solids().unwrap();
    assert_eq!(client.connection().sent.last().unwrap().request, Request::Solids);
    assert_eq!(client.receive(solids(1)), vec![Event::Solids]);
    assert_eq!(shown(&client), [body(1)]);

    client.receive(ServerMessage::Snapshot {
        id: RequestId(4),
        snapshot: Snapshot {
            revision: Revision(9),
            scenes: vec![std::sync::Arc::new(board(0))],
            ..Snapshot::default()
        },
    });
    assert_eq!(shown(&client), [body(1)]);
    client.receive(solids(2));
    assert_eq!(shown(&client), [body(2)]);
}

#[test]
fn a_drag_is_previewed_sent_and_confirmed() {
    let mut client = joined();
    assert!(client.begin_drag(&ViewKey::Board, "r1"));
    client.drag_to(Nm(7_000), Nm(0));
    let scene = client.scene(&ViewKey::Board).unwrap();
    assert_eq!(
        first_center(&scene, 1).x,
        Nm(7_000),
        "the dragged part moves at once"
    );
    assert_eq!(first_center(&scene, 2).x, Nm(50_000), "`r10` is not inside `r1`");

    let id = client.end_drag().unwrap().unwrap();
    let sent = client.connection().sent.last().unwrap().clone();
    assert_eq!(sent.id, id);
    let Request::Apply(apply) = sent.request else {
        panic!("{sent:?}")
    };
    assert_eq!(apply.base, Some(Revision(0)), "what the person saw");
    assert_eq!(
        apply.ops,
        vec![Operation::SetPlacement {
            instance: ObjectPath::parse("Main.r1"),
            x_nm: 7_000,
            y_nm: 0,
            rot_udeg: 0,
            side: Side::Top,
            locked: false,
        }]
    );
    assert!(client.is_pending());
    assert_eq!(
        first_center(&client.scene(&ViewKey::Board).unwrap(), 1).x,
        Nm(7_000)
    );

    // The server's delta moves the part, then the reply ends the preview: no double offset.
    let moved = diff(&board(0), &board(7_000)).unwrap();
    client.receive(ServerMessage::Delta(delta(0, Vec::new(), vec![moved])));
    client.receive(ServerMessage::Reply {
        id,
        reply: Reply::Done {
            revision: Revision(1),
            findings: Vec::new(),
            written: Vec::new(),
            notes: Vec::new(),
        },
    });
    assert!(!client.is_pending());
    assert_eq!(
        first_center(&client.scene(&ViewKey::Board).unwrap(), 1).x,
        Nm(7_000)
    );
}

/// A part and its copy may share one statement: the last operation is that of the part under the pointer.
#[test]
fn the_part_that_was_grabbed_has_the_last_word() {
    let mut client = joined();
    client.view.selection.extend(["r1", "r10"].map(str::to_owned));
    client.begin_drag(&ViewKey::Board, "r1");
    client.drag_to(Nm(3_000), Nm(0));
    client.end_drag().unwrap().unwrap();
    let Request::Apply(apply) = client.connection().sent.last().unwrap().clone().request else {
        panic!("no operations")
    };
    assert!(
        matches!(apply.ops.last(), Some(Operation::SetPlacement { instance, .. }) if *instance == ObjectPath::parse("Main.r1")),
        "{:?}",
        apply.ops
    );
}

#[test]
fn a_refused_move_snaps_back() {
    let mut client = joined();
    client.begin_drag(&ViewKey::Board, "r1");
    client.drag_to(Nm(3_000), Nm(0));
    let id = client.end_drag().unwrap().unwrap();
    client.receive(ServerMessage::Reply {
        id,
        reply: Reply::Failed {
            code: "ops.rejected".to_owned(),
            message: "no".to_owned(),
            findings: Vec::new(),
        },
    });
    assert_eq!(first_center(&client.scene(&ViewKey::Board).unwrap(), 1).x, Nm(0));
}

#[test]
fn only_placed_unlocked_parts_can_be_dragged() {
    let mut client = joined();
    assert!(!client.begin_drag(&ViewKey::Board, "r10"));
    assert!(!client.begin_drag(&ViewKey::root_sheet(), "r1"));
    assert!(client.end_drag().unwrap().is_none());
}

#[test]
fn picking_and_the_camera_answer_locally() {
    let mut client = joined();
    let snapshot = client.replica().scenes.get(&ViewKey::Board).unwrap().clone();
    let pick = view::pick_at(
        &snapshot,
        Point2 {
            x: Nm(500),
            y: Nm(500),
        },
        Nm(0),
        view::Shown::default(),
    )
    .unwrap();
    assert_eq!(pick.name, "r1");
    assert!(
        view::pick_at(
            &snapshot,
            Point2 {
                x: Nm(20_000),
                y: Nm(0)
            },
            Nm(100),
            view::Shown::default(),
        )
        .is_none()
    );

    let viewport = Viewport {
        width: 100,
        height: 100,
    };
    let camera = client.view.camera(&ViewKey::Board, &snapshot, viewport);
    assert!(camera.nm_per_pixel.0 > 0);
    let center = view::to_world(&camera, (50, 50), viewport);
    client.view.pan(&ViewKey::Board, 10, 0);
    let panned = client.view.cameras.get(&ViewKey::Board).copied().unwrap();
    assert_eq!(view::to_world(&panned, (60, 50), viewport), center);
    let under = view::to_world(&panned, (20, 30), viewport);
    client.view.zoom(&ViewKey::Board, 2, 1, (20, 30), viewport);
    let zoomed = client.view.cameras.get(&ViewKey::Board).copied().unwrap();
    let after = view::to_world(&zoomed, (20, 30), viewport);
    assert!((after.x.0 - under.x.0).abs() <= zoomed.nm_per_pixel.0);
    assert!((after.y.0 - under.y.0).abs() <= zoomed.nm_per_pixel.0);
}

#[test]
fn presence_carries_the_selection() {
    let mut client = joined();
    client.view.select(Some("r1".to_owned()));
    client.send_presence(Some(ViewKey::Board), None).unwrap();
    let Request::Presence(presence) = &client.connection().sent.last().unwrap().request else {
        panic!()
    };
    assert_eq!(presence.selection, vec!["r1".to_owned()]);
    client
        .send_presence(None, Some("src/main.zap".to_owned()))
        .unwrap();
    let Request::Presence(presence) = &client.connection().sent.last().unwrap().request else {
        panic!()
    };
    assert_eq!(
        (presence.view.as_ref(), presence.file.as_deref()),
        (None, Some("src/main.zap"))
    );
}

#[test]
fn a_fitted_view_follows_its_pane_until_the_camera_is_moved() {
    let mut client = joined();
    let snapshot = client.replica().scenes.get(&ViewKey::Board).unwrap().clone();
    let at = |width: u32| Viewport { width, height: width };
    let wide = client.view.camera(&ViewKey::Board, &snapshot, at(800));
    let narrow = client.view.camera(&ViewKey::Board, &snapshot, at(200));
    assert!(
        narrow.nm_per_pixel > wide.nm_per_pixel,
        "fitted to the smaller pane"
    );
    client.view.pan(&ViewKey::Board, 10, 0);
    let panned = client.view.camera(&ViewKey::Board, &snapshot, at(200));
    assert_eq!(client.view.camera(&ViewKey::Board, &snapshot, at(800)), panned);
}

#[test]
fn a_hidden_layer_is_neither_drawn_nor_picked() {
    let mut client = joined();
    let snapshot = client.replica().scenes.get(&ViewKey::Board).unwrap().clone();
    let at = Point2 {
        x: Nm(500),
        y: Nm(500),
    };
    let ids: std::collections::BTreeSet<_> = snapshot.layers.iter().map(|l| l.id).collect();
    let picked = |client: &Client<Recorder>| {
        let shown = client.view.shown(&ViewKey::Board, None);
        let clicked = view::pick_at(&snapshot, at, Nm(0), shown);
        let focused = crate::focus::pick_for_focus(&snapshot, at, Nm(0), shown, true);
        (clicked.is_some(), focused.is_some())
    };
    assert_eq!(picked(&client), (true, true));
    for id in &ids {
        client.view.layers.hide(&ViewKey::Board, *id, true);
    }
    assert_eq!(picked(&client), (false, false));
    let scene = client.scene(&ViewKey::Board).unwrap();
    assert!(ids.iter().all(|id| !scene.layers[id].visible));
}

#[test]
fn text_is_hit_only_where_it_stands() {
    use zap_scene::{HAlign, Text, VAlign};
    let label = Item::new(Shape::Text(Text {
        anchor: Point2::ORIGIN,
        text: "a_long_label".to_owned(),
        height: Nm(1_000),
        rotation: Angle(0),
        h_align: HAlign::Left,
        v_align: VAlign::Bottom,
        mirrored: false,
        italic: false,
    }));
    let hit = |x, y| view::hits(&label, Point2::new(Nm(x), Nm(y)), 100);
    assert!(hit(5_000, 500));
    assert!(hit(-100, -100));
    assert!(!hit(5_000, 1_200));
    assert!(!hit(5_000, -1_000));
    assert!(!hit(-1_000, 500));
}

#[test]
fn an_opened_document_is_in_the_replica_and_follows_deltas() {
    let mut client = joined();
    client.receive(ServerMessage::Documents {
        documents: vec![zap_protocol::DocumentInfo {
            read_only: true,
            path: "zap.lock".to_owned(),
            bytes: 3,
            dependency: None,
        }],
    });
    assert_eq!(client.replica().documents.get("zap.lock"), Some(&3));
    assert!(client.replica().is_read_only("zap.lock"));
    assert_eq!(client.replica().text("zap.lock"), None);
    let id = client.open("zap.lock").unwrap();
    let events = client.receive(ServerMessage::Opened {
        id,
        file: FileState {
            path: "zap.lock".to_owned(),
            text: "abc".to_owned(),
        },
    });
    assert_eq!(
        events,
        vec![Event::Opened {
            id,
            path: "zap.lock".to_owned()
        }]
    );
    let edit = FileDelta {
        path: "zap.lock".to_owned(),
        change: Change::Edit {
            edits: vec![TextRange {
                start: 0,
                end: 1,
                insert: "x".to_owned(),
            }],
        },
    };
    client.receive(ServerMessage::Delta(delta(0, vec![edit], Vec::new())));
    assert_eq!(client.replica().text("zap.lock"), Some("xbc"));
}
