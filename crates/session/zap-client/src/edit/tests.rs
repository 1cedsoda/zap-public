use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::scene::{Pick, PickKind, PlacedObject};
use zap_protocol::{
    ClientMessage, Hello, Request, RequestId, Revision, Role, SceneSnapshot, ServerMessage, Snapshot,
    Subscription, ViewKey,
};
use zap_scene::{Circle, Item, Layer, LayerId, LayerRole, PickId, Scene};

use super::*;
use crate::{Connection, ConnectionError};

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

fn mm(v: i64) -> Point2 {
    Point2 {
        x: Nm(v * 1_000_000),
        y: Nm(0),
    }
}

fn pt(x_mm: f64, y_mm: f64) -> Point2 {
    Point2 {
        x: Nm((x_mm * 1_000_000.0) as i64),
        y: Nm((y_mm * 1_000_000.0) as i64),
    }
}

fn pick(kind: PickKind, name: &str) -> Pick {
    Pick {
        kind,
        name: name.to_owned(),
    }
}

/// A port of the port tab belongs to no picked body: its wire starts at the outer end of its lead, which is
/// drawn first.
#[test]
fn a_wire_to_a_port_of_the_tab_starts_at_the_outer_end_of_its_lead() {
    let mut scene = Scene::new(Rgba::WHITE);
    let mut layer = Layer::new("pins", LayerRole::Drawing, Rgba::BLACK, 1);
    let lead = zap_scene::Polyline {
        points: vec![mm(1), mm(4)],
        width: Nm(100_000),
        cap: zap_scene::Cap::Butt,
        closed: false,
    };
    layer.items.push(Item::new(lead).with_pick(PickId(1)));
    scene.layers.insert(LayerId(1), layer);
    let picks = vec![(PickId(1), pick(PickKind::Port, "bar.rail.gnd"))];
    let sheet = SceneSnapshot::new(ViewKey::root_sheet(), &scene, picks, Vec::new());
    assert_eq!(
        super::pin_anchor(&sheet, &pick(PickKind::Port, "bar.rail.gnd")),
        Some(mm(1))
    );
}
/// A sheet with `r1` at the origin and `c1` 10 mm right, both placed.
fn sheet() -> SceneSnapshot {
    let mut scene = Scene::new(Rgba::WHITE);
    let mut layer = Layer::new("symbols", LayerRole::Drawing, Rgba::BLACK, 1);
    for (i, x) in [(1u64, 0i64), (2, 10_160_000)] {
        layer.items.push(
            Item::new(Circle {
                center: Point2 { x: Nm(x), y: Nm(0) },
                radius: Nm(1_000_000),
            })
            .with_pick(PickId(i)),
        );
    }
    scene.layers.insert(LayerId(1), layer);
    let object = |path: &str, x: i64| PlacedObject {
        path: path.to_owned(),
        at: Point2 { x: Nm(x), y: Nm(0) },
        rotation: Angle::ZERO,
        automatic: true,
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
        ViewKey::root_sheet(),
        &scene,
        vec![
            (PickId(1), pick(PickKind::Instance, "r1")),
            (PickId(2), pick(PickKind::Instance, "c1")),
        ],
        vec![object("r1", 0), object("c1", 10_160_000)],
    )
}

fn joined() -> Client<Recorder> {
    let mut client = Client::new(Recorder::default());
    client.hello(Hello::new("me", Role::Writer)).unwrap();
    let info = serde_json::from_value(serde_json::json!({
        "protocol": zap_protocol::PROTOCOL_VERSION, "project": "p", "root": "src/main.zap",
        "root_component": "Main", "revision": 0, "participants": [],
        "you": { "name": "me", "role": "writer", "color": { "r": 0, "g": 0, "b": 0, "a": 255 }, "presence": {} },
    }));
    client.receive(ServerMessage::Welcome {
        id: RequestId(1),
        info: Box::new(info.unwrap()),
    });
    client
        .subscribe(Subscription::all(vec![ViewKey::root_sheet()]))
        .unwrap();
    client.receive(ServerMessage::Snapshot {
        id: RequestId(2),
        snapshot: Snapshot {
            revision: Revision(0),
            files: Some(Vec::new()),
            findings: Some(Vec::new()),
            scenes: vec![std::sync::Arc::new(sheet())],
            proposals: Vec::new(),
            checking: false,
        },
    });
    client
}

fn last_ops(client: &Client<Recorder>) -> Vec<Operation> {
    match &client.connection().sent.last().unwrap().request {
        Request::Apply(apply) => apply.ops.clone(),
        other => panic!("{other:?}"),
    }
}

fn root(path: &str) -> ObjectPath {
    ObjectPath::parse(&format!("Main.{path}"))
}

#[test]
fn snapping_and_routes() {
    let client = joined();
    let snap = |p| client.snap(&ViewKey::root_sheet(), p);
    assert_eq!(snap(pt(0.6, -1.3)), pt(0.0, -1.27));
    assert_eq!(snap(pt(1.9, 3.9)), pt(1.27, 3.81));
    // A straight run needs no corner; an offset end one; clicked corners are kept.
    assert_eq!(route(mm(0), &[], mm(10)), Vec::<Point2>::new());
    assert_eq!(route(pt(0.0, 0.0), &[], pt(10.0, 5.0)), vec![pt(10.0, 0.0)]);
    assert_eq!(
        route(pt(0.0, 0.0), &[pt(5.0, 0.0), pt(5.0, 5.0)], pt(10.0, 5.0)),
        vec![pt(5.0, 0.0), pt(5.0, 5.0)]
    );
    assert_eq!(name_prefix("std::passive::Resistor"), "r");
    assert_eq!(name_prefix("std::parts::Rp2040"), "r");
    assert_eq!(name_prefix("Capacitor"), "c");
}

#[test]
fn placing_a_part_is_one_transaction_on_the_grid() {
    let mut client = joined();
    assert_eq!(client.next_name("r"), "r2");
    client.begin_place(PlaceDraft {
        component: "std::passive::Resistor".to_owned(),
        name: "r2".to_owned(),
        args: vec![("value".to_owned(), "1kΩ".to_owned())],
    });
    assert_eq!(client.view.tool, Tool::Place);
    client
        .place_at(&ViewKey::root_sheet(), pt(20.1, 29.9))
        .unwrap()
        .unwrap();
    assert_eq!(
        last_ops(&client),
        vec![
            Operation::AddImport {
                path: "std::units::*".to_owned(),
                in_component: None,
            },
            Operation::AddInstance {
                component: "std::passive::Resistor".to_owned(),
                name: "r2".to_owned(),
                args: vec![("value".to_owned(), "1kΩ".to_owned())],
                in_component: Some("Main".to_owned()),
            },
            Operation::SetSymbolPlacement {
                instance: root("r2"),
                x_nm: 20_320_000,
                y_nm: 30_480_000,
                rot_udeg: None,
                mirror: false,
            },
        ]
    );
    assert_eq!(client.view.tool, Tool::Select);
    assert!(client.view.selection.contains("r2"));
    assert!(client.place_at(&ViewKey::root_sheet(), mm(0)).unwrap().is_none());
}

#[test]
fn a_wire_from_pin_to_pin_through_corners() {
    let mut client = joined();
    client.set_tool(Tool::Wire);
    let sent = client.connection().sent.len();
    // Empty sheet before a pin does nothing; the pin starts the wire.
    assert!(
        client
            .wire_click(&ViewKey::root_sheet(), None, mm(3))
            .unwrap()
            .is_none()
    );
    assert!(client.wire_draft().is_none());
    client
        .wire_click(
            &ViewKey::root_sheet(),
            Some(&pick(PickKind::Pin, "r1.b")),
            pt(5.08, 0.0),
        )
        .unwrap();
    client.set_cursor(&ViewKey::root_sheet(), Some(pt(7.0, 5.0)));
    let drawn = client.scene(&ViewKey::root_sheet()).unwrap();
    assert!(drawn.layers.values().any(|l| l.name == "wire draft"));
    client
        .wire_click(&ViewKey::root_sheet(), None, pt(7.62, 5.08))
        .unwrap();
    client
        .wire_click(
            &ViewKey::root_sheet(),
            Some(&pick(PickKind::Pin, "c1.a")),
            pt(10.16, 5.08),
        )
        .unwrap()
        .unwrap();
    assert_eq!(client.connection().sent.len(), sent + 1);
    assert_eq!(
        last_ops(&client),
        vec![
            Operation::Connect {
                a: "r1.b".to_owned(),
                b: "c1.a".to_owned(),
                in_component: Some("Main".to_owned()),
            },
            Operation::SetWire {
                in_component: Some("Main".to_owned()),
                a: "r1.b".to_owned(),
                b: "c1.a".to_owned(),
                via_nm: vec![(7_620_000, 0), (7_620_000, 5_080_000)],
            },
        ]
    );
    assert!(client.wire_draft().is_none());
    assert_eq!(client.view.tool, Tool::Wire, "the tool stays for the next wire");
}

#[test]
fn a_new_wire_drops_the_one_begun_and_keeps_the_tool() {
    let mut client = joined();
    client.set_tool(Tool::Wire);
    let pin = pick(PickKind::Pin, "r1.b");
    client
        .wire_click(&ViewKey::root_sheet(), Some(&pin), pt(5.08, 0.0))
        .unwrap();
    assert!(client.wire_draft().is_some());
    client.new_wire();
    assert!(client.wire_draft().is_none());
    assert_eq!(client.view.tool, Tool::Wire);
}

#[test]
fn a_frame_selects_the_parts_in_it_whichever_way_it_is_drawn() {
    let mut client = joined();
    let view = ViewKey::root_sheet();
    let object = client.replica.scenes[&view].objects[0].clone();
    let corner = |by: i64| Point2::new(Nm(object.at.x.0 + by), Nm(object.at.y.0 + by));
    client.select_between(&view, corner(10), corner(20));
    assert!(client.view.selection.is_empty());
    client.select_between(&view, corner(10), corner(-10));
    assert!(client.view.selection.contains(&object.path));
}
/// A bus the arrangement drew is drawn again by hand: its ends are connected, so only the way is written.
#[test]
fn drawing_along_a_connection_writes_only_its_way() {
    let mut client = joined();
    let root = ViewKey::root_sheet();
    let net = |name: &str| zap_protocol::scene::SceneNet {
        name: format!("a.i2c.{name}"),
        color: Rgba::BLACK,
        pins: vec![format!("a.i2c.{name}"), format!("b.i2c.{name}")],
        names: Vec::new(),
    };
    client.replica.scenes.get_mut(&root).unwrap().nets = zap_protocol::scene::NetTable {
        nets: vec![net("scl"), net("sda")],
        blocks: Vec::new(),
    }
    .into();
    client.set_tool(Tool::Wire);
    let from = pick(PickKind::Pin, "a.i2c");
    client.wire_click(&root, Some(&from), pt(25.4, 0.0)).unwrap();
    client.wire_click(&root, None, pt(30.48, 5.08)).unwrap();
    let to = pick(PickKind::Pin, "b.i2c");
    client
        .wire_click(&root, Some(&to), pt(38.1, 5.08))
        .unwrap()
        .unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::SetWire {
            in_component: Some("Main".to_owned()),
            a: "a.i2c".to_owned(),
            b: "b.i2c".to_owned(),
            via_nm: vec![(30_480_000, 0), (30_480_000, 5_080_000)],
        }]
    );
}

#[test]
fn mirroring_a_symbol_keeps_its_place_and_turn() {
    let mut client = joined();
    client.view.selection.insert("c1".to_owned());
    client.mirror_selection(&ViewKey::root_sheet()).unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::SetSymbolPlacement {
            instance: root("c1"),
            x_nm: 10_160_000,
            y_nm: 0,
            rot_udeg: None,
            mirror: true,
        }]
    );
    assert!(client.mirror_selection(&ViewKey::Board).unwrap().is_none());
}

/// A symbol on a block's sheet is written where the server says: in the block's schematic.
#[test]
fn a_symbol_on_a_block_sheet_moves_in_the_block_schematic() {
    let mut client = joined();
    let view = ViewKey::Schematic {
        sheet: "b".to_owned(),
    };
    let mut scene = sheet();
    scene.view = view.clone();
    for object in &mut scene.objects {
        object.place_as = Some(format!("Bar.{}", object.path));
        object.path = format!("b.{}", object.path);
    }
    client.replica.scenes.insert(view.clone(), scene);
    client.view.selection.insert("b.c1".to_owned());
    client.mirror_selection(&view).unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::SetSymbolPlacement {
            instance: ObjectPath::parse("Bar.c1"),
            x_nm: 10_160_000,
            y_nm: 0,
            rot_udeg: None,
            mirror: true,
        }]
    );
}

/// The hand way of the three ways: two clicks of the wire tool on a port and a pin, without corners, send exactly
/// one `Connect`, nothing more.
#[test]
fn two_clicks_of_the_wire_tool_are_one_connect() {
    let mut client = joined();
    client.set_tool(Tool::Wire);
    for (a, b) in [("vin", "r_top.a"), ("r_top.b", "vout")] {
        let kind = |n: &str| {
            if n.contains('.') {
                PickKind::Pin
            } else {
                PickKind::Port
            }
        };
        assert!(
            client
                .wire_click(&ViewKey::root_sheet(), Some(&pick(kind(a), a)), mm(30))
                .unwrap()
                .is_none()
        );
        client
            .wire_click(&ViewKey::root_sheet(), Some(&pick(kind(b), b)), mm(40))
            .unwrap()
            .unwrap();
        assert_eq!(
            last_ops(&client),
            vec![Operation::Connect {
                a: a.to_owned(),
                b: b.to_owned(),
                in_component: Some("Main".to_owned()),
            }]
        );
    }
}

#[test]
fn a_wire_ends_on_a_net_and_escape_drops_it() {
    let mut client = joined();
    client.set_tool(Tool::Wire);
    client
        .wire_click(&ViewKey::root_sheet(), Some(&pick(PickKind::Pin, "c1.b")), mm(0))
        .unwrap();
    client
        .wire_click(&ViewKey::root_sheet(), Some(&pick(PickKind::Net, "gnd")), mm(5))
        .unwrap()
        .unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::Connect {
            a: "c1.b".to_owned(),
            b: "gnd".to_owned(),
            in_component: Some("Main".to_owned()),
        }]
    );
    client
        .wire_click(&ViewKey::root_sheet(), Some(&pick(PickKind::Pin, "c1.b")), mm(0))
        .unwrap();
    client.cancel();
    assert!(client.wire_draft().is_none());
    assert_eq!(client.view.tool, Tool::Wire);
    client.cancel();
    assert_eq!(client.view.tool, Tool::Select);
}

#[test]
fn several_selected_symbols_move_rotate_and_go_together() {
    let mut client = joined();
    client.view.selection.extend(["r1".to_owned(), "c1".to_owned()]);
    let sheet = ViewKey::root_sheet();
    assert!(client.begin_drag(&sheet, "c1"));
    // Less than half a step does nothing; the rest goes to the snap step.
    assert_eq!(client.drag_by(Nm(600_000), Nm(0)), (Nm(0), Nm(0)));
    assert_eq!(client.drag_by(Nm(1_300_000), Nm(0)).0, Nm(1_270_000));
    client.drag_by(Nm(2_600_000), Nm(-100_000));
    client.end_drag().unwrap().unwrap();
    let at = |path: &str, x: i64, rot: i64| Operation::SetSymbolPlacement {
        instance: root(path),
        x_nm: x,
        y_nm: 0,
        rot_udeg: (rot != 0).then_some(rot),
        mirror: false,
    };
    // The one that was grabbed comes last.
    assert_eq!(
        last_ops(&client),
        vec![at("r1", 2_540_000, 0), at("c1", 12_700_000, 0)]
    );
    client.rotate_selection(&sheet).unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![at("c1", 10_160_000, 90_000_000), at("r1", 0, 90_000_000)]
    );
    client.delete_selection(&ViewKey::root_sheet()).unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![
            Operation::RemoveInstance { instance: root("c1") },
            Operation::RemoveInstance { instance: root("r1") },
        ]
    );
    assert!(client.view.selection.is_empty());
    assert!(client.delete_selection(&ViewKey::root_sheet()).unwrap().is_none());
}

#[test]
fn naming_nets_renaming_labels_and_nc() {
    let mut client = joined();
    client.name_net(&ViewKey::root_sheet(), "r1.b", "vout").unwrap();
    assert_eq!(
        last_ops(&client),
        vec![
            Operation::AddImport {
                path: "std::electrical::Net".to_owned(),
                in_component: None,
            },
            Operation::AddPort {
                name: "vout".to_owned(),
                type_text: "Net".to_owned(),
                net: true,
                in_component: Some("Main".to_owned()),
            },
            Operation::Connect {
                a: "vout".to_owned(),
                b: "r1.b".to_owned(),
                in_component: Some("Main".to_owned()),
            },
        ]
    );
    client.name_net(&ViewKey::root_sheet(), "vout", "v_filt").unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::RenameDeclaration {
            path: root("vout"),
            new_name: "v_filt".to_owned(),
        }]
    );
    client.view.selection.insert("r1".to_owned());
    client.rename(&ViewKey::root_sheet(), "r1", "r_in").unwrap();
    assert!(client.view.selection.contains("r_in"));
    client.mark_nc(&ViewKey::root_sheet(), "c1.b").unwrap();
    assert!(matches!(&last_ops(&client)[0], Operation::Connect { b, .. } if b == "nc"));
    client.label(&ViewKey::root_sheet(), "v_filt", "output").unwrap();
    assert!(matches!(&last_ops(&client)[0], Operation::SetLabel { style, .. } if style == "output"));
}

/// Typing a name on a label: a free one names or renames; one that another net has changes nothing until the two are
/// joined, which writes the connection.
#[test]
fn a_taken_name_joins_only_when_asked_to() {
    let (mut client, block) = with_block_sheet();
    let net = |name: &str, pins: &[&str], names: &[&str]| zap_protocol::scene::SceneNet {
        name: name.to_owned(),
        color: Rgba::BLACK,
        pins: pins.iter().map(|p| (*p).to_owned()).collect(),
        names: names.iter().map(|p| (*p).to_owned()).collect(),
    };
    let table = zap_protocol::scene::NetTable {
        nets: vec![
            net("b.mid", &["b.r1.b"], &["b.mid"]),
            net("r1.b", &["r1.b"], &[]),
            net("vout", &["c1.a"], &["vout"]),
            net("x", &["b.c1.a"], &["x", "b.p"]),
        ],
        blocks: vec!["b".to_owned()],
    };
    let root_sheet = ViewKey::root_sheet();
    for view in [&root_sheet, &block] {
        client.replica.scenes.get_mut(view).unwrap().nets = table.clone().into();
    }
    let connect = |a: &str, b: &str, component: &str| {
        vec![Operation::Connect {
            a: a.to_owned(),
            b: b.to_owned(),
            in_component: Some(component.to_owned()),
        }]
    };

    assert_eq!(client.joins(&root_sheet, "r1.b", "vout"), Some("vout".to_owned()));
    assert_eq!(client.joins(&root_sheet, "vout", "vout"), None);
    assert_eq!(client.joins(&root_sheet, "r1.b", "fresh"), None);
    let before = client.connection().sent.len();
    assert!(client.name_net(&root_sheet, "r1.b", "vout").unwrap().is_none());
    assert_eq!(
        client.connection().sent.len(),
        before,
        "nothing joins by its name"
    );
    client.join_nets(&root_sheet, "r1.b", "vout").unwrap().unwrap();
    assert_eq!(last_ops(&client), connect("r1.b", "vout", "Main"));
    assert!(client.join_nets(&root_sheet, "r1.b", "fresh").unwrap().is_none());

    // In a block a name means what it means there: its port `p` is the net `x` outside, and `vout` is free.
    assert_eq!(client.joins(&block, "b.mid", "p"), Some("x".to_owned()));
    assert_eq!(client.joins(&block, "b.mid", "vout"), None);
    client.join_nets(&block, "b.mid", "p").unwrap().unwrap();
    assert_eq!(last_ops(&client), connect("mid", "p", "Bar"));
}
/// A client with the root sheet and the sheet of `b`, an instance of the block `Bar` (declared in
/// `src/bar.zap`) holding `r1` and `c1`, its port `p` and its net `mid`; `x` is the root's net on `p`.
fn with_block_sheet() -> (Client<Recorder>, ViewKey) {
    let mut client = joined();
    let view = ViewKey::Schematic {
        sheet: "b".to_owned(),
    };
    let mut scene = sheet();
    scene.view = view.clone();
    scene.picks = vec![
        (PickId(1), pick(PickKind::Instance, "b.r1")),
        (PickId(2), pick(PickKind::Instance, "b.c1")),
        (PickId(3), pick(PickKind::Pin, "b.r1.b")),
        (PickId(4), pick(PickKind::Pin, "b.c1.a")),
        (PickId(5), pick(PickKind::Port, "b.p")),
        (PickId(6), pick(PickKind::Net, "b.mid")),
        (PickId(7), pick(PickKind::Net, "x")),
    ];
    for object in &mut scene.objects {
        object.place_as = Some(format!("Bar.{}", object.path));
        object.path = format!("b.{}", object.path);
    }
    let scene = scene.with_block(Some(zap_protocol::scene::SheetBlock {
        component: "Bar".to_owned(),
        file: "src/bar.zap".to_owned(),
    }));
    client.replica.scenes.insert(view.clone(), scene);
    (client, view)
}

fn bar(path: &str) -> ObjectPath {
    ObjectPath::parse(&format!("Bar.{path}"))
}

/// On a block's sheet every tool writes into the block: the part inserted becomes a `let` of `Bar` (with
/// the units imported into `Bar`'s file) placed in `Bar`'s schematic, the wire connects in `Bar`'s body
/// and is drawn in the schematic of `Bar`, net names and labels go to `Bar`, paths lose the sheet's `b.`.
#[test]
fn every_tool_on_a_block_sheet_writes_into_the_block() {
    let (mut client, view) = with_block_sheet();
    let scope = client.sheet_scope(&view).unwrap();
    assert_eq!(
        (
            scope.component.as_str(),
            scope.prefix.as_str(),
            scope.file.as_deref()
        ),
        ("Bar", "b.", Some("src/bar.zap"))
    );
    assert_eq!(client.sheet_scope(&ViewKey::Board), None);
    // `c1` is taken in `Bar` (and in `Main`): the next capacitor is `c2` on either sheet.
    assert_eq!(client.next_name("c"), "c2");

    client.begin_place(PlaceDraft {
        component: "std::passive::Capacitor".to_owned(),
        name: "c2".to_owned(),
        args: vec![("value".to_owned(), "100nF".to_owned())],
    });
    client.place_at(&view, pt(5.0, 5.0)).unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![
            Operation::AddImport {
                path: "std::units::*".to_owned(),
                in_component: Some("Bar".to_owned()),
            },
            Operation::AddInstance {
                component: "std::passive::Capacitor".to_owned(),
                name: "c2".to_owned(),
                args: vec![("value".to_owned(), "100nF".to_owned())],
                in_component: Some("Bar".to_owned()),
            },
            Operation::SetSymbolPlacement {
                instance: bar("c2"),
                x_nm: 5_080_000,
                y_nm: 5_080_000,
                rot_udeg: None,
                mirror: false,
            },
        ]
    );
    assert!(client.view.selection.contains("b.c2"));

    client.set_tool(Tool::Wire);
    client
        .wire_click(&view, Some(&pick(PickKind::Pin, "b.r1.b")), pt(5.08, 0.0))
        .unwrap();
    client.wire_click(&view, None, pt(7.62, 5.08)).unwrap();
    // The root's net `x` is not `Bar`'s: the wire waits for an end inside the block.
    assert!(
        client
            .wire_click(&view, Some(&pick(PickKind::Net, "x")), mm(20))
            .unwrap()
            .is_none()
    );
    assert!(client.wire_draft().is_some());
    client
        .wire_click(&view, Some(&pick(PickKind::Pin, "b.c1.a")), pt(10.16, 5.08))
        .unwrap()
        .unwrap();
    assert_eq!(
        last_ops(&client),
        vec![
            Operation::Connect {
                a: "r1.b".to_owned(),
                b: "c1.a".to_owned(),
                in_component: Some("Bar".to_owned()),
            },
            Operation::SetWire {
                in_component: Some("Bar".to_owned()),
                a: "r1.b".to_owned(),
                b: "c1.a".to_owned(),
                via_nm: vec![(7_620_000, 0), (7_620_000, 5_080_000)],
            },
        ]
    );
    client
        .wire_click(&view, Some(&pick(PickKind::Port, "b.p")), mm(0))
        .unwrap();
    client
        .wire_click(&view, Some(&pick(PickKind::Net, "b.mid")), mm(5))
        .unwrap()
        .unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::Connect {
            a: "p".to_owned(),
            b: "mid".to_owned(),
            in_component: Some("Bar".to_owned()),
        }]
    );

    client.name_net(&view, "b.c1.b", "out").unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![
            Operation::AddImport {
                path: "std::electrical::Net".to_owned(),
                in_component: Some("Bar".to_owned()),
            },
            Operation::AddPort {
                name: "out".to_owned(),
                type_text: "Net".to_owned(),
                net: true,
                in_component: Some("Bar".to_owned()),
            },
            Operation::Connect {
                a: "out".to_owned(),
                b: "c1.b".to_owned(),
                in_component: Some("Bar".to_owned()),
            },
        ]
    );
    client.name_net(&view, "b.mid", "middle").unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::RenameDeclaration {
            path: bar("mid"),
            new_name: "middle".to_owned(),
        }]
    );
    client.label(&view, "b.mid", "output").unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::SetLabel {
            in_component: Some("Bar".to_owned()),
            target: "mid".to_owned(),
            style: "output".to_owned(),
        }]
    );
    client.mark_nc(&view, "b.c1.b").unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::Connect {
            a: "c1.b".to_owned(),
            b: "nc".to_owned(),
            in_component: Some("Bar".to_owned()),
        }]
    );
    // A name from outside the block is not one of its names: nothing is sent.
    let sent = client.connection().sent.len();
    assert!(client.label(&view, "x", "output").unwrap().is_none());
    assert_eq!(client.connection().sent.len(), sent);

    client.view.selection = ["b.c1".to_owned()].into();
    client.rename(&view, "b.c1", "c_out").unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::RenameDeclaration {
            path: bar("c1"),
            new_name: "c_out".to_owned(),
        }]
    );
    assert!(client.view.selection.contains("b.c_out"));
    client.view.selection = ["b.r1".to_owned()].into();
    client.delete_selection(&view).unwrap().unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::RemoveInstance { instance: bar("r1") }]
    );
}

/// A block's sheet whose component the server has not named (not shown yet) takes no edits.
#[test]
fn a_block_sheet_without_its_component_takes_no_edits() {
    let (mut client, view) = with_block_sheet();
    if let Some(scene) = client.replica.scenes.get_mut(&view) {
        scene.header.block = None;
    }
    let sent = client.connection().sent.len();
    client.begin_place(PlaceDraft {
        component: "std::passive::Capacitor".to_owned(),
        name: "c2".to_owned(),
        args: Vec::new(),
    });
    assert!(client.place_at(&view, mm(0)).unwrap().is_none());
    assert!(client.placing().is_some(), "the part stays in hand");
    assert!(client.mark_nc(&view, "b.c1.b").unwrap().is_none());
    assert_eq!(client.connection().sent.len(), sent);
}

/// A click on a net (its line, a label, a rail symbol) ends the wire on the net as the sheet names it,
/// even beside a pin: on a block's sheet the port the net comes in by (`rail.gnd`).
#[test]
fn a_wire_ends_on_the_net_clicked_not_a_pin_beside_it() {
    let (mut client, view) = with_block_sheet();
    let old = client.replica.scenes.get(&view).cloned().unwrap();
    // `c1.a`'s lead ends at (10.16, 2.54), where a ground symbol of the port's net is drawn too.
    let mut drawn = old.to_scene();
    if let Some(layer) = drawn.layers.get_mut(&LayerId(1)) {
        layer.items.push(
            Item::new(zap_scene::Polyline {
                points: vec![pt(10.16, 1.27), pt(10.16, 2.54)],
                width: Nm(100_000),
                cap: zap_scene::Cap::Round,
                closed: false,
            })
            .with_pick(PickId(8)),
        );
    }
    let mut picks = old.picks.clone();
    picks.push((PickId(8), pick(PickKind::Pin, "b.c1.a")));
    picks.push((PickId(9), pick(PickKind::Net, "b.rail.gnd")));
    let scene = SceneSnapshot::new(view.clone(), &drawn, picks, old.objects.clone())
        .with_block(old.header.block.clone());
    assert_eq!(
        nearest_pin(&scene, pt(10.16, 2.54), Nm(GRID)).map(|p| p.name.as_str()),
        Some("b.c1.a")
    );
    client.replica.scenes.insert(view.clone(), scene);
    client.set_tool(Tool::Wire);
    client
        .wire_click(&view, Some(&pick(PickKind::Pin, "b.r1.b")), mm(0))
        .unwrap();
    client
        .wire_click(&view, Some(&pick(PickKind::Net, "b.rail.gnd")), pt(10.16, 2.54))
        .unwrap()
        .unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::Connect {
            a: "r1.b".to_owned(),
            b: "rail.gnd".to_owned(),
            in_component: Some("Bar".to_owned()),
        }]
    );
}

/// The inspector's argument edits go to the component that declares the instance.
#[test]
fn an_argument_is_set_in_the_component_of_the_instance() {
    let (mut client, _) = with_block_sheet();
    client.set_argument("b.r1", "value", " 4.7kΩ ").unwrap();
    assert_eq!(
        last_ops(&client),
        vec![Operation::SetArgument {
            instance: bar("r1"),
            param: "value".to_owned(),
            value_text: "4.7kΩ".to_owned(),
        }]
    );
    client.set_argument("r1", "value", "1kΩ").unwrap();
    assert!(
        matches!(&last_ops(&client)[0], Operation::SetArgument { instance, .. } if *instance == root("r1"))
    );
    // An instance inside a block whose sheet is not known keeps the root's path.
    assert_eq!(client.operation_path("u1.r2"), root("u1.r2"));
}

#[test]
fn a_wire_attaches_at_the_outer_end_of_a_pin() {
    let mut scene = Scene::new(Rgba::WHITE);
    let mut layer = Layer::new("symbols", LayerRole::Drawing, Rgba::BLACK, 1);
    layer.items.push(
        Item::new(Circle {
            center: pt(2.54, 0.0),
            radius: Nm(1_000_000),
        })
        .with_pick(PickId(1)),
    );
    layer.items.push(
        Item::new(zap_scene::Polyline {
            points: vec![pt(5.08, 0.0), pt(7.62, 0.0)],
            width: Nm(100_000),
            cap: zap_scene::Cap::Round,
            closed: false,
        })
        .with_pick(PickId(2)),
    );
    scene.layers.insert(LayerId(1), layer);
    let snapshot = SceneSnapshot::new(
        ViewKey::root_sheet(),
        &scene,
        vec![
            (PickId(1), pick(PickKind::Instance, "r1")),
            (PickId(2), pick(PickKind::Pin, "r1.b")),
        ],
        Vec::new(),
    );
    assert_eq!(
        pin_anchor(&snapshot, &pick(PickKind::Pin, "r1.b")),
        Some(pt(7.62, 0.0))
    );
    assert_eq!(
        nearest_pin(&snapshot, pt(7.0, 1.0), Nm(GRID)).map(|p| p.name.as_str()),
        Some("r1.b")
    );
    assert_eq!(nearest_pin(&snapshot, pt(20.0, 0.0), Nm(GRID)), None);
}

#[test]
fn imports_are_found_written_as_globs_and_in_lists() {
    let text = "use std::units::*\nuse std::electrical::Net\nuse std::passive::{ Resistor,\n  Capacitor }\n\nboard Main() {}\n";
    assert!(imported(text, "std::electrical::Net"));
    assert!(imported(text, "std::units::Ohm"));
    assert!(imported(text, "std::units::*"));
    assert!(imported(text, "std::passive::Capacitor"));
    assert!(!imported(text, "std::passive::Inductor"));
    assert!(!imported(text, "std::electrical::NetClass"));
    assert!(!imported(
        "use std::electrical::NetClass\n",
        "std::electrical::Net"
    ));
}

/// The root sheet with the block `b` drawn open: `b.r1` and `b.c1` of its sheet, the port `b.p` as the block's pin and
/// on the tab inside, and beside it `r9`, which the view has moved right by 50.8 mm to make room.
fn with_open_block() -> Client<Recorder> {
    use zap_protocol::scene::{Cut, NetTable, OpenSheet, SheetBlock};
    let mut client = joined();
    let shift = pt(101.6, 0.0);
    let mut scene = sheet();
    let own = scene.objects.clone();
    let inside = own.iter().map(|o| PlacedObject {
        path: format!("b.{}", o.path),
        at: Point2::new(Nm(o.at.x.0 + shift.x.0), o.at.y),
        aside: shift,
        place_as: Some(format!("Bar.{}", o.path)),
        ..o.clone()
    });
    let block = PlacedObject {
        path: "b".to_owned(),
        at: shift,
        aside: pt(20.32, 0.0),
        open: true,
        ..own[0].clone()
    };
    let beside = PlacedObject {
        path: "r9".to_owned(),
        at: pt(203.2, 0.0),
        aside: pt(50.8, 0.0),
        ..own[0].clone()
    };
    scene.objects = inside.chain([block, beside]).collect();
    scene.picks = vec![
        (PickId(1), pick(PickKind::Instance, "b.r1")),
        (PickId(2), pick(PickKind::Instance, "b.c1")),
        (PickId(3), pick(PickKind::Pin, "b.r1.b")),
        (PickId(4), pick(PickKind::Port, "b.p")),
        (PickId(5), pick(PickKind::Pin, "b.p")),
        (PickId(6), pick(PickKind::Pin, "r9.a")),
        (PickId(7), pick(PickKind::Net, "b.mid")),
    ];
    let cut = Cut {
        min: pt(81.28, -10.16),
        max: pt(101.6, 10.16),
        left: Nm(0),
        right: Nm(50_800_000),
        down: Nm(0),
        up: Nm(0),
    };
    let open = OpenSheet {
        sheet: "b".to_owned(),
        at: shift,
        min: pt(91.44, -20.32),
        max: pt(142.24, 20.32),
        cuts: Vec::new(),
        block: Some(SheetBlock {
            component: "Bar".to_owned(),
            file: "src/bar.zap".to_owned(),
        }),
    };
    let nets = NetTable {
        blocks: vec!["b".to_owned()],
        ..NetTable::default()
    };
    let scene = scene
        .with_open(vec![cut], vec![open], vec!["r9".to_owned()])
        .with_nets(nets);
    client.replica.scenes.insert(ViewKey::root_sheet(), scene);
    client
}

/// What is done inside an open block goes into the block's component at the coordinates of its own sheet; what the view
/// has moved aside is written from where its sheet has it.
#[test]
fn an_edit_in_an_open_block_goes_to_its_own_sheet() {
    let mut client = with_open_block();
    let root_sheet = ViewKey::root_sheet();
    let inside = ViewKey::Schematic {
        sheet: "b".to_owned(),
    };
    assert_eq!(client.sheet_at(&root_sheet, pt(101.6, 5.0)), inside);
    assert_eq!(client.sheet_at(&root_sheet, pt(0.0, 0.0)), root_sheet);
    assert_eq!(client.next_name("c"), "c2", "`c1` is taken in the block");

    let placed = |instance: ObjectPath, x_nm: i64, y_nm: i64| Operation::SetSymbolPlacement {
        instance,
        x_nm,
        y_nm,
        rot_udeg: None,
        mirror: false,
    };
    for (path, wanted) in [
        ("b.c1", placed(bar("c1"), 12_700_000, 5_080_000)),
        ("r9", placed(root("r9"), 154_940_000, 5_080_000)),
        ("b", placed(root("b"), 83_820_000, 5_080_000)),
    ] {
        assert!(client.begin_drag(&root_sheet, path));
        client.drag_to(Nm(2_540_000), Nm(5_080_000));
        client.end_drag().unwrap().unwrap();
        assert_eq!(last_ops(&client), vec![wanted], "{path}");
    }

    let resistor = |name: &str| PlaceDraft {
        component: "Resistor".to_owned(),
        name: name.to_owned(),
        args: Vec::new(),
    };
    client.begin_place(resistor("r5"));
    client.place_at(&root_sheet, pt(106.68, 5.08)).unwrap().unwrap();
    assert_eq!(last_ops(&client)[1], placed(bar("r5"), 5_080_000, 5_080_000));
    assert!(client.view.selection.contains("b.r5"));
    client.begin_place(resistor("r5"));
    client.place_at(&root_sheet, pt(203.2, 5.08)).unwrap().unwrap();
    assert_eq!(last_ops(&client)[1], placed(root("r5"), 152_400_000, 5_080_000));

    client.view.selection = ["b.c1".to_owned(), "r9".to_owned()].into();
    client.delete_selection(&root_sheet).unwrap().unwrap();
    let removed = |instance| Operation::RemoveInstance { instance };
    assert_eq!(last_ops(&client), vec![removed(bar("c1")), removed(root("r9"))]);

    // A net has one name on both sheets: the sheet that was clicked says where the edit goes.
    client.label(&inside, "b.mid", "output").unwrap().unwrap();
    assert!(
        matches!(&last_ops(&client)[0], Operation::SetLabel { in_component, target, .. }
            if in_component.as_deref() == Some("Bar") && target == "mid")
    );
    client.mark_nc(&root_sheet, "b.r1.b").unwrap().unwrap();
    assert!(
        matches!(&last_ops(&client)[0], Operation::Connect { a, in_component, .. }
            if in_component.as_deref() == Some("Bar") && a == "r1.b")
    );
}

/// A wire stays on one sheet. The port of an open block is a pin outside and a port inside, and ends a wire on either.
#[test]
fn a_wire_does_not_cross_the_wall_of_an_open_block() {
    let mut client = with_open_block();
    let view = ViewKey::root_sheet();
    client.set_tool(Tool::Wire);
    let (inner, outer) = (pick(PickKind::Pin, "b.r1.b"), pick(PickKind::Pin, "r9.a"));
    client.wire_click(&view, Some(&outer), pt(203.2, 0.0)).unwrap();
    assert!(
        client
            .wire_click(&view, Some(&inner), pt(106.68, 0.0))
            .unwrap()
            .is_none()
    );
    assert_eq!(client.wire_draft().unwrap().sheet, view, "the wire waits");
    client
        .wire_click(&view, Some(&pick(PickKind::Pin, "b.p")), pt(142.24, 0.0))
        .unwrap()
        .unwrap();
    let connect = |a: &str, b: &str, component: &str| Operation::Connect {
        a: a.to_owned(),
        b: b.to_owned(),
        in_component: Some(component.to_owned()),
    };
    assert_eq!(last_ops(&client), vec![connect("r9.a", "b.p", "Main")]);

    client.wire_click(&view, Some(&inner), pt(106.68, 0.0)).unwrap();
    client.wire_click(&view, None, pt(109.22, 5.08)).unwrap();
    client
        .wire_click(&view, Some(&pick(PickKind::Port, "b.p")), pt(139.7, 5.08))
        .unwrap()
        .unwrap();
    let ops = last_ops(&client);
    assert_eq!(ops[0], connect("r1.b", "p", "Bar"));
    assert!(
        matches!(&ops[1], Operation::SetWire { via_nm, .. } if via_nm.iter().all(|(x, _)| *x < 50_000_000)),
        "in the coordinates of the block's sheet: {ops:?}"
    );
}

/// Opening and closing is one `expand` in the component that has the block.
#[test]
fn a_block_is_opened_and_closed_by_one_fact() {
    let mut client = with_open_block();
    let view = ViewKey::root_sheet();
    assert!(
        client.expand(&view, "b", Some(true)).unwrap().is_none(),
        "it is open"
    );
    assert!(
        client.expand(&view, "b.r1", None).unwrap().is_none(),
        "a part has no sheet"
    );
    client.expand(&view, "b", None).unwrap().unwrap();
    let main = || Some("Main".to_owned());
    let removed = Operation::RemoveFact {
        in_component: main(),
        fact: "schematic::expand@b".to_owned(),
    };
    assert_eq!(last_ops(&client), vec![removed]);

    let mut scene = client.replica.scenes[&view].clone();
    scene.objects.iter_mut().for_each(|o| o.open = false);
    client.replica.scenes.insert(view.clone(), scene);
    client.expand(&view, "b", None).unwrap().unwrap();
    let stated = Operation::SetFact {
        in_component: main(),
        facet: Some("schematic".to_owned()),
        statement: "expand(b)".to_owned(),
    };
    assert_eq!(last_ops(&client), vec![stated]);
}
