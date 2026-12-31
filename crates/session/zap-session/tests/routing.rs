// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The routing tools end to end: a drag is asked for as a window or an agent asks for it, its operations are applied, and
//! the source and the board are looked at.

use std::path::Path;
use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::{CopperGeometry, LaidBy};
use zap_protocol::op::{Operation, PathItem};
use zap_protocol::query::RouteEnd;
use zap_protocol::routing::{
    LobeShape, PreviewVia, RouteLeg, RouteMode, RoutePreview, RouteStatus, RouteTool,
};
use zap_protocol::{
    Apply, Change, ClientMessage, EditText, FileChange, Hello, Query, QueryResult, Reply, Request, RequestId,
    Role, ServerMessage, Subscription, TextRange, ViewKey,
};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;
use zap_solvers::route::dist_sq_point_segment;

const WRITER: ClientId = ClientId(1);
const MM: i64 = 1_000_000;

struct Bench {
    editor: Editor,
    next: u64,
    pcb: &'static str,
}

fn read(dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = format!("{prefix}{}", path.file_name().unwrap().to_string_lossy());
        if path.is_dir() {
            read(&path, &format!("{name}/"), out);
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            out.push((name, text));
        }
    }
}

const MAIN: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  net a
  net b
  net c
  net d
  net e
  net f
  let r = Resistor(value: 1kΩ) { a: a, b: d }
  let s = Resistor(value: 1kΩ) { a: a, b: e }
  let t = Resistor(value: 1kΩ) { a: b, b: f }
  let u = Resistor(value: 1kΩ) { a: b, b: c }
}
";

/// A target, so that the design rules speak.
const CONTEXTS: &str = "\
use std::build::*
use std::production::*
use std::fab::JlcpcbStandard2L
use ./main::Main

context Default {
  root: Main()
  target: JlcpcbStandard2L
}
";

/// Two tracks above each other between parts at the left and the right; `low` hangs on `u` at its end.
const PCB: &str = "\
board_outline(rect(40mm, 30mm, at: (20mm, 15mm)))
place(r, at: (5mm, 10mm), rot: 180deg)
place(s, at: (35mm, 10mm))
place(t, at: (5mm, 20mm), rot: 180deg)
place(u, at: (35mm, 20mm))

// The lower one.
let low = track([r.a, s.a], width: 0.2mm, clearance: 0.2mm, path: [
  node(id: \"n1\", at: (10mm, 10mm)), // where it bends
  node(id: \"n2\", at: (12mm, 12mm)),
  node(id: \"tap\", at: (28mm, 12mm)),
  node(id: \"n4\", at: rel(s.a, (-2mm, 0mm))),
])
let high = track([t.a, u.a], width: 0.2mm, clearance: 0.2mm, path: [
  node(id: \"h1\", at: (10mm, 13mm)),
  node(id: \"h2\", at: (20mm, 13mm)),
  node(id: \"h3\", at: (30mm, 13mm)),
])
";

impl Bench {
    fn of(files: Vec<(String, String)>, root: &str, pcb: &'static str) -> Bench {
        let files = ProjectFiles {
            name: "bench".to_owned(),
            root: root.to_owned(),
            files,
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        };
        let mut bench = Bench {
            editor: Editor::open(files).unwrap(),
            next: 0,
            pcb,
        };
        bench.editor.handle(Input::Connect(WRITER, Authority::Owner));
        bench.send(Request::Hello(Hello::new("hand", Role::Writer)));
        bench.send(Request::Subscribe(Subscription::all(vec![ViewKey::Board])));
        bench.editor.settle();
        bench
    }

    fn small(pcb: &str) -> Bench {
        Bench::with(CONTEXTS, MAIN, pcb)
    }

    fn with(contexts: &str, main: &str, pcb: &str) -> Bench {
        let files = [
            (
                "zap.toml",
                "default_context = \"Default\"\n[package]\nname = \"bench\"\n",
            ),
            ("src/contexts.zap", contexts),
            ("src/main.zap", main),
            ("src/main.pcb.zap", pcb),
        ];
        let files = files.map(|(p, t)| (p.to_owned(), t.to_owned())).to_vec();
        Bench::of(files, "src/main.zap", "src/main.pcb.zap")
    }

    fn sensor_node() -> Bench {
        let mut files = Vec::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
        read(&dir, "", &mut files);
        Bench::of(files, "src/main.zap", "src/main.pcb.zap")
    }

    fn send(&mut self, request: Request) -> Vec<ServerMessage> {
        self.next += 1;
        let message = ClientMessage {
            id: RequestId(self.next),
            request,
        };
        let out = self.editor.handle(Input::Message(WRITER, message)).into_iter();
        out.filter_map(|o| match o {
            Output::Send(c, m) if c == WRITER => Some(m),
            _ => None,
        })
        .collect()
    }

    fn done(&mut self, request: Request) {
        let sent = self.send(request).into_iter();
        let mut replies = sent.filter_map(|m| match m {
            ServerMessage::Reply { reply, .. } => Some(reply),
            _ => None,
        });
        let reply = replies.next().unwrap();
        assert!(matches!(reply, Reply::Done { .. }), "{reply:?}");
        self.editor.settle();
    }

    fn apply(&mut self, preview: &RoutePreview) {
        self.done(Request::Apply(Apply::new(preview.ops.clone())));
    }

    fn drag(&mut self, query: Query) -> RoutePreview {
        let sent = self.send(Request::Query(query)).into_iter();
        let mut answers = sent.filter_map(|m| match m {
            ServerMessage::Answer { answer, .. } => Some(answer.result.clone()),
            _ => None,
        });
        match answers.next() {
            Some(QueryResult::RouteDrag(preview)) => *preview,
            other => panic!("{other:?}"),
        }
    }

    fn text(&self) -> String {
        self.editor.text(self.pcb).unwrap()
    }

    /// The lines of the layout file that are not the same as in `before`: `-` gone, `+` new.
    fn changed(&self, before: &str) -> String {
        let after = self.text();
        let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
        let gone = old.iter().filter(|l| !new.contains(l)).map(|l| format!("-{l}\n"));
        let come = new.iter().filter(|l| !old.contains(l)).map(|l| format!("+{l}\n"));
        gone.chain(come).collect()
    }
}

/// A question about a drag, with nothing said but the tool.
fn ask(tool: RouteTool) -> Query {
    Query::RouteDrag {
        tool,
        from: None,
        to: None,
        legs: None,
        layer: None,
        mode: None,
        flip: None,
        width_nm: None,
        gap_nm: None,
        via_nm: None,
        drill_nm: None,
        names: None,
        length_nm: None,
        tolerance_nm: None,
        shape: None,
        amplitude_nm: None,
        spacing_nm: None,
        finish: Some(true),
    }
}

fn at(x: f64, y: f64) -> RouteEnd {
    #[allow(clippy::cast_possible_truncation)]
    let nm = |v: f64| (v * 1e6).round() as i64;
    RouteEnd::Point {
        x_nm: nm(x),
        y_nm: nm(y),
    }
}

fn pin(path: &str) -> RouteEnd {
    RouteEnd::Pin {
        path: path.to_owned(),
    }
}

fn with(mut query: Query, starts: Vec<RouteEnd>, goal: Option<RouteEnd>) -> Query {
    if let Query::RouteDrag { from, to, .. } = &mut query {
        *from = Some(starts);
        *to = goal;
    }
    query
}

fn drag(from: RouteEnd, to: RouteEnd) -> Query {
    with(ask(RouteTool::Drag), vec![from], Some(to))
}

#[test]
fn a_drag_rewrites_the_stretch_between_two_ids() {
    let mut b = Bench::small(PCB);
    let before = b.text();
    // The straight piece from `n2` to `tap`, down.
    let preview = b.drag(drag(at(20.0, 12.0), at(20.0, 11.0)));
    assert_eq!(preview.status, RouteStatus::Reached, "{preview:?}");
    assert_eq!(preview.tracks, ["low"]);
    assert!(preview.automatic.is_empty());
    let [
        Operation::SetTrackPath {
            track,
            after,
            before: until,
            items,
            ..
        },
    ] = preview.ops.as_slice()
    else {
        panic!("{:?}", preview.ops);
    };
    assert_eq!(
        (track.as_str(), after.as_deref(), until.as_deref()),
        ("low", Some("n1"), Some("n4"))
    );
    let ids: Vec<_> = items
        .iter()
        .map(|i| match i {
            PathItem::Node { id, .. } => id.clone().unwrap(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ids, ["n2", "tap"]);
    b.apply(&preview);
    let changed = b.changed(&before);
    assert!(
        !changed.contains("n1") && !changed.contains("n4") && !changed.contains("high"),
        "{changed}"
    );
    b.done(Request::Undo);
    assert_eq!(b.text(), before);
}

#[test]
fn a_node_that_a_statement_names_stays() {
    let relation = "let branch = track([low.tap, r.b], on: bottom, width: 0.2mm)\n";
    let mut b = Bench::small(&format!("{PCB}{relation}"));
    let before = b.text();
    let preview = b.drag(drag(at(20.0, 12.0), at(20.0, 11.0)));
    assert_ne!(preview.status, RouteStatus::Blocked, "{preview:?}");
    b.apply(&preview);
    let after = b.text();
    assert!(after.contains("node(id: \"tap\", at: (28mm, 12mm))"), "{after}");
    // The router's copper of the branch may move, not where it starts.
    assert!(
        after.contains("let branch = track([low.tap, r.b]"),
        "{}",
        b.changed(&before)
    );
}

#[test]
fn a_shove_writes_the_tracks_it_moves_and_undo_brings_them_back() {
    let mut b = Bench::small(PCB);
    let before = b.text();
    // `low` goes up into `high`, which gives way.
    let preview = b.drag(drag(at(20.0, 12.0), at(20.0, 13.2)));
    assert_eq!(preview.status, RouteStatus::Reached, "{preview:?}");
    assert_eq!(preview.tracks, ["high", "low"]);
    b.apply(&preview);
    let changed = b.changed(&before);
    assert!(changed.contains("h2") && !changed.contains("place("), "{changed}");
    b.done(Request::Undo);
    assert_eq!(b.text(), before);
    // Going around leaves the other alone.
    let mut around = drag(at(20.0, 12.0), at(20.0, 12.8));
    if let Query::RouteDrag { mode, .. } = &mut around {
        *mode = Some(RouteMode::Walkaround);
    }
    let preview = b.drag(around);
    assert_eq!(preview.tracks, ["low"], "{preview:?}");
}

#[test]
fn a_line_goes_through_the_vias_that_the_stackup_allows() {
    let contexts = CONTEXTS.replace("JlcpcbStandard2L", "JlcpcbHdi");
    let main = MAIN.replace(
        "use std::electrical::Net",
        "use std::electrical::Net\nuse std::layers::*",
    );
    let pcb = format!("stackup_region(Hdi6(), area: rect(40mm, 30mm, at: (20mm, 15mm)))\n{PCB}");
    let mut b = Bench::with(&contexts, &main, &pcb);
    let through = |to: &str, kind: Option<&str>| {
        let mut query = with(ask(RouteTool::Route), vec![pin("r.b")], Some(at(20.0, 5.0)));
        if let Query::RouteDrag { legs, .. } = &mut query {
            *legs = Some(vec![RouteLeg {
                x_nm: 10 * MM,
                y_nm: 6 * MM,
                via_to: Some(to.to_owned()),
                via_kind: kind.map(str::to_owned),
            }]);
        }
        query
    };
    // Where the line ends, every layer is offered with the holes that lead there.
    let preview = b.drag(with(ask(RouteTool::Route), vec![pin("r.b")], Some(at(10.0, 6.0))));
    let offers = |to: &str| -> Vec<(&str, &str)> {
        let there = preview.changes.iter().filter(|c| c.to == to);
        there.map(|c| (c.kind.as_str(), c.span.1.as_str())).collect()
    };
    assert_eq!(
        offers("inner(1)"),
        [("through", "bottom"), ("micro", "inner(1)")],
        "{preview:?}"
    );
    assert_eq!(offers("bottom"), [("through", "bottom")], "{preview:?}");

    let refused = b.drag(through("bottom", Some("micro")));
    assert!(refused.error.is_some_and(|e| e.contains("no micro via")));
    let preview = b.drag(through("inner(1)", Some("micro")));
    assert_eq!(preview.status, RouteStatus::Reached, "{preview:?}");
    assert_eq!(preview.layer.as_deref(), Some("inner(1)"));
    let errors: Vec<_> = preview.markers.iter().filter(|m| m.is_error).collect();
    assert!(errors.is_empty(), "{errors:?}");
    b.apply(&preview);
    let text = b.text();
    assert!(text.contains("span: (top, inner(1)), kind: micro)"), "{text}");
    // Written, it is the same copper: dragged on, the via keeps what it says.
    let preview = b.drag(drag(at(15.0, 5.0), at(15.0, 4.0)));
    b.apply(&preview);
    assert!(b.text().contains("kind: micro"), "{}", b.text());
}

#[test]
fn a_line_is_drawn_through_a_via_and_from_another_line() {
    let mut b = Bench::small(PCB);
    let mut query = with(ask(RouteTool::Route), vec![pin("r.b")], Some(at(20.0, 5.0)));
    if let Query::RouteDrag { legs, .. } = &mut query {
        *legs = Some(vec![RouteLeg {
            x_nm: 10 * MM,
            y_nm: 6 * MM,
            via_to: Some("bottom".to_owned()),
            via_kind: None,
        }]);
    }
    let preview = b.drag(query);
    assert_eq!(preview.status, RouteStatus::Reached, "{preview:?}");
    assert_eq!(preview.vias.len(), 1);
    assert_eq!(preview.layer.as_deref(), Some("bottom"));
    assert_eq!(
        preview.changes.iter().map(|c| c.to.as_str()).collect::<Vec<_>>(),
        ["top"]
    );
    b.apply(&preview);
    let text = b.text();
    assert!(text.contains("let d_track_1 = track([r.b]"), "{text}");
    assert!(text.contains("via(id: "), "{text}");

    // From the middle of `low`: the place gets an id, the new track starts there.
    let preview = b.drag(with(
        ask(RouteTool::Route),
        vec![at(20.0, 12.0)],
        Some(at(20.0, 9.0)),
    ));
    assert_eq!(preview.status, RouteStatus::Reached, "{preview:?}");
    b.apply(&preview);
    let text = b.text();
    assert!(text.contains("junction(id: \"j1\", at: (20mm, 12mm))"), "{text}");
    assert!(text.contains("track([low.j1]"), "{text}");
}

#[test]
fn tracks_get_lobes_by_a_statement_and_their_nodes_stay() {
    let mut b = Bench::small(PCB);
    let before = b.text();
    let mut query = ask(RouteTool::Tune);
    if let Query::RouteDrag {
        names,
        length_nm,
        shape,
        ..
    } = &mut query
    {
        *names = Some(vec!["high".to_owned()]);
        *length_nm = Some(45 * MM);
        *shape = Some(LobeShape::Trombone);
    }
    let preview = b.drag(query.clone());
    assert_eq!(preview.status, RouteStatus::Reached, "{preview:?}");
    assert!(preview.lengths[0].met && (preview.lengths[0].length_nm - 45 * MM).abs() <= 100_000);
    b.apply(&preview);
    let changed = b.changed(&before);
    assert!(changed.starts_with("+tune(high, to: 45mm"), "{changed}");
    // Another length replaces the statement.
    if let Query::RouteDrag { length_nm, .. } = &mut query {
        *length_nm = Some(43 * MM);
    }
    let preview = b.drag(query);
    b.apply(&preview);
    let changed = b.changed(&before);
    assert!(
        changed.starts_with("+tune(high, to: 43mm") && changed.lines().count() == 1,
        "{changed}"
    );
}

/// The arcs of `bend_radius` are made from the nodes on every build, so none of their points becomes a node.
#[test]
fn a_track_with_round_corners_is_edited_by_its_nodes() {
    let edit = |pcb: &str| {
        let mut b = Bench::small(pcb);
        let before = b.text();
        let preview = b.drag(drag(at(20.0, 12.0), at(20.0, 11.0)));
        b.apply(&preview);
        b.changed(&before)
    };
    let sharp = edit(PCB);
    assert!(sharp.contains("n2"), "{sharp}");
    assert_eq!(edit(&format!("{PCB}bend_radius(low, min: 0.5mm)\n")), sharp);
}

#[test]
fn gloss_straightens_a_track() {
    let crooked = PCB.replace("(20mm, 13mm)", "(20mm, 15mm)");
    let mut b = Bench::small(&crooked);
    let before = b.text();
    let mut query = ask(RouteTool::Gloss);
    if let Query::RouteDrag { names, .. } = &mut query {
        *names = Some(vec!["high".to_owned()]);
    }
    let preview = b.drag(query);
    assert_eq!(preview.tracks, ["high"], "{preview:?}");
    b.apply(&preview);
    let changed = b.changed(&before);
    assert!(changed.contains('h') && !changed.contains("low"), "{changed}");
}

#[test]
fn two_lines_are_drawn_side_by_side() {
    let mut b = Bench::small(PCB);
    let preview = b.drag(with(
        ask(RouteTool::MultiRoute),
        vec![pin("r.b"), pin("t.b")],
        Some(at(2.0, 26.0)),
    ));
    assert_ne!(preview.status, RouteStatus::Blocked, "{preview:?}");
    assert_eq!(preview.lines.len(), 2);
    b.apply(&preview);
    let text = b.text();
    assert!(text.contains("bundle([") && text.contains("d_track_1"), "{text}");
}

#[test]
fn a_line_through_another_is_marked() {
    let mut b = Bench::small(PCB);
    let mut query = drag(at(20.0, 12.0), at(20.0, 13.2));
    if let Query::RouteDrag { mode, finish, .. } = &mut query {
        *mode = Some(RouteMode::Highlight);
        *finish = None;
    }
    let preview = b.drag(query);
    assert_eq!(preview.tracks, ["low"]);
    assert!(preview.ops.is_empty());
    assert!(
        preview
            .markers
            .iter()
            .any(|m| m.code == "drc.short" && m.is_error),
        "{:?}",
        preview.markers
    );
    // Shoved aside there is nothing to say.
    let preview = b.drag(drag(at(20.0, 12.0), at(20.0, 13.2)));
    assert!(preview.markers.is_empty(), "{:?}", preview.markers);
}

#[test]
fn a_drag_goes_over_generated_copper_which_then_makes_way() {
    let stitched = format!(
        "{PCB}zone(d, on: top)\nzone(d, on: bottom)\n\
             stitching(d, at: grid(pitch: (4mm, 4mm), n: (2, 1), origin: (20mm, 10.5mm)))\n"
    );
    let mut b = Bench::small(&stitched);
    let generated = |b: &Bench| -> Vec<Point2> {
        let build = b.editor.build().unwrap();
        let vias = build.layout().board.vias.iter();
        vias.filter(|v| v.by.is_generated()).map(|v| v.at).collect()
    };
    let [first, second] = [20_000_000, 24_000_000].map(|x| Point2::new(Nm(x), Nm(10_500_000)));
    assert_eq!(generated(&b), [first, second]);
    let preview = b.drag(drag(at(20.0, 12.0), at(20.0, 10.5)));
    assert_eq!(preview.status, RouteStatus::Reached, "{preview:?}");
    assert!(preview.markers.is_empty(), "{:?}", preview.markers);
    b.apply(&preview);
    assert!(!generated(&b).contains(&first));
    assert_eq!(errors(&mut b), Vec::<String>::new());
}
#[test]
fn copper_by_rule_stays_and_says_which_statement_made_it() {
    let ruled = format!(
        "{PCB}zone(d, on: top)\nzone(d, on: bottom)\nteardrops(all)\n\
         via_fence(high, net: d, pitch: 2mm, offset: 1mm)\n\
         stitching(d, at: grid(pitch: (4mm, 4mm), n: (2, 1), origin: (20mm, 5mm)))\n"
    );
    let mut b = Bench::small(&ruled);
    let line = |what: &str| ruled.lines().position(|l| l.starts_with(what)).unwrap() + 1;
    let layout = Arc::clone(b.editor.build().unwrap().layout());
    let board = &layout.board;
    let made = |y: std::ops::Range<i64>| {
        let mut vias = board.vias.iter().filter(|v| v.by.is_generated());
        vias.find(|v| y.contains(&(v.at.y.0 / MM))).unwrap().at
    };
    // Farther from its track than that is taken: nearer, the track is dragged and the teardrop follows.
    let tracks = board.copper.iter().filter_map(|c| match &c.geometry {
        CopperGeometry::Track { points, width } => Some((points, width.0 / 2 + 160_000)),
        _ => None,
    });
    let tracks: Vec<_> = tracks.collect();
    let is_beside = |p: &Point2| {
        let near = |(points, reach): &(&Vec<Point2>, i64)| {
            let mut legs = points.windows(2);
            legs.any(|w| dist_sq_point_segment(*p, w[0], w[1]) <= i128::from(*reach).pow(2))
        };
        !tracks.iter().any(near)
    };
    let drop = board.copper.iter().find_map(|c| match &c.geometry {
        CopperGeometry::Area(shape) if c.by.is_generated() => {
            let b = shape.bbox()?;
            let places = (b.min.x.0..b.max.x.0).step_by(20_000).flat_map(|x| {
                let ys = (b.min.y.0..b.max.y.0).step_by(20_000);
                ys.map(move |y| Point2::new(Nm(x), Nm(y)))
            });
            let mut on = places.filter(|p| shape.contains(*p));
            on.find(is_beside)
        }
        _ => None,
    });
    let to = |p: Point2| RouteEnd::Point {
        x_nm: p.x.0,
        y_nm: p.y.0,
    };
    let before = b.text();
    for (at, what, statement) in [
        (made(13..15), "made by the fence", "via_fence("),
        (made(4..6), "made by the stitching", "stitching("),
        (drop.unwrap(), "this teardrop", "teardrops("),
    ] {
        let place = format!("`main.pcb.zap:{}`", line(statement));
        let there = to(Point2::new(at.x, Nm(at.y.0 + MM)));
        let mut starts = vec![
            drag(to(at), there.clone()),
            with(ask(RouteTool::Tune), vec![to(at)], None),
        ];
        // A teardrop goes over its pad, and from there a line starts at the pin.
        if statement != "teardrops(" {
            starts.push(with(ask(RouteTool::Route), vec![to(at)], Some(there)));
        }
        for query in starts {
            let preview = b.drag(query);
            let why = preview
                .error
                .unwrap_or_else(|| panic!("{what} at {at:?} is taken: {:?}", preview.lines));
            assert!(why.contains(what) && why.contains(&place), "{why}");
            assert!(preview.ops.is_empty() && preview.lines.is_empty());
        }
    }
    assert_eq!(b.text(), before);
}

/// The errors the project has, by code and message.
fn errors(b: &mut Bench) -> Vec<String> {
    let query = Query::Findings {
        severity: Some("error".to_owned()),
        path: None,
        file: None,
        code: None,
        rendered: None,
        context: None,
    };
    let sent = b.send(Request::Query(query)).into_iter();
    let mut answers = sent.filter_map(|m| match m {
        ServerMessage::Answer { answer, .. } => Some(answer.result.clone()),
        _ => None,
    });
    match answers.next() {
        Some(QueryResult::Findings(list)) => {
            let found = list.findings.iter();
            found.map(|f| format!("{} {}", f.code, f.message)).collect()
        }
        other => panic!("{other:?}"),
    }
}

fn named(tool: RouteTool, tracks: &[&str]) -> Query {
    let mut query = ask(tool);
    if let Query::RouteDrag { names, .. } = &mut query {
        *names = Some(tracks.iter().map(|t| (*t).to_owned()).collect());
    }
    query
}

/// Where a track lies: what lobes on it would replace.
fn course(b: &mut Bench, track: &str) -> Vec<(i64, i64)> {
    let mut query = named(RouteTool::Tune, &[track]);
    if let Query::RouteDrag {
        length_nm, finish, ..
    } = &mut query
    {
        *length_nm = Some(500 * MM);
        *finish = None;
    }
    let preview = b.drag(query);
    let line = preview.lines.first().unwrap_or_else(|| panic!("{preview:?}"));
    line.was.clone()
}
/// Every tool on the example, each from the source as it is committed.
#[test]
fn every_tool_works_on_the_sensor_node() {
    let mut b = Bench::sensor_node();
    let before = b.text();
    let known = errors(&mut b);
    let mut tune = named(RouteTool::Tune, &["bus.scl"]);
    if let Query::RouteDrag { length_nm, .. } = &mut tune {
        *length_nm = Some(40 * MM);
    }
    let mut hug = with(ask(RouteTool::Route), vec![pin("r_scl.b")], Some(at(44.0, 24.5)));
    if let Query::RouteDrag { mode, .. } = &mut hug {
        *mode = Some(RouteMode::Hug);
    }
    let steps = [
        (
            "route",
            with(ask(RouteTool::Route), vec![pin("r_sda.b")], Some(at(44.0, 24.0))),
        ),
        ("route hug", hug),
        (
            "multi",
            with(
                ask(RouteTool::MultiRoute),
                vec![pin("r_sda.b"), pin("r_scl.b")],
                Some(at(43.0, 24.0)),
            ),
        ),
        (
            "drag of the router's copper",
            drag(at(38.3, 15.7), at(38.3, 15.2)),
        ),
        ("drag of a track over many pins", {
            let vin = course(&mut b, "vin_track");
            let (a, z) = (vin[0], vin[1]);
            #[allow(clippy::cast_precision_loss)]
            let mid = |a: i64, z: i64| (a + z) as f64 / 2e6;
            let (x, y) = (mid(a.0, z.0), mid(a.1, z.1));
            drag(at(x, y), at(x + 0.4, y + 0.4))
        }),
        ("tune", tune),
        ("gloss", named(RouteTool::Gloss, &["vbus_in_track"])),
    ];
    for (name, query) in steps {
        let preview = b.drag(query);
        assert_eq!(preview.error, None, "{name}");
        // The router's copper may have nothing to smooth.
        if name == "gloss" && preview.lines.is_empty() {
            continue;
        }
        assert!(
            !preview.ops.is_empty() && !preview.lines.is_empty(),
            "{name} does nothing"
        );
        b.apply(&preview);
        let new: Vec<String> = errors(&mut b)
            .into_iter()
            .filter(|e| !known.contains(e))
            .collect();
        assert_eq!(new, Vec::<String>::new(), "{name}");
        b.done(Request::Undo);
        assert_eq!(b.text(), before, "{name}");
    }
}

/// The straight lines of the stated tracks of each net, with the track, the layer and the net.
fn stated_lines(b: &Bench) -> Vec<(String, String, usize, [Point2; 2])> {
    let build = b.editor.build().unwrap();
    let mut out = Vec::new();
    for item in &build.layout().board.copper {
        let (CopperGeometry::Track { points, .. }, LaidBy::Track { path, .. }) = (&item.geometry, &item.by)
        else {
            continue;
        };
        let net = item.net.clone().unwrap_or_default();
        for w in points.windows(2) {
            out.push((net.clone(), path.to_string(), item.layer, [w[0], w[1]]));
        }
    }
    out
}

/// The pairs of tracks of one net with copper over each other for more than a point.
fn doubled(b: &Bench) -> Vec<(String, String)> {
    let lines = stated_lines(b);
    let over = |[a, b]: [Point2; 2], [c, d]: [Point2; 2]| {
        let v = |p: Point2, q: Point2| (i128::from(q.x.0 - p.x.0), i128::from(q.y.0 - p.y.0));
        let (dx, dy) = v(a, b);
        let long = ((dx * dx + dy * dy) as f64).sqrt();
        // How far along the first line, and how far beside it, in nanometres.
        let place = |p: Point2| {
            let (x, y) = v(a, p);
            ((x * dx + y * dy) as f64 / long, (x * dy - y * dx) as f64 / long)
        };
        let ((s, off), (t, other)) = (place(c), place(d));
        let shared = s.max(t).min(long) - s.min(t).max(0.0);
        off.abs() < 10.0 && other.abs() < 10.0 && shared > 1000.0
    };
    let mut out = Vec::new();
    for (i, (net, track, layer, line)) in lines.iter().enumerate() {
        for (n, t, l, other) in &lines[i + 1..] {
            if n == net && t != track && l == layer && over(*line, *other) {
                out.push((track.clone(), t.clone()));
            }
        }
    }
    out
}

/// The findings about nets and ends that hang loose.
fn loose(b: &Bench) -> Vec<String> {
    let found = b.editor.findings().iter();
    let mut out: Vec<String> = found
        .filter(|f| ["drc.unrouted", "drc.dangling", "route.unrouted"].contains(&f.code.as_str()))
        .map(|f| f.message.clone())
        .collect();
    out.sort();
    out
}

#[test]
fn links_that_share_copper_are_written_once() {
    let mut b = Bench::sensor_node();
    let (before, open) = (b.text(), loose(&b));
    let already = doubled(&b);
    let preview = b.drag(drag(pin("r_sda.b"), at(44.0, 24.0)));
    // A pin does not move: what the pointer has hold of there is the copper that ends on it.
    let preview = match preview.ops.is_empty() {
        true => b.drag(drag(at(38.3, 15.7), at(38.3, 15.2))),
        false => preview,
    };
    b.apply(&preview);
    assert_ne!(b.text(), before);
    assert_eq!(doubled(&b), already, "{}", b.changed(&before));
    let new: Vec<String> = loose(&b).into_iter().filter(|m| !open.contains(m)).collect();
    assert_eq!(new, Vec::<String>::new(), "{}", b.changed(&before));
    b.done(Request::Undo);
    assert_eq!(b.text(), before);
}

/// One net over four parts in a row and one aside, all of it left to the router.
const STAR: &str = "\
board_outline(rect(40mm, 30mm, at: (20mm, 15mm)))
place(r, at: (8mm, 15mm), rot: 180deg)
place(s, at: (20mm, 15mm))
place(t, at: (32mm, 15mm))
place(u, at: (26mm, 22mm), rot: 90deg)
route(a, width: 0.2mm)
";

fn star() -> Bench {
    let main = MAIN
        .replace("a: b, b: f", "a: a, b: f")
        .replace("a: b, b: c", "a: a, b: c");
    Bench::with(CONTEXTS, &main, STAR)
}

#[test]
fn every_link_of_a_net_becomes_a_track_and_all_pins_stay_joined() {
    let mut b = star();
    let (before, open) = (b.text(), loose(&b));
    let mut query = named(RouteTool::Tune, &["a"]);
    if let Query::RouteDrag { length_nm, .. } = &mut query {
        *length_nm = Some(60 * MM);
    }
    let preview = b.drag(query);
    assert_eq!(preview.error, None, "{preview:?}");
    b.apply(&preview);
    let changed = b.changed(&before);
    assert!(changed.contains("let a_track_1 = track(["), "{changed}");
    assert_eq!(doubled(&b), Vec::new(), "{changed}");
    let new: Vec<String> = loose(&b).into_iter().filter(|m| !open.contains(m)).collect();
    assert_eq!(new, Vec::<String>::new(), "{changed}");
    b.done(Request::Undo);
    assert_eq!(b.text(), before);
}

/// The background job has the board, so what the router did not reach is a finding of the editor; nothing an edit waits
/// for lays it out.
#[test]
fn a_length_that_is_not_reached_is_a_finding_of_the_editor() {
    let tuned = format!("{PCB}tune(low, to: 10mm)\n");
    let mut b = Bench::small(&tuned);
    let codes = |b: &Bench| -> Vec<String> {
        let found = b.editor.findings().iter().map(|f| f.code.clone());
        found.filter(|c| c.starts_with("route.")).collect()
    };
    assert_eq!(codes(&b), ["route.tune"]);
    let edited = |b: &mut Bench, path: &str, from: &str, to: &str| {
        let source = b.editor.text(path).unwrap();
        let start = source.find(from).unwrap();
        let edit = TextRange {
            start: u32::try_from(start).unwrap(),
            end: u32::try_from(start + from.len()).unwrap(),
            insert: to.to_owned(),
        };
        let files = vec![FileChange {
            path: path.to_owned(),
            change: Change::Edit { edits: vec![edit] },
        }];
        let base = b.editor.revision();
        b.send(Request::EditText(EditText::new(base, files)));
    };
    // Another value leaves the board as it is: only the rules run again, later.
    edited(&mut b, "src/main.zap", "1kΩ", "2kΩ");
    b.editor.take_rules_job();
    let job = b.editor.take_board_job().expect("rules to run");
    assert!(!job.lays_out(), "a value is no reason to route");
    b.editor.handle(Input::Board(job.run()));
    assert_eq!(codes(&b), ["route.tune"]);
    // The board is the known one again, but the statement stands a line further down.
    let line = |b: &Bench| {
        let found = b
            .editor
            .findings()
            .iter()
            .find(|f| f.code == "route.tune")
            .unwrap();
        found.location.as_ref().unwrap().start.unwrap().line
    };
    let before = line(&b);
    edited(
        &mut b,
        "src/main.pcb.zap",
        "// The lower one.",
        "// The\n// lower one.",
    );
    b.editor.settle();
    assert_eq!(line(&b), before + 1);
    // One that moves copper is answered before the board is laid out.
    edited(&mut b, "src/main.pcb.zap", "(12mm, 12mm)", "(13mm, 12mm)");
    let build = b.editor.build().unwrap();
    assert!(build.laid_out().is_none(), "the edit waited for the board");
    b.editor.settle();
    assert_eq!(codes(&b), ["route.tune"]);
}
/// The findings of the board are those of the design: they come although the last view of it closed before anybody took
/// the job, and nothing else asks for it again.
#[test]
fn findings_of_the_board_come_after_its_last_view_closed() {
    let mut b = Bench::small(PCB);
    let codes = |b: &Bench| -> Vec<String> {
        let found = b.editor.findings().iter().map(|f| f.code.clone());
        found.filter(|c| c.starts_with("route.")).collect()
    };
    let end = u32::try_from(b.text().len()).unwrap();
    let edit = TextRange {
        start: end,
        end,
        insert: "tune(low, to: 10mm)\n".to_owned(),
    };
    let files = vec![FileChange {
        path: b.pcb.to_owned(),
        change: Change::Edit { edits: vec![edit] },
    }];
    let base = b.editor.revision();
    b.send(Request::EditText(EditText::new(base, files)));
    assert_eq!(codes(&b), Vec::<String>::new());
    b.send(Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet()])));
    b.editor.settle();
    assert_eq!(codes(&b), ["route.tune"]);
    assert!(b.editor.take_board_job().is_none(), "the job ran once");
}
/// How long a position of the pointer takes: run by hand with `--release --run-ignored only`.
#[test]
#[ignore = "measurement"]
#[allow(clippy::print_stdout, reason = "its result is what it prints")]
fn pointer_to_preview() {
    use std::time::Instant;
    let mut b = Bench::sensor_node();
    for (name, tool, start, (x, y)) in [
        ("route", RouteTool::Route, pin("r_sda.b"), (44.0, 24.0)),
        ("drag", RouteTool::Drag, at(38.3, 15.7), (38.3, 15.2)),
    ] {
        let (mut times, mut first) = (Vec::new(), None);
        for i in 0..200 {
            let to = at(x - f64::from(i) * 0.01, y + f64::from(i % 40) * 0.02);
            let mut query = with(ask(tool), vec![start.clone()], Some(to));
            if let Query::RouteDrag { finish, .. } = &mut query {
                *finish = None;
            }
            let begin = Instant::now();
            let preview = b.drag(query);
            let took = begin.elapsed();
            assert_eq!(preview.error, None, "{name}");
            if first.is_none() {
                first = Some(took);
            } else {
                times.push(took);
            }
        }
        times.sort();
        println!(
            "{name}: first {first:?}, median {:?}, p95 {:?}, worst {:?}",
            times[times.len() / 2],
            times[times.len() * 95 / 100],
            times[times.len() - 1]
        );
    }
}

/// How near the copper lines of a preview come to a rectangle, in millimetres, by samples along them.
fn gap_to(preview: &RoutePreview, (x0, y0, x1, y1): (f64, f64, f64, f64)) -> f64 {
    let mm = |v: i64| v as f64 / 1e6;
    let mut least = f64::MAX;
    for line in &preview.lines {
        for pair in line.points.windows(2) {
            for i in 0..=500 {
                let t = f64::from(i) / 500.0;
                let x = mm(pair[0].0) * (1.0 - t) + mm(pair[1].0) * t;
                let y = mm(pair[0].1) * (1.0 - t) + mm(pair[1].1) * t;
                let (dx, dy) = ((x0 - x).max(x - x1).max(0.0), (y0 - y).max(y - y1).max(0.0));
                least = least.min(dx.hypot(dy) - mm(line.width_nm) / 2.0);
            }
        }
    }
    least
}

#[test]
fn copper_keeps_the_gap_of_the_fab_to_the_outline_and_to_cutouts() {
    // The fab asks for 0.2 mm. The clearance of a net is one to other copper: an edge has no voltage (spec 12.4).
    let gap = 0.2;
    for clearance in ["0.1mm", "0.4mm"] {
        let pcb = PCB
            .replace(
                "board_outline(rect(40mm, 30mm, at: (20mm, 15mm)))",
                "board_outline(rect(40mm, 30mm, at: (20mm, 15mm)) - rect(6mm, 4mm, at: (20mm, 7mm)))",
            )
            .replace("clearance: 0.2mm", &format!("clearance: {clearance}"));
        let mut b = Bench::small(&pcb);
        // Onto the cutout, whose upper side is at 9 mm.
        let preview = b.drag(drag(at(20.0, 12.0), at(20.0, 9.05)));
        assert_eq!(preview.error, None);
        assert!(!preview.lines.is_empty(), "{preview:?}");
        let near = gap_to(&preview, (17.0, 5.0, 23.0, 9.0));
        assert!((gap - 1e-3..1.0).contains(&near), "{clearance}: {near}");
        // A line along the lower side of the board, asked for on the very edge.
        let mut query = with(ask(RouteTool::Route), vec![pin("r.a")], Some(at(12.0, 0.05)));
        if let Query::RouteDrag { finish, .. } = &mut query {
            *finish = None;
        }
        let preview = b.drag(query);
        assert_eq!(preview.error, None);
        assert!(!preview.lines.is_empty(), "{preview:?}");
        let near = gap_to(&preview, (0.0, -1.0, 40.0, 0.0));
        assert!((gap - 1e-3..1.0).contains(&near), "{clearance}: {near}");
    }
}

/// Six rigid layers to x = 20 mm; in the tail beyond only the third and the fourth go on.
const TAIL: &str = "\
let main = rect(20mm, 20mm, at: (10mm, 10mm))
let tail = rect(40mm, 4mm, at: (40mm, 10mm))
board_outline(main + tail)
stackup_region(RigidFlex6(), area: main)
let flex = stackup_region(Flex2(), area: tail, layers: {\"L1\": \"L3\", \"L2\": \"L4\"})
place(r, at: (5mm, 4mm))
place(s, at: (5mm, 8mm))
place(t, at: (5mm, 12mm))
place(u, at: (5mm, 16mm))
";

#[test]
fn a_via_is_of_a_kind_its_region_has() {
    let contexts = CONTEXTS.replace("JlcpcbStandard2L", "MulticbRigidFlex");
    let main = MAIN.replace(
        "use std::electrical::Net",
        "use std::electrical::Net\nuse std::layers::*",
    );
    let mut b = Bench::with(&contexts, &main, TAIL);
    let through = |x: f64, to: RouteEnd| {
        let mut query = with(ask(RouteTool::Route), vec![pin("s.b")], Some(to));
        let RouteEnd::Point { x_nm, y_nm } = at(x, 10.0) else {
            unreachable!()
        };
        if let Query::RouteDrag { legs, .. } = &mut query {
            *legs = Some(vec![RouteLeg {
                x_nm,
                y_nm,
                via_to: Some("inner(2)".to_owned()),
                via_kind: None,
            }]);
        }
        query
    };
    let in_main = |preview: &RoutePreview| {
        let clear = |v: &PreviewVia| v.at.0 + v.diameter_nm / 2 <= 20 * MM;
        preview.vias.iter().all(clear)
    };
    // On the border a via would lie in both regions.
    let preview = b.drag(through(19.95, at(26.0, 10.0)));
    assert!(preview.error.is_some() || in_main(&preview), "{preview:?}");

    let preview = b.drag(through(14.0, at(30.0, 10.0)));
    assert_eq!(preview.status, RouteStatus::Reached, "{preview:?}");
    assert_eq!(preview.vias.len(), 1);
    // In the tail the line can only go on to the other layer there.
    let to: Vec<(&str, &str)> = preview
        .changes
        .iter()
        .map(|c| (c.to.as_str(), c.kind.as_str()))
        .collect();
    assert_eq!(
        to,
        [("inner(3)", "through"), ("inner(3)", "micro")],
        "{preview:?}"
    );
    b.apply(&preview);
    assert!(b.text().contains("via(id: "), "{}", b.text());

    // The via of the rigid part does not follow the pointer into the tail.
    let preview = b.drag(drag(at(14.0, 10.0), at(30.0, 10.0)));
    assert!(preview.error.is_some() || in_main(&preview), "{preview:?}");
    assert!(preview.error.is_none() || preview.ops.is_empty(), "{preview:?}");
}

const LIVE: &str = "\
use std::units::*
use std::electrical::*
use std::insulation::*
use std::passive::{Resistor, TestPoint}

board Main() {
  net line { voltage: -375V .. 375V }
  net sig { voltage: 0V .. 5V }
  let on = TestPoint() { p: line }
  let a = Resistor(value: 1kΩ) { a: sig, b: sig }
  let b = Resistor(value: 1kΩ) { a: sig, b: sig }
  mains([line], nominal: 230V, category: cat_ii)
  insulation([line], class: basic, others: [sig])
}
";
const LIVE_CONTEXTS: &str = "\
use std::build::*
use std::production::*
use std::insulation::*
use std::units::*
use std::fab::JlcpcbStandard2L
use ./main::Main

context Default {
  root: Main()
  target: JlcpcbStandard2L
  environment: Environment { pollution: degree_2, altitude: 2000m, material: group_iiia }
}
";
/// A block of mains copper up to y = 8 mm, and a track of 5 V above it.
const LIVE_PCB: &str = "\
use std::layers::*
board_outline(rect(40mm, 30mm, at: (20mm, 15mm)))
place(on, at: (20mm, 6mm))
place(a, at: (5mm, 15mm))
place(b, at: (35mm, 15mm))
copper(line, on: top, shape: rect(4mm, 4mm, at: (20mm, 6mm)))
let low = track([a.b, b.a], width: 0.2mm, clearance: 0.2mm, path: [
  node(id: \"n1\", at: (15mm, 15mm)),
  node(id: \"n2\", at: (25mm, 15mm)),
])
";

/// Basic insulation of 230 V asks for 2.5 mm along the surface: a drag keeps it, and one that goes through is marked.
#[test]
fn a_drag_keeps_what_the_voltage_asks() {
    let mut b = Bench::with(LIVE_CONTEXTS, LIVE, LIVE_PCB);
    assert_eq!(errors(&mut b), Vec::<String>::new());
    let mut through = drag(at(20.0, 15.0), at(20.0, 9.0));
    if let Query::RouteDrag { mode, finish, .. } = &mut through {
        *mode = Some(RouteMode::Highlight);
        *finish = None;
    }
    let preview = b.drag(through);
    let is_marked = |m: &zap_protocol::routing::RouteMarker| m.code == "spacing.clearance" && m.is_error;
    assert!(preview.markers.iter().any(is_marked), "{:?}", preview.markers);

    let preview = b.drag(drag(at(20.0, 15.0), at(20.0, 9.0)));
    assert_ne!(preview.status, RouteStatus::Blocked, "{preview:?}");
    assert!(preview.markers.is_empty(), "{:?}", preview.markers);
    b.apply(&preview);
    // The middle of the track is half of its width farther. It came as near as it may.
    let lowest = course(&mut b, "low").iter().map(|p| p.1).min().unwrap();
    assert!((10_600_000..11_000_000).contains(&lowest), "{lowest} nm");
    assert_eq!(errors(&mut b), Vec::<String>::new());
}
