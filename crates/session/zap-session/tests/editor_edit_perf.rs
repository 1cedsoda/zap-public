// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
// A measurement prints what it measured.
#![allow(clippy::print_stderr)]
//! From an edit to what the editor shows, on a design of 5,000 parts (ignored: a measurement, run by hand
//! with `cargo nextest run -p zap-session --release --run-ignored only edit_perf --no-capture`).

use std::sync::Arc;
use std::time::Instant;

use zap_base::num::{Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks};
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::scene::{PickKind, within};
use zap_protocol::{
    Apply, ClientMessage, Hello, Query, Request, RequestId, Role, SceneSnapshot, ServerMessage, Subscription,
    ViewKey,
};
use zap_scene::{LayerRole, Shape as Drawn};
use zap_session::editor::{ClientId, DiskChange, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;
use zap_test::designs::{Design, Shape, blocks, routed};

/// 5,000 parts; `ZAP_PERF_BLOCKS` measures another number of blocks (of 38 parts).
fn shape() -> Shape {
    let blocks = std::env::var("ZAP_PERF_BLOCKS").map_or(132, |n| n.parse().unwrap());
    Shape {
        blocks,
        files: 16,
        channels: 8,
    }
}
const MANIFEST: &str = "[package]\nname = \"bench\"\nversion = \"0.1.0\"\n";

/// The manifest of [`edit_perf_of_a_drag`]: contexts count only for the main file, which is `src/main.zap` unless named.
const MADE: &str =
    "default_context = \"Made\"\n[package]\nname = \"bench\"\nversion = \"0.1.0\"\nmain = \"main.zap\"\n";

/// What names the fab target of [`edit_perf_of_a_drag`].
const CONTEXT: &str = "use std::fab::JlcpcbStandard2L\nuse ./main::Main\n
context Made {\n  root: Main()\n  target: JlcpcbStandard2L\n}\n";
/// CPU time of this thread in milliseconds: other work on the machine does not count.
fn cpu() -> f64 {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
    stat.split(' ').next().unwrap().parse::<f64>().unwrap() / 1e6
}

fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let (start, clock) = (cpu(), Instant::now());
    let out = f();
    eprintln!(
        "{what:<28} {:>8.1} ms CPU {:>8.1} ms wall",
        cpu() - start,
        clock.elapsed().as_secs_f64() * 1e3
    );
    out
}

/// The text of the edited file in the `n`th state: another value each time, so no cache has seen it.
fn edited(design: &Design, n: usize) -> String {
    design.edit.1.replacen("220nF", &format!("{}nF", 220 + n), 1)
}

fn build(design: &Design, edit: Option<usize>) -> Build {
    let mut world = MemoryWorld::builder().file("zap.toml", MANIFEST);
    for (path, text) in &design.files {
        let text = match edit {
            Some(n) if *path == design.edit.0 => edited(design, n),
            _ => text.clone(),
        };
        world = world.file(path.clone(), text);
    }
    let world = ProjectWorld::new(world.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(design.root).unwrap())
        .unwrap();
    Build::next_edit();
    Build::new(Arc::new(world), root, BuildOptions::default())
}

/// The text of the root's layout with one part dragged to its `n`th place.
fn dragged(design: &Design, n: usize) -> DiskChange {
    moved(design, "r_sda", n)
}

/// The text of the root's layout with `name` at its `n`th place.
fn moved(design: &Design, name: &str, n: usize) -> DiskChange {
    let path = "main.pcb.zap";
    let (_, text) = design.files.iter().find(|(p, _)| p == path).unwrap();
    let stated = format!("place({name}, at: (");
    let (before, after) = text.split_once(&stated).unwrap();
    let (x, rest) = after.split_once("mm").unwrap();
    let x: f64 = x.parse().unwrap();
    DiskChange {
        path: path.to_owned(),
        text: Some(format!("{before}{stated}{}mm{rest}", x + n as f64 / 1e3)),
    }
}

#[test]
#[ignore = "measurement"]
fn edit_perf_of_the_build() {
    for (kind, design) in [("placed", blocks(&shape())), ("routed", routed(&shape()))] {
        let mut last: Option<Build> = None;
        // The last value is longer: every place after it moves.
        let edits = [None, Some(1), Some(2), Some(2000), Some(2001)];
        for (name, edit) in ["cold", "edit 1", "edit 2", "longer", "as long"]
            .into_iter()
            .zip(edits)
        {
            eprintln!("--- {kind}, {name}");
            let build = build(&design, edit);
            let build = match &last {
                Some(last) => build.after(last),
                None => build,
            };
            timed("check", || Arc::as_ptr(build.checked()));
            let instances = timed("design", || build.design().unwrap().instances.len());
            timed("lower", || build.elaborated().elaborated);
            timed("board setup", || build.setup().stackup.copper_count());
            timed("board key", || build.board_key());
            timed("findings", || build.analysis(Checks::Edit).diagnostics.len());
            timed("rules", || build.judged().is_some());
            let found = build.analysis(Checks::Design).diagnostics.len();
            let anew = build.instances_anew();
            eprintln!("{instances} instances, {anew:?} lowered anew, {found} findings");
            last = Some(build);
        }
    }
}
#[test]
#[ignore = "measurement"]
fn edit_perf_of_the_editor() {
    let both = vec![ViewKey::root_sheet(), ViewKey::Board];
    edit_perf(&blocks(&shape()), both);
}

/// The board alone: what an edit of a value, a drag and the first open cost with 50,000 segments of track.
#[test]
#[ignore = "measurement"]
fn edit_perf_of_a_routed_board() {
    edit_perf(&routed(&shape()), vec![ViewKey::Board]);
}

/// [`edit_perf_of_a_routed_board`] without tracks and zones.
#[test]
#[ignore = "measurement"]
fn edit_perf_of_a_placed_board() {
    edit_perf(&blocks(&shape()), vec![ViewKey::Board]);
}

/// One operation of a client until the texts to write and the news are there, everything drawn: what a UI transaction costs
/// without the disk and the wire. `ZAP_PERF_ROUNDS` repeats each for a profile.
#[test]
#[ignore = "measurement"]
fn edit_perf_of_an_operation() {
    let rounds = std::env::var("ZAP_PERF_ROUNDS").map_or(5, |n| n.parse().unwrap());
    for (kind, design) in [("placed", blocks(&shape())), ("routed", routed(&shape()))] {
        eprintln!("--- {kind}");
        let mut files = design.files.clone();
        // As they are after `zap fmt` and after any operation.
        for (_, text) in &mut files {
            *text = zap_syntax::format::format(text).unwrap();
        }
        files.push(("zap.toml".to_owned(), MANIFEST.to_owned()));
        let mut editor = Editor::open(ProjectFiles {
            name: "bench".to_owned(),
            root: design.root.to_owned(),
            files,
            std: embedded(),
            ..ProjectFiles::default()
        })
        .unwrap();
        let client = ClientId(1);
        editor.handle(Input::Connect(client, Authority::Owner));
        let views = vec![ViewKey::root_sheet(), ViewKey::Board];
        let hello = Request::Hello(Hello::new("bench", Role::Writer));
        for request in [hello, Request::Subscribe(Subscription::all(views))] {
            let id = RequestId(1);
            editor.handle(Input::Message(client, ClientMessage { id, request }));
        }
        editor.settle();
        let place = |n: i64| Operation::SetPlacement {
            instance: ObjectPath::parse("Main.r_sda"),
            x_nm: 15_000_000 + n * 10_000,
            y_nm: 5_000_000,
            rot_udeg: 90_000_000,
            side: Side::Top,
            locked: false,
        };
        let value = |n: i64| Operation::SetArgument {
            instance: ObjectPath::parse("Main.r_sda"),
            param: "value".to_owned(),
            value_text: format!("{}Ω", 4_000 + n),
        };
        let kinds: [(&str, &dyn Fn(i64) -> Operation); 2] =
            [("place a part", &place), ("set a value", &value)];
        for (name, op) in kinds {
            for n in 1..=rounds {
                let request = Request::Apply(Apply::new(vec![op(n)]));
                let id = RequestId(2);
                let input = Input::Message(client, ClientMessage { id, request });
                let out = timed(&format!("{name}, texts"), || editor.start(input));
                assert!(out.iter().any(|o| matches!(o, Output::Write(_))), "{out:?}");
                timed("  news and views", || editor.finish());
                editor.settle();
            }
        }
    }
}

/// Everything between the start of an editor and the first view of a client, step by step.
#[test]
#[ignore = "measurement"]
fn edit_perf_of_an_open() {
    let design = routed(&shape());
    for _ in 0..3 {
        let (mut editor, client) = open(&design, MANIFEST);
        let mut ask = |what: &str, request| {
            let id = RequestId(1);
            timed(what, || {
                editor.handle(Input::Message(client, ClientMessage { id, request }))
            })
        };
        ask("hello", Request::Hello(Hello::new("bench", Role::Writer)));
        ask(
            "sheet",
            Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet()])),
        );
        let out = ask(
            "board",
            Request::Subscribe(Subscription::all(vec![ViewKey::Board])),
        );
        for message in out {
            if let Output::Send(_, message) = message {
                let text = timed("encode", || zap_protocol::encode(&message).unwrap());
                eprintln!("{} bytes", text.len());
            }
        }
    }
}
/// A part of the routed board moved on the disk, sheet and board open: until the clients see it, and until nothing is left to
/// tell but what runs in the background. Median and p95 of `ZAP_PERF_ROUNDS` moves (40).
#[test]
#[ignore = "measurement"]
fn edit_perf_of_a_moved_part() {
    let rounds = std::env::var("ZAP_PERF_ROUNDS").map_or(40, |n| n.parse().unwrap());
    let design = routed(&shape());
    let (mut editor, _) = open(&design, MANIFEST);
    see(&mut editor, vec![ViewKey::root_sheet(), ViewKey::Board]);
    // A resistor, a part on the largest nets, and a block of 38 parts.
    for name in ["r_sda", "mcu", "g7"] {
        let load = || std::fs::read_to_string("/proc/loadavg").unwrap();
        eprintln!("{name}, load before {}", load().trim());
        let (mut seen, mut all) = (Vec::new(), Vec::new());
        for n in 0..rounds {
            let input = Input::Disk(vec![moved(&design, name, 100 + n)]);
            let clock = Instant::now();
            let mut first = editor.start(input);
            first.extend(editor.show_first());
            let shown = clock.elapsed();
            let rest = editor.finish();
            let told = clock.elapsed();
            let shows = |out: &[Output]| {
                out.iter().any(|o| {
                    let Output::Send(_, ServerMessage::Delta(delta)) = o else {
                        return false;
                    };
                    delta.scenes.iter().any(|s| s.view == ViewKey::Board)
                })
            };
            assert!(shows(&first) || shows(&rest));
            seen.push(if shows(&first) { shown } else { told }.as_secs_f64() * 1e3);
            all.push(told.as_secs_f64() * 1e3);
            editor.settle();
        }
        for (what, times) in [("the board shows it", &mut seen), ("everything told", &mut all)] {
            times.sort_by(f64::total_cmp);
            let at = |part: f64| times[((times.len() - 1) as f64 * part).round() as usize];
            eprintln!(
                "{what:<20} median {:>6.1} ms, p95 {:>6.1}, least {:>6.1}",
                at(0.5),
                at(0.95),
                at(0.0)
            );
        }
        eprintln!("load after {}", load().trim());
    }
}
/// What the messages of an open and of a moved part cost a client behind a connection: written, read and applied.
#[test]
#[ignore = "measurement"]
fn edit_perf_of_the_wire() {
    let design = routed(&shape());
    let (mut editor, client) = open(&design, MANIFEST);
    let mut replica: Vec<SceneSnapshot> = Vec::new();
    let mut send = |what: &str, out: Vec<Output>| {
        for message in out {
            let Output::Send(_, message) = message else {
                continue;
            };
            let start = Instant::now();
            let text = zap_protocol::encode(&message).unwrap();
            let written = start.elapsed();
            let message = zap_protocol::decode_server(&text).unwrap();
            match message {
                ServerMessage::Snapshot { snapshot, .. } => {
                    replica = snapshot.scenes.into_iter().map(Arc::unwrap_or_clone).collect();
                }
                ServerMessage::Delta(delta) => {
                    for scene in &delta.scenes {
                        let of = replica.iter_mut().find(|s| s.view == scene.view);
                        of.unwrap().apply(scene);
                    }
                }
                _ => continue,
            }
            eprintln!(
                "{what:<12} {:>12} bytes, written in {:>6.1} ms, read and applied in {:>6.1} ms",
                text.len(),
                written.as_secs_f64() * 1e3,
                (start.elapsed() - written).as_secs_f64() * 1e3
            );
        }
    };
    let views = Subscription::all(vec![ViewKey::root_sheet(), ViewKey::Board]);
    let hello = Request::Hello(Hello::new("bench", Role::Writer));
    for request in [hello, Request::Subscribe(views)] {
        let id = RequestId(1);
        let message = Input::Message(client, ClientMessage { id, request });
        send("open", editor.handle(message));
    }
    send("background", editor.settle());
    for n in 1..=4 {
        send("move", editor.handle(Input::Disk(vec![dragged(&design, n)])));
        send("background", editor.settle());
    }
    for scene in &replica {
        assert!(*scene == editor.scene(&scene.view).unwrap(), "{:?}", scene.view);
    }
}
/// A drag over a board with a fab target, whose clearance the moved copper is held against.
#[test]
#[ignore = "measurement"]
fn edit_perf_of_a_drag() {
    for design in [blocks(&shape()), routed(&shape())] {
        let mut design = design;
        design.files.push(("contexts.zap".to_owned(), CONTEXT.to_owned()));
        let (mut editor, _) = open(&design, MADE);
        see(&mut editor, vec![ViewKey::Board]);
        drag(&editor);
    }
}

/// What a client does from grabbing a part to its drop: [`Request`]s only follow the drop (`drag commit`). The part goes
/// across the board and back, over the copper of others.
fn drag(editor: &Editor) {
    let snapshot = editor.scene(&ViewKey::Board).unwrap();
    let copper = snapshot
        .layers
        .iter()
        .filter(|l| l.info.role == LayerRole::Copper);
    let mut pads: Vec<(&str, Point2)> = Vec::new();
    for item in copper.flat_map(|l| &l.groups).flat_map(|g| g.items.iter()) {
        let pick = item.pick.and_then(|p| snapshot.pick(p));
        if let (Drawn::Polygon(pad), Some(pick)) = (&item.shape, pick.filter(|p| p.kind == PickKind::Pad)) {
            pads.extend(pad.outer.first().map(|p| (pick.name.as_str(), *p)));
        }
    }
    for part in ["r_sda", "mcu", "g0.chan[\"c0\"].r"] {
        let from = pads.iter().find(|(name, _)| within(name, part)).unwrap().1;
        let (mut scene, mut preview) = timed("drag start", || {
            let mut scene = snapshot.to_scene();
            let preview = snapshot.drag(&mut scene, &[part]);
            (scene, preview)
        });
        // Onto the pads of others all over the board. A clock and not the CPU time, which the kernel counts too coarsely
        // for this.
        let mut took: Vec<u128> = (0..200)
            .map(|n| {
                let to = pads[n * 7919 % pads.len()].1;
                let by = (Nm(to.x.0 - from.x.0), Nm(to.y.0 - from.y.0));
                let clock = Instant::now();
                preview.move_to(&mut scene, by);
                clock.elapsed().as_micros()
            })
            .collect();
        took.sort_unstable();
        eprintln!(
            "drag move of {part:<15} {:>8} us in the middle, {} us at most; {} items moved, {} pairs of copper compared in {} moves",
            took[took.len() / 2],
            took[took.len() - 1],
            preview.lifted().len(),
            preview.compared(),
            took.len()
        );
        assert!(preview.compared() > 0, "`{part}` met no copper");
    }
}

fn pour_work(editor: &Editor) -> zap_geom::board::PourWork {
    let layouts = &editor.build().unwrap().options().layouts;
    layouts.lock().unwrap().pour_work()
}
fn open(design: &Design, manifest: &str) -> (Editor, ClientId) {
    let mut files = design.files.clone();
    files.push(("zap.toml".to_owned(), manifest.to_owned()));
    let files = ProjectFiles {
        name: "bench".to_owned(),
        root: design.root.to_owned(),
        files,
        std: embedded(),
        ..ProjectFiles::default()
    };
    let mut editor = timed("open", || Editor::open(files).unwrap());
    let client = ClientId(1);
    editor.handle(Input::Connect(client, Authority::Owner));
    (editor, client)
}

fn see(editor: &mut Editor, views: Vec<ViewKey>) {
    let client = ClientId(1);
    let requests = [
        ("hello", Request::Hello(Hello::new("bench", Role::Writer))),
        ("views", Request::Subscribe(Subscription::all(views))),
    ];
    for (id, (name, request)) in requests.into_iter().enumerate() {
        let id = RequestId(id as u64 + 1);
        timed(name, || {
            editor.handle(Input::Message(client, ClientMessage { id, request }))
        });
    }
    timed("background", || editor.settle());
}

/// [`Editor::settle`] as a server does it: the rules and the layout beside each other, each on a thread of its own.
fn background(editor: &mut Editor) {
    timed("background", || {
        let (rules, board) = (editor.take_rules_job(), editor.take_board_job());
        // Each prints its own CPU time: that of the background is this thread's alone.
        let (rules, board) = std::thread::scope(|s| {
            let rules = rules.map(|job| s.spawn(|| timed("  rules of the design", || job.run())));
            let board = board.map(|job| s.spawn(move || timed("  layout and its rules", || job.run())));
            (rules.map(|t| t.join().unwrap()), board.map(|t| t.join().unwrap()))
        });
        if let Some(done) = rules {
            timed("  told", || editor.handle(Input::Rules(done)));
        }
        if let Some(done) = board {
            timed("  scene and told", || editor.handle(Input::Board(done)));
        }
        timed("  rest", || editor.settle());
    });
}
fn edit_perf(design: &Design, views: Vec<ViewKey>) {
    let (mut editor, client) = open(design, MANIFEST);
    see(&mut editor, views);
    {
        let build = editor.build().unwrap();
        let (layout, board) = (&build.elaborated().layout, &build.layout().board);
        let segments = |item: &zap_geom::board::copper::CopperItem| match &item.geometry {
            zap_geom::board::copper::CopperGeometry::Track { points, .. } => points.len() - 1,
            zap_geom::board::copper::CopperGeometry::Area(_) => 0,
        };
        eprintln!(
            "{} placements, {} tracks, {} segments, {} vias, {} zones, {} legends",
            board.placements.len(),
            layout.tracks.len(),
            board.copper.iter().map(segments).sum::<usize>(),
            board.vias.len(),
            layout.zones.len(),
            board.legends.len()
        );
        let mut codes = std::collections::BTreeMap::<&str, (usize, String)>::new();
        let analysis = build.analysis(Checks::Design);
        for d in analysis
            .diagnostics
            .iter()
            .chain(&build.layout().solution.diagnostics)
        {
            codes.entry(d.code.0).or_insert_with(|| (0, d.message.clone())).0 += 1;
        }
        eprintln!("{codes:#?}");
    }
    for n in 1..=5 {
        let change = DiskChange {
            path: design.edit.0.clone(),
            text: Some(edited(design, n)),
        };
        let out = timed("value edit", || editor.handle(Input::Disk(vec![change])));
        assert!(!out.is_empty());
        timed("background", || editor.settle());
    }
    for n in 1..=5 {
        let change = dragged(design, n);
        let out = timed("drag commit", || editor.handle(Input::Disk(vec![change])));
        assert!(!out.is_empty());
        let poured = pour_work(&editor);
        background(&mut editor);
        eprintln!("poured before {poured:?}, now {:?}", pour_work(&editor));
        for (name, sheet) in [("sheet", Some(String::new())), ("board", None)] {
            let request = Request::Query(Query::MadeBy {
                sheet,
                file: design.edit.0.clone(),
                byte: 900,
            });
            let id = RequestId(100);
            let ask = || editor.handle(Input::Message(client, ClientMessage { id, request }));
            timed(&format!("statements of the {name}"), ask);
        }
    }
}

/// `design` ([`routed`]) with copper by rule: teardrops on every net, a fence in every block and a stitching over the board.
fn with_generated(design: &Design) -> Design {
    let (w, h) = shape().board();
    let mut design = design.clone();
    for (path, text) in &mut design.files {
        if path == "main.pcb.zap" {
            text.push_str(&format!(
                "teardrops(all, style: curved)\nlet everywhere = rect({w}mm, {h}mm, at: ({}mm, {}mm))\n\
                 stitching(pwr.gnd, at: grid(pitch: (5mm, 5mm), extent: everywhere))\n",
                w / 2,
                h / 2
            ));
        } else if path.ends_with(".pcb.zap") {
            text.push_str("via_fence(sig_0, net: pwr.gnd, pitch: 1mm, offset: 1mm)\n");
        }
    }
    design
}

/// What copper by rule adds to an edit: all of it is made anew with every change.
#[test]
#[ignore = "measurement"]
fn edit_perf_of_generated_copper() {
    let plain = routed(&shape());
    for (kind, design) in [
        ("stated copper alone", &plain),
        ("with copper by rule", &with_generated(&plain)),
    ] {
        let load = std::fs::read_to_string("/proc/loadavg").unwrap();
        eprintln!("--- {kind}, load {}", load.trim());
        edit_perf(design, vec![ViewKey::Board]);
        let mut world = MemoryWorld::builder().file("zap.toml", MANIFEST);
        for (path, text) in &design.files {
            world = world.file(path.clone(), text.clone());
        }
        let world = ProjectWorld::new(world.build().unwrap(), embedded());
        let root = world
            .resolve(&Root::Project, &VPath::new(design.root).unwrap())
            .unwrap();
        let build = Build::new(Arc::new(world), root, BuildOptions::default());
        build.setup();
        let made = timed("the board from nothing", || {
            let board = &build.layout().board;
            let areas = board.copper.iter().filter(|c| c.by.is_generated()).count();
            (areas, board.vias.iter().filter(|v| v.by.is_generated()).count())
        });
        eprintln!("{made:?} teardrops and vias by rule");
    }
}
