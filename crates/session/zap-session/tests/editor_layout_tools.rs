// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The operations and queries behind the board's layout tools, end to end on the divider example: an
//! operation writes the layout file, the design elaborates again, and the board follows (constraints
//! solved, a track with a via laid, a zone poured); the layout query shows what the tools edit; undo
//! restores the text.

use zap_protocol::op::{Area, Axis, Compare, LayoutStatement, Operation, Side};
use zap_protocol::query::{LayoutInfo, RouteEnd, RouteProposal};
use zap_protocol::{
    Answer, Apply, ClientMessage, Hello, Query, QueryResult, Reply, Request, RequestId, Role, ServerMessage,
    Subscription, ViewKey,
};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const MAIN: &str = include_str!("../../../../examples/divider/src/main.zap");
/// The parts lie; the tools do the rest.
const PCB: &str = "place(r_top, at: (0mm, 0mm))\nplace(r_bottom, at: (10mm, 0mm))\n";
/// What `at` does not state is open, and the solver places it.
const OPEN: &str = "place(r_top, at: (0mm, 0mm))\n";
/// Both have a position that the tools rewrite.
const STATED: &str = "place(r_top, at: (0mm, 0mm))\nplace(r_bottom, at: (10mm, 3mm), rot: 90deg)\n";
const WRITER: ClientId = ClientId(1);

struct Harness {
    editor: Editor,
    next: u64,
}

impl Harness {
    fn new() -> Harness {
        Harness::with(PCB)
    }

    fn with(pcb: &str) -> Harness {
        let files = ProjectFiles {
            name: "divider".to_owned(),
            root: "src/main.zap".to_owned(),
            files: vec![
                (
                    "zap.toml".to_owned(),
                    "[package]\nname = \"divider\"\n".to_owned(),
                ),
                ("src/main.zap".to_owned(), MAIN.to_owned()),
                ("src/main.pcb.zap".to_owned(), pcb.to_owned()),
            ],
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        };
        let mut h = Harness {
            editor: Editor::open(files).unwrap(),
            next: 100,
        };
        h.editor.handle(Input::Connect(WRITER, Authority::Owner));
        h.send(Request::Hello(Hello::new("hand", Role::Writer)));
        h.send(Request::Subscribe(Subscription::all(vec![ViewKey::Board])));
        h
    }

    fn send(&mut self, request: Request) -> Vec<ServerMessage> {
        self.next += 1;
        let message = ClientMessage {
            id: RequestId(self.next),
            request,
        };
        self.editor
            .handle(Input::Message(WRITER, message))
            .into_iter()
            .filter_map(|o| match o {
                Output::Send(c, m) if c == WRITER => Some(m),
                _ => None,
            })
            .collect()
    }

    fn apply(&mut self, ops: Vec<Operation>) {
        let reply = self
            .send(Request::Apply(Apply::new(ops)))
            .into_iter()
            .find_map(|m| match m {
                ServerMessage::Reply { reply, .. } => Some(reply),
                _ => None,
            })
            .unwrap();
        assert!(matches!(reply, Reply::Done { .. }), "{reply:?}");
        // The board settles (the adapter's worker in the editor server); the tools work on it.
        self.editor.settle();
    }

    fn query(&mut self, query: Query) -> QueryResult {
        self.send(Request::Query(query))
            .into_iter()
            .find_map(|m| match m {
                ServerMessage::Answer { answer, .. } => Some(Answer::clone(&answer).result),
                _ => None,
            })
            .unwrap()
    }

    fn layout(&mut self) -> LayoutInfo {
        match self.query(Query::Layout) {
            QueryResult::Layout(info) => *info,
            other => panic!("{other:?}"),
        }
    }

    fn pcb(&self) -> String {
        self.editor.text("src/main.pcb.zap").unwrap()
    }

    /// Where the board puts a part.
    fn at(&self, path: &str) -> (i64, i64) {
        let scene = self.editor.scene(&ViewKey::Board).unwrap();
        let o = scene.objects.iter().find(|o| o.path == path).unwrap();
        (o.at.x.0, o.at.y.0)
    }
}

fn set(statement: LayoutStatement) -> Operation {
    Operation::SetLayout {
        in_component: Some("Main".into()),
        replace: None,
        statement,
    }
}

#[test]
fn constraints_written_by_the_tools_move_the_parts() {
    for pcb in [OPEN, STATED] {
        constraints_move_the_parts(pcb);
    }
}

/// The relation and the positions it changes are one edit: one undo takes both back.
#[test]
fn a_relation_and_the_positions_it_rewrites_are_one_step() {
    let mut h = Harness::with(STATED);
    h.apply(vec![set(LayoutStatement::Pattern {
        parts: vec!["r_top".into(), "r_bottom".into()],
        column: true,
        pitch_nm: 4_000_000,
    })]);
    let row = "place(r_top, at: (0mm, 0mm))\nplace(r_bottom, at: (0mm, -4mm), rot: 90deg)\n\
               align([r_top, r_bottom], shape: column, pitch: 4mm)\n";
    assert_eq!(h.pcb(), row);
    assert_eq!(h.at("r_bottom"), (0, -4_000_000));
    h.send(Request::Undo);
    assert_eq!(h.pcb(), STATED);
    h.send(Request::Redo);
    assert_eq!(h.pcb(), row);
}

fn constraints_move_the_parts(pcb: &str) {
    let mut h = Harness::with(pcb);
    h.apply(vec![set(LayoutStatement::Align {
        axis: Axis::Y,
        anchors: vec!["r_top".into(), "r_bottom".into()],
    })]);
    assert!(
        h.pcb().contains("\nalign([r_top, r_bottom], axis: x)\n"),
        "{}",
        h.pcb()
    );
    assert_eq!(h.at("r_top").1, h.at("r_bottom").1);
    // A distance the inspector edits: written, solved, shown with its value.
    h.apply(vec![set(LayoutStatement::Dist {
        axis: Some(Axis::X),
        a: "r_top".into(),
        b: "r_bottom".into(),
        compare: Compare::Exactly,
        value_nm: 6_000_000,
    })]);
    let dx = h.at("r_bottom").0 - h.at("r_top").0;
    assert!((dx - 6_000_000).abs() < 10_000, "{dx}");
    let info = h.layout();
    let kinds: Vec<&str> = info.statements.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds, ["align", "dist"]);
    let dist = &info.statements[1];
    assert_eq!(dist.text, "dist_x(r_top, r_bottom, eq: 6mm)");
    assert_eq!(dist.value_nm, Some(6_000_000));
    assert_eq!(dist.points.len(), 2);
    assert!(!dist.conflict);
    assert_eq!(dist.file.as_deref(), Some("src/main.pcb.zap"));
    // Undo takes the statement back out of the file.
    let before = h.pcb();
    h.send(Request::Undo);
    assert!(!h.pcb().contains("dist_x"));
    h.send(Request::Redo);
    assert_eq!(h.pcb(), before);
}

#[test]
fn a_routed_track_with_a_via_and_a_zone() {
    let mut h = Harness::new();
    // The router proposes a way from a pad to a point; the tool writes its corners as nodes.
    let QueryResult::Route(RouteProposal {
        points, net, error, ..
    }) = h.query(Query::Route {
        from: RouteEnd::Pin {
            path: "r_top.b".into(),
        },
        to: RouteEnd::Point {
            x_nm: 5_000_000,
            y_nm: 4_000_000,
        },
        layer: "top".into(),
        net: None,
        width_nm: None,
    })
    else {
        panic!("route")
    };
    assert_eq!(error, None);
    assert_eq!(net.as_deref(), Some("vout"));
    assert!(points.len() >= 2);
    assert_eq!(points.last(), Some(&(5_000_000, 4_000_000)));
    h.apply(vec![Operation::AddTrack {
        in_component: Some("Main".into()),
        name: "t1".into(),
        from: "r_top.b".into(),
        to: "r_bottom.a".into(),
        vertices_nm: vec![
            (2_000_000, 4_000_000),
            (5_000_000, 4_000_000),
            (8_000_000, 4_000_000),
        ],
        width_nm: Some(250_000),
        layer: None,
        vias: vec![1],
    }]);
    assert!(
        h.pcb().contains(
            "let t1 = track([r_top.b, r_bottom.a], width: 0.25mm, path: [node(id: \"n1\", at: (2mm, 4mm)), \
             via(id: \"v2\", at: (5mm, 4mm)), node(id: \"n3\", at: (8mm, 4mm))])"
        ),
        "{}",
        h.pcb()
    );
    h.apply(vec![set(LayoutStatement::Zone {
        net: "gnd".into(),
        side: Side::Bottom,
        area: Area::Board { margin_nm: 0 },
        clearance_nm: Some(300_000),
    })]);
    let info = h.layout();
    let track = info.tracks.iter().find(|t| t.name == "t1").unwrap();
    assert_eq!(track.net.as_deref(), Some("vout"));
    let nodes: Vec<(&str, bool, bool)> = track
        .nodes
        .iter()
        .map(|n| (n.name.as_str(), n.pad, n.via))
        .collect();
    assert_eq!(
        nodes,
        [
            ("r_top.b", true, false),
            ("n1", false, false),
            ("v2", false, true),
            ("n3", false, false),
            ("r_bottom.a", true, false)
        ]
    );
    assert_eq!(track.nodes[2].at, Some((5_000_000, 4_000_000)));
    let zone = info.statements.iter().find(|s| s.kind == "zone").unwrap();
    assert_eq!(zone.text, "zone(gnd, on: bottom, clearance: 0.3mm)");
    assert!(zone.points.len() >= 4);
    // Dragging a node writes its new position.
    h.apply(vec![Operation::SetTrackNode {
        in_component: Some("Main".into()),
        track: "t1".into(),
        node: "n3".into(),
        x_nm: 8_000_000,
        y_nm: 5_000_000,
    }]);
    assert!(h.pcb().contains("node(id: \"n3\", at: (8mm, 5mm))"));
    assert_eq!(h.layout().tracks[0].nodes[3].at, Some((8_000_000, 5_000_000)));
}
