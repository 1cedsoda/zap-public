// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The editor's board view against a cold layout: after any sequence of edits, what a subscribed client
//! holds once the board settled is exactly the scene `views::build` lays out from scratch (the board of
//! `zap view`); previews come first and only on designs whose layout is slow; the same inputs give the same
//! outputs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use zap_base::num::{Nm, Point2};
use zap_build::Build;
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::scene::{Pick, PickKind, SceneNet, SceneSnapshot, within};
use zap_protocol::{
    Apply, Cause, ClientMessage, Hello, Request, RequestId, Role, ServerMessage, Subscription, ViewKey,
};
use zap_scene::board::{EXACT_TREE_LIMIT, RATSNEST};
use zap_scene::{Body, Item, LayerId, PickId, Shape as Drawn, SourceId};
use zap_session::editor::{ClientId, DiskChange, Editor, Input, Output, ProjectFiles, views};
use zap_session::rights::Authority;
use zap_test::designs::{Shape, routed};

const WRITER: ClientId = ClientId(1);

fn read_dir(dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_str().unwrap().to_owned();
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if e.file_type().unwrap().is_dir() {
            if name == "src" || prefix.starts_with("src") {
                read_dir(&e.path(), &rel, out);
            }
        } else if name.ends_with(".zap") || name == "zap.toml" {
            out.push((rel, std::fs::read_to_string(e.path()).unwrap()));
        }
    }
}

fn example(name: &str) -> ProjectFiles {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../examples")
        .join(name);
    let mut files = Vec::new();
    read_dir(&dir, "", &mut files);
    ProjectFiles {
        name: name.to_owned(),
        root: "src/main.zap".to_owned(),
        files,
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    }
}

/// An editor with one writer subscribed to the board, and that writer's copy of the board scene.
struct Session {
    editor: Editor,
    replica: SceneSnapshot,
    next: u64,
    /// The causes of the board deltas seen, in order.
    causes: Vec<Cause>,
}

impl Session {
    fn open(name: &str) -> Session {
        Session::of(example(name))
    }

    fn of(files: ProjectFiles) -> Session {
        let mut editor = Editor::open(files).unwrap();
        editor.handle(Input::Connect(WRITER, Authority::Owner));
        let mut s = Session {
            editor,
            replica: SceneSnapshot::new(ViewKey::Board, &zap_scene::Scene::default(), vec![], vec![]),
            next: 0,
            causes: Vec::new(),
        };
        s.send(Request::Hello(Hello::new("test", Role::Writer)));
        s.send(Request::Solids);
        let out = s.send(Request::Subscribe(Subscription::all(vec![ViewKey::Board])));
        for o in out {
            match o {
                Output::Send(_, ServerMessage::Snapshot { snapshot, .. }) => {
                    s.replica = (*snapshot.scenes[0]).clone();
                }
                Output::Send(_, ServerMessage::Solids { solids, .. }) => {
                    s.replica.put_solids((*solids[0]).clone());
                }
                _ => {}
            }
        }
        s
    }

    fn send(&mut self, request: Request) -> Vec<Output> {
        self.next += 1;
        let out = self.editor.handle(Input::Message(
            WRITER,
            ClientMessage {
                id: RequestId(self.next),
                request,
            },
        ));
        self.take(&out);
        out
    }

    fn take(&mut self, out: &[Output]) {
        for o in out {
            if let Output::Send(_, ServerMessage::Delta(delta)) = o {
                for scene in &delta.scenes {
                    self.replica.apply(scene);
                    self.causes.push(delta.cause.clone());
                }
            }
        }
    }

    fn apply(&mut self, op: Operation) {
        let out = self.send(Request::Apply(Apply::new(vec![op])));
        assert!(
            out.iter()
                .any(|o| matches!(o, Output::Send(_, ServerMessage::Reply { reply, .. }) if reply.is_done())),
            "{out:?}"
        );
    }

    fn settle(&mut self) {
        let out = self.editor.settle();
        self.take(&out);
    }

    fn cold(&self) -> SceneSnapshot {
        let warm = self.editor.build().unwrap();
        let cold = Build::new(warm.files().clone(), warm.root(), warm.options().clone());
        // The fab of the example's context.
        assert_eq!(
            cold.target().map(|t| &t.name),
            Some(&zap_geom::layers::fab::JLCPCB_STANDARD_2L.name)
        );
        views::scene_of(&ViewKey::Board, Some(&cold)).unwrap()
    }

    fn object(&self, path: &str) -> zap_protocol::scene::PlacedObject {
        self.replica
            .objects
            .iter()
            .find(|o| o.path == path)
            .unwrap()
            .clone()
    }

    fn assert_settled(&self) {
        let cold = self.cold();
        assert!(
            self.replica == cold,
            "the settled board differs from a cold layout"
        );
        assert!(self.editor.scene(&ViewKey::Board).unwrap() == cold);
    }
}

fn move_to(object: &zap_protocol::scene::PlacedObject, dx: i64, dy: i64) -> Operation {
    Operation::SetPlacement {
        instance: ObjectPath::new(
            ["Main".to_owned()]
                .into_iter()
                .chain(object.path.split('.').map(str::to_owned)),
        ),
        x_nm: object.at.x.0 + dx,
        y_nm: object.at.y.0 + dy,
        rot_udeg: object.rotation.0,
        side: if object.bottom { Side::Bottom } else { Side::Top },
        locked: object.locked,
    }
}

fn set_value(instance: &str, value: &str) -> Operation {
    Operation::SetArgument {
        instance: ObjectPath::new(["Main", instance]),
        param: "value".to_owned(),
        value_text: value.to_owned(),
    }
}

/// A small deterministic generator (xorshift64*), so the edit sequence is the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn the_settled_board_is_the_cold_board_after_random_edits() {
    let mut s = Session::open("sensor-node");
    s.settle();
    s.assert_settled();
    // Parts placed with `at` in main.pcb.zap (drags) and parts with values (value edits).
    let movable = ["c_core", "fb", "tvs", "r_cc1", "c_bulk", "flash"];
    let values = [
        ("r_cc1", "4.7kΩ ± 1%"),
        ("c_in", "2.2µF ± 10%"),
        ("r_cc2", "5.6kΩ ± 1%"),
    ];
    let mut rng = Rng(0x5eed_b0a2_d00d_f00d);
    for step in 0..4 {
        let preview_causes = s.causes.len();
        match rng.below(3) {
            0 | 1 => {
                let name = movable[usize::try_from(rng.below(movable.len() as u64)).unwrap()];
                let o = s.object(name);
                let dx = i64::try_from(rng.below(5)).unwrap() * 200_000 - 400_000;
                let dy = i64::try_from(rng.below(5)).unwrap() * 200_000 - 400_000;
                s.apply(move_to(&o, dx, dy));
                // A drag shows at once: the part is where it was put before anything is laid out.
                let moved = s.object(name);
                assert_eq!(
                    (moved.at.x.0, moved.at.y.0),
                    (o.at.x.0 + dx, o.at.y.0 + dy),
                    "step {step}"
                );
            }
            _ => {
                let (name, value) = values[usize::try_from(rng.below(values.len() as u64)).unwrap()];
                s.apply(set_value(name, value));
            }
        }
        s.settle();
        assert!(
            s.causes[preview_causes..]
                .iter()
                .all(|c| !matches!(c, Cause::Board))
                || s.causes.last() == Some(&Cause::Board),
            "a settled delta comes after the edit's own"
        );
        s.assert_settled();
    }
}

#[test]
fn an_edit_that_returns_puts_the_parts_back() {
    let mut s = Session::open("sensor-node");
    s.settle();
    let file = "src/main.pcb.zap";
    let (text, before) = (s.editor.text(file), s.replica.objects.clone());
    let o = s.object("c_core");
    s.apply(move_to(&o, 400_000, 0));
    s.settle();
    assert_ne!(s.replica.objects, before);
    s.apply(move_to(&o, 0, 0));
    assert_eq!(s.editor.text(file), text);
    // The lock has the tracks of the board in between, so this one is laid out from them.
    s.settle();
    s.assert_settled();
    assert_eq!(s.replica.objects, before);
}

#[test]
fn a_value_edit_the_board_does_not_read_keeps_the_board() {
    let mut s = Session::open("sensor-node");
    s.settle();
    let before = s.replica.clone();
    s.apply(set_value("r_cc1", "4.7kΩ ± 1%"));
    assert!(s.editor.take_board_job().is_none_or(|j| !j.lays_out()));
    assert!(s.replica == before);
}

/// A dimension is not in the board's key: stated anew, it is drawn anew on the board that is kept.
#[test]
fn a_dimension_is_drawn_with_its_statement_and_changes_with_it() {
    let mut s = Session::open("sensor-node");
    s.settle();
    let texts = |s: &Session| -> Vec<(String, SourceId)> {
        let layers = s.replica.layers.iter();
        let of = layers.filter(|l| l.info.role == zap_scene::LayerRole::Dimension);
        let items = of.flat_map(|l| &l.groups).flat_map(|g| g.items.iter());
        let text = |item: &Item| match &item.shape {
            Drawn::Text(text) => Some((text.text.clone(), item.source?)),
            _ => None,
        };
        items.filter_map(text).collect()
    };
    let before = texts(&s);
    let has = |of: &[(String, SourceId)], text: &str| of.iter().any(|(t, _)| t == text);
    assert!(has(&before, "57") && has(&before, "33"), "{before:?}");
    let path = "src/main.pcb.zap";
    let files = example("sensor-node").files;
    let (_, text) = files.iter().find(|(p, _)| p == path).unwrap();
    let stated = "dimension(hole[0], hole[1], along: x, offset: -8mm)";
    let start = text.find(stated).unwrap() as u32;
    let edit = zap_protocol::EditText {
        base: s.editor.revision(),
        files: vec![zap_protocol::FileChange {
            path: path.to_owned(),
            change: zap_protocol::Change::Edit {
                edits: vec![zap_protocol::TextRange {
                    start,
                    end: start + stated.len() as u32,
                    insert: "dimension(hole[0], (0mm, 0mm), along: x)".to_owned(),
                }],
            },
        }],
        live: false,
        propose: false,
        dry_run: false,
        intent: None,
    };
    s.send(Request::EditText(edit));
    s.settle();
    let after = texts(&s);
    assert!(has(&after, "1") && !has(&after, "57"), "{after:?}");
    s.assert_settled();
}
/// Nobody waits for the zones to see a board: the parts lie where the text puts them, with the tracks it states.
#[test]
fn the_first_board_has_the_parts_and_their_tracks_before_the_zones() {
    let mut s = Session::open("sensor-node");
    let first = s.replica.clone();
    let items = |scene: &SceneSnapshot| -> usize {
        let groups = scene.layers.iter().flat_map(|l| &l.groups);
        groups.map(|g| g.items.len()).sum()
    };
    assert!(items(&first) > 0);
    s.settle();
    s.assert_settled();
    assert_eq!(s.causes, [Cause::Board]);
    // The solver places the others, which stand beside the board until then.
    let build = s.editor.build().unwrap();
    let stated: Vec<String> = build
        .elaborated()
        .placements
        .keys()
        .map(|p| p.to_string())
        .collect();
    assert!(stated.len() > 20);
    let places = |scene: &SceneSnapshot| -> Vec<_> {
        let objects = scene.objects.iter().filter(|o| stated.contains(&o.path));
        objects
            .map(|o| (o.path.clone(), o.at, o.rotation, o.bottom))
            .collect()
    };
    assert_eq!(places(&first), places(&s.replica));
    let copper = |scene: &SceneSnapshot| -> usize {
        let copper = scene.layers.iter();
        let copper = copper.filter(|l| l.info.role == zap_scene::LayerRole::Copper);
        copper.flat_map(|l| &l.groups).map(|g| g.items.len()).sum()
    };
    assert!(copper(&first) > 0 && copper(&first) < copper(&s.replica));
}

/// Its boards are laid out before the panel is planned, so nobody sees them without their wires.
#[test]
fn a_panel_is_shown_whole_at_once() {
    let mut files = example("divider");
    for (path, text) in &mut files.files {
        match path.as_str() {
            "src/contexts.zap" => {
                text.push_str("\nuse std::panel::Panel\ncontext Two extends Default { root: Panel(of: [Main], array: (2, 1)) }\n");
            }
            "zap.toml" => *text = format!("default_context = \"Two\"\n{text}"),
            _ => {}
        }
    }
    let mut s = Session::of(files);
    assert!(s.editor.take_board_job().is_none_or(|j| !j.lays_out()));
    for board in ["board[(0, 0)]", "board[(1, 0)]"] {
        s.object(&format!("{board}.r_top"));
    }
    s.assert_settled();
}

/// A part goes where the pointer drops it, whichever way its copy of the module is turned, and the others follow.
#[test]
fn a_part_of_a_turned_copy_lands_where_it_is_dropped() {
    let mut files = example("divider");
    let resistor = "Resistor(value: 10kΩ, package: Chip(I0603)) { a: a, b: b }";
    let of_the_context = |path: &str| matches!(path, "zap.toml" | "src/contexts.zap");
    files.files.retain(|(path, _)| of_the_context(path));
    let texts = [
        (
            "src/channel.zap",
            format!(
                "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n\nmodule Channel() {{\n  \
                 port a: Net\n  port b: Net\n  let hi = {resistor}\n}}\n"
            ),
        ),
        ("src/channel.pcb.zap", "place(hi, at: (0mm, 2mm))\n".to_owned()),
        (
            "src/main.zap",
            "use std::electrical::Net\nuse ./channel::Channel\n\nboard Main() {\n  net a: Net\n  net b: Net\n  \
             let ch: [Channel; 4] = Channel() { a: a, b: b }\n}\n"
                .to_owned(),
        ),
        (
            "src/main.pcb.zap",
            "place(ch[0], at: (10mm, 5mm))\nplace(ch[1], at: (30mm, 5mm), rot: 90deg)\n\
             place(ch[2], at: (50mm, 5mm), mirror: y)\nplace(ch[3], at: (70mm, 5mm), side: bottom)\n"
                .to_owned(),
        ),
    ];
    files
        .files
        .extend(texts.map(|(path, text)| (path.to_owned(), text)));
    let mut s = Session::of(files);
    s.settle();
    for n in 0..4 {
        let name = format!("ch[{n}].hi");
        let before = s.object(&name);
        s.apply(move_to(&before, 1_000_000, 500_000));
        let after = s.object(&name);
        let to = Point2::new(Nm(before.at.x.0 + 1_000_000), Nm(before.at.y.0 + 500_000));
        assert_eq!(
            (after.at, after.rotation, after.bottom),
            (to, before.rotation, before.bottom),
            "{name}"
        );
        s.settle();
        s.assert_settled();
    }
    // Moving the block takes along what the clients know of its parts.
    let (block, part) = (s.object("ch[1]"), s.object("ch[1].hi"));
    s.apply(move_to(&block, 2_000_000, 0));
    assert_eq!(s.object("ch[1].hi").at.x.0, part.at.x.0 + 2_000_000);
    s.settle();
    s.assert_settled();
}

#[test]
fn a_design_without_slow_layout_is_laid_out_at_once() {
    let mut s = Session::open("divider");
    let o = s.object("r_top");
    s.apply(move_to(&o, 1_000_000, 0));
    // The fab of its context leaves the rules to check.
    assert!(s.editor.take_board_job().is_none_or(|j| !j.lays_out()));
    s.assert_settled();
}

#[test]
fn the_same_edits_give_the_same_messages() {
    let run = || {
        let mut s = Session::open("sensor-node");
        let o = s.object("fb");
        s.apply(move_to(&o, 200_000, -200_000));
        let preview = s.replica.clone();
        s.settle();
        (preview, s.replica.clone(), s.causes.clone())
    };
    let (a, b) = (run(), run());
    assert!(a.0 == b.0 && a.1 == b.1);
    assert_eq!(a.2, b.2);
}

/// With a fab target the board job also checks the design rules: their findings come with the settled
/// board, also when no client looks at the board (that they match `zap check` is `zap::cli`'s `agree` test).
#[test]
fn design_rule_findings_come_with_the_settled_board() {
    let mut project = example("sensor-node");
    // The routed example is clean for the fab of its context: the TVS diode put onto the ferrite breaks the rules.
    let mut files = project.files.iter_mut();
    let (_, layout) = files.find(|(p, _)| p == "src/main.pcb.zap").unwrap();
    let stated = "place(tvs, at: (16mm, 20.5mm))";
    assert!(layout.contains(stated));
    *layout = layout.replace(stated, "place(tvs, at: (15.5mm, 25mm))");
    let mut editor = Editor::open(project).unwrap();
    let drc = |editor: &Editor| {
        editor
            .findings()
            .iter()
            .filter(|r| r.code.starts_with("drc."))
            .count()
    };
    assert_eq!(drc(&editor), 0, "the rules wait for the board job");
    editor.settle();
    assert!(drc(&editor) > 0);
    assert!(editor.take_board_job().is_none(), "nothing left to check");
}

#[test]
fn a_line_above_sends_no_scene_and_moves_the_statements() {
    let mut s = Session::open("sensor-node");
    s.settle();
    let line = |s: &mut Session| {
        let query = zap_protocol::Query::Provenance {
            sheet: None,
            item: None,
            name: Some("ldo".to_owned()),
        };
        let out = s.send(Request::Query(query));
        let made = out.iter().find_map(|o| match o {
            Output::Send(_, ServerMessage::Answer { answer, .. }) => match &answer.result {
                zap_protocol::QueryResult::Provenance(made) => made.first(),
                _ => None,
            },
            _ => None,
        });
        made.expect("the regulator").statement.start.unwrap().line
    };
    let before = line(&mut s);
    let edit = zap_protocol::EditText {
        base: s.editor.revision(),
        files: vec![zap_protocol::FileChange {
            path: "src/main.zap".to_owned(),
            change: zap_protocol::Change::Edit {
                edits: vec![zap_protocol::TextRange {
                    start: 0,
                    end: 0,
                    insert: "// A line more.\n".to_owned(),
                }],
            },
        }],
        live: false,
        propose: false,
        dry_run: false,
        intent: None,
    };
    let mut out = s.send(Request::EditText(edit));
    let rest = s.editor.settle();
    s.take(&rest);
    out.extend(rest);
    let deltas = out.iter().filter_map(|o| match o {
        Output::Send(_, ServerMessage::Delta(delta)) => Some(delta),
        _ => None,
    });
    assert!(deltas.clone().count() > 0);
    assert!(deltas.flat_map(|d| &d.scenes).next().is_none());
    // The board is the kept one; its statements are those of the text as it is now.
    s.assert_settled();
    assert_eq!(line(&mut s), before + 1);
}

/// What a scene shows of the things that `is_meant` picks: items by layer, and bodies.
fn shown(
    scene: &SceneSnapshot,
    is_meant: impl Fn(&Pick) -> bool,
) -> (BTreeMap<LayerId, Vec<Item>>, Vec<Body>) {
    let ids: BTreeSet<PickId> = scene
        .picks
        .iter()
        .filter(|p| is_meant(&p.1))
        .map(|p| p.0)
        .collect();
    let mut layers: BTreeMap<LayerId, Vec<Item>> = BTreeMap::new();
    for layer in &scene.layers {
        let items = layer.groups.iter().flat_map(|g| g.items.iter());
        for item in items.filter(|i| i.pick.is_some_and(|p| ids.contains(&p))) {
            layers.entry(layer.id).or_default().push(item.clone());
        }
    }
    // Whether the lines of a net are sorted depends on all nets.
    for items in layers.values_mut() {
        items.sort_by_cached_key(|item| format!("{item:?}"));
    }
    let bodies = scene
        .bodies
        .iter()
        .filter(|b| b.pick.is_some_and(|p| ids.contains(&p)));
    (layers, bodies.cloned().collect())
}

/// A part that is dragged is where it was dropped before the design is checked and everything drawn anew, with the lines
/// of its nets and without the tracks that led to it: as the whole scene has it after that.
#[test]
fn a_part_that_moved_is_shown_before_the_rest() {
    let mut s = Session::open("sensor-node");
    s.settle();
    for (name, dx) in [("c_core", 400_000), ("fb", -200_000), ("flash", 100_000)] {
        let before = s.replica.clone();
        let op = move_to(&s.object(name), dx, 200_000);
        s.causes.clear();
        let id = RequestId(1_000);
        let request = Request::Apply(Apply::new(vec![op]));
        let input = Input::Message(WRITER, ClientMessage { id, request });
        let texts = s.editor.start(input);
        assert!(texts.iter().all(|o| matches!(o, Output::Write(_))), "{texts:?}");

        let first = s.editor.show_first();
        let [Output::Send(_, ServerMessage::Delta(delta))] = &first[..] else {
            panic!("{} messages", first.len());
        };
        assert!(delta.revision > delta.base && !delta.files.is_empty());
        assert!(delta.findings.is_none() && delta.checking);
        s.take(&first);
        let early = s.replica.clone();
        assert!(s.editor.scene(&ViewKey::Board).unwrap() == early);

        let rest = s.editor.finish();
        let is_reply = |o: &Output| matches!(o, Output::Send(_, ServerMessage::Reply { .. }));
        assert!(
            rest.last().is_some_and(is_reply),
            "the reply comes when all is told"
        );
        s.take(&rest);
        assert!(
            matches!(s.causes[..], [Cause::Operation { .. }, Cause::Views]),
            "{:?}",
            s.causes
        );
        let whole = s.replica.clone();

        assert_ne!(before.objects, early.objects);
        assert_eq!(early.objects, whole.objects);
        let of_part =
            |p: &Pick| matches!(p.kind, PickKind::Instance | PickKind::Pad) && within(&p.name, name);
        assert!(shown(&early, of_part) == shown(&whole, of_part), "{name}");
        assert!(shown(&early, of_part) != shown(&before, of_part), "{name}");
        let of_net = |p: &Pick| p.kind == PickKind::Net;
        assert!(shown(&early, of_net).0 == shown(&whole, of_net).0, "{name}");
        assert!(shown(&early, of_net).0 != shown(&before, of_net).0, "{name}");
        s.settle();
        s.assert_settled();
    }
}

/// The lines of a net with hundreds of pads wait for the rest, all but those that would end where the part was.
#[test]
fn no_line_of_a_large_net_ends_where_a_part_was() {
    let design = routed(&Shape {
        blocks: 24,
        files: 2,
        channels: 2,
    });
    let mut files = design.files.clone();
    files.push((
        "zap.toml".to_owned(),
        "[package]\nname = \"case\"\nversion = \"0.1.0\"\n".to_owned(),
    ));
    let mut s = Session::of(ProjectFiles {
        name: "case".to_owned(),
        root: design.root.to_owned(),
        files,
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    });
    s.settle();
    let ends = |scene: &SceneSnapshot| -> BTreeSet<Point2> {
        let layer = scene.layers.iter().find(|l| l.id == RATSNEST).unwrap();
        let items = layer.groups.iter().flat_map(|g| g.items.iter());
        let lines = items.filter_map(|item| match &item.shape {
            Drawn::Polyline(line) => Some(&line.points),
            _ => None,
        });
        lines.flatten().copied().collect()
    };
    let pads = |scene: &SceneSnapshot| -> BTreeSet<Point2> {
        let of_part = |p: &Pick| p.kind == PickKind::Pad && within(&p.name, "mcu");
        let bodies = shown(scene, of_part).0.into_values().flatten();
        let areas = bodies.filter_map(|item| match item.shape {
            Drawn::Polygon(pad) => Some(pad.outer),
            _ => None,
        });
        let middle = |of: &dyn Fn(&Point2) -> i64, ring: &[Point2]| {
            let (low, high) = (
                ring.iter().map(of).min().unwrap(),
                ring.iter().map(of).max().unwrap(),
            );
            Nm((low + high) / 2)
        };
        areas
            .map(|ring| Point2::new(middle(&|p| p.x.0, &ring), middle(&|p| p.y.0, &ring)))
            .collect()
    };
    let (_, text) = design
        .files
        .iter()
        .find(|(path, _)| path == "main.pcb.zap")
        .unwrap();
    let at_part = |net: &SceneNet| net.pins.iter().any(|pin| within(pin, "mcu"));
    let sizes = s
        .replica
        .nets
        .nets
        .iter()
        .filter(|net| at_part(net))
        .map(|net| net.pins.len());
    assert!(sizes.max().unwrap() > EXACT_TREE_LIMIT);
    // Beside the board, where no zone joins the pads. Twice, for the first lines come with the first move.
    for x in ["-20mm", "-15mm"] {
        let before = s.replica.clone();
        let moved = text.replacen("place(mcu, at: (5mm", &format!("place(mcu, at: ({x}"), 1);
        assert_ne!(*text, moved);
        let change = DiskChange {
            path: "main.pcb.zap".to_owned(),
            text: Some(moved),
        };
        s.editor.start(Input::Disk(vec![change]));
        let first = s.editor.show_first();
        s.take(&first);
        let left: Vec<Point2> = pads(&before).difference(&pads(&s.replica)).copied().collect();
        assert!(!left.is_empty());
        let early = ends(&s.replica);
        assert!(left.iter().all(|at| !early.contains(at)), "{x}");
        let rest = s.editor.finish();
        s.take(&rest);
        assert!(
            ends(&s.replica) != early,
            "{x}: the lines of the large nets follow"
        );
        assert!(s.replica == s.editor.scene(&ViewKey::Board).unwrap());
    }
}

/// Moves that follow each other are each shown, and what else came of them is told once.
#[test]
fn moves_in_a_row_are_shown_and_followed_up_once() {
    let mut s = Session::open("sensor-node");
    s.settle();
    s.causes.clear();
    for (n, name) in ["c_core", "fb", "c_core"].into_iter().enumerate() {
        let o = s.object(name);
        let id = RequestId(1_000 + n as u64);
        let request = Request::Apply(Apply::new(vec![move_to(&o, 200_000, 0)]));
        let mut out = s
            .editor
            .start_next(Input::Message(WRITER, ClientMessage { id, request }));
        out.extend(s.editor.show_first());
        s.take(&out);
        assert_eq!(s.object(name).at.x.0, o.at.x.0 + 200_000);
    }
    let out = s.editor.finish();
    s.take(&out);
    let told = s.causes.iter().filter(|c| **c == Cause::Views).count();
    assert_eq!((s.causes.len(), told), (4, 1), "{:?}", s.causes);
    s.settle();
    s.assert_settled();
}
