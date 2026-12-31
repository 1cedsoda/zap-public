// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What a client shows while parts are dragged, against the scene it was taken from and against what the editor sends
//! once they are dropped.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_lang::project::stdlib::embedded;
use zap_protocol::scene::{PickKind, SceneSnapshot, within};
use zap_protocol::{ClientMessage, Hello, Request, RequestId, Role, Subscription, ViewKey};
use zap_scene::drag::CLEARANCE_LAYER;
use zap_scene::{Item, LayerId, LayerRole, PickId, Scene, Shape};
use zap_session::editor::{ClientId, DiskChange, Editor, Input, ProjectFiles};
use zap_session::rights::Authority;
use zap_test::designs::{Design, Shape as Size, blocks, routed};

/// Contexts count only for the main file, which is `src/main.zap` unless named.
const MANIFEST: &str = "[package]\nname = \"bench\"\nversion = \"0.1.0\"\nmain = \"main.zap\"\n";
const CLEARANCE: Nm = Nm(100_000);

fn size(blocks: usize) -> Size {
    Size {
        blocks,
        files: 1,
        channels: 2,
    }
}

/// `design` made by a fab: what a context names. The one called `Default` holds without being chosen.
fn targeted(mut design: Design, target: &str) -> Design {
    let contexts = format!(
        "use std::fab::{target}\nuse ./main::Main\n\ncontext Default {{\n  root: Main()\n  target: {target}\n}}\n"
    );
    design.files.push(("contexts.zap".to_owned(), contexts));
    design
}
fn open(design: &Design) -> Editor {
    let mut files = design.files.clone();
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
    let requests = [
        Request::Hello(Hello::new("test", Role::Writer)),
        Request::Subscribe(Subscription::all(vec![ViewKey::Board])),
    ];
    for (id, request) in (1..).map(RequestId).zip(requests) {
        editor.handle(Input::Message(client, ClientMessage { id, request }));
    }
    editor.settle();
    editor
}

fn board(editor: &Editor) -> SceneSnapshot {
    let board = editor.scene(&ViewKey::Board).unwrap();
    SceneSnapshot::clone(&board).with_clearance(Some(CLEARANCE))
}

/// A sequence of numbers that looks random and is the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(n).unwrap()).unwrap()
    }

    fn offset(&mut self) -> Nm {
        Nm(i64::try_from(self.below(12_000_000)).unwrap() - 6_000_000)
    }
}

fn is_moved(snapshot: &SceneSnapshot, pick: Option<PickId>, paths: &[&str]) -> bool {
    pick.and_then(|p| snapshot.pick(p)).is_some_and(|pick| {
        matches!(pick.kind, PickKind::Instance | PickKind::Pad) && paths.iter().any(|p| within(&pick.name, p))
    })
}

/// `now` shows every item of the snapshot once: those of `paths` moved by `by`, the others as they were or, of a line of a
/// net, with some of its points moved. Returns how many lines follow.
fn assert_moved(snapshot: &SceneSnapshot, now: &Scene, paths: &[&str], by: (Nm, Nm)) -> usize {
    let still = snapshot.to_scene();
    assert!(now.layers.keys().eq(still.layers.keys()));
    let mut following = 0;
    for (id, layer) in &still.layers {
        let mut left: BTreeMap<String, usize> = BTreeMap::new();
        for item in &now.layers.get(id).unwrap().items {
            *left.entry(format!("{item:?}")).or_default() += 1;
        }
        let mut take = |item: &Item| match left.get_mut(&format!("{item:?}")) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        };
        let mut open = Vec::new();
        for item in &layer.items {
            let mut item = item.clone();
            if is_moved(snapshot, item.pick, paths) {
                item.shape.translate(by.0, by.1);
                assert!(take(&item), "{item:?} did not move");
            } else if !take(&item) {
                open.push(item);
            }
        }
        for item in open {
            let Shape::Polyline(line) = &item.shape else {
                panic!("{item:?} is gone")
            };
            let ways = 1_u32..1 << line.points.len().min(20);
            let mut moved = ways.map(|mask| {
                let mut item = item.clone();
                if let Shape::Polyline(line) = &mut item.shape {
                    for (i, p) in line
                        .points
                        .iter_mut()
                        .enumerate()
                        .filter(|(i, _)| mask & (1 << i) != 0)
                    {
                        assert!(i < 20);
                        *p = Point2::new(Nm(p.x.0 + by.0.0), Nm(p.y.0 + by.1.0));
                    }
                }
                item
            });
            assert!(moved.any(|item| take(&item)), "{item:?} is gone");
            following += 1;
        }
        assert!(left.values().all(|n| *n == 0), "{id:?} shows more than before");
    }
    following
}

#[test]
fn a_drag_moves_the_parts_and_the_ends_at_them_and_nothing_else() {
    for design in [blocks(&size(2)), routed(&size(2))] {
        let snapshot = board(&open(&design));
        let mut numbers = Numbers(7);
        let mut following = 0;
        for _ in 0..25 {
            let count = 1 + numbers.below(3);
            let picked: Vec<usize> = (0..count)
                .map(|_| numbers.below(snapshot.objects.len()))
                .collect();
            let paths: Vec<&str> = picked
                .iter()
                .map(|i| snapshot.objects[*i].path.as_str())
                .collect();
            let mut scene = snapshot.to_scene();
            let mut preview = snapshot.drag(&mut scene, &paths);
            let own: Vec<LayerId> = preview.lifted().layers().collect();
            let start = scene.clone();
            // Where the pointer has been leaves no trace.
            for _ in 0..3 {
                preview.move_to(&mut scene, (numbers.offset(), numbers.offset()));
            }
            let by = (numbers.offset(), numbers.offset());
            preview.move_to(&mut scene, by);
            for (id, layer) in start.layers.iter().filter(|(id, _)| !own.contains(id)) {
                let now = scene.layers.get(id).unwrap();
                let runs = layer.items.runs().iter().zip(now.items.runs());
                assert_eq!(layer.items.runs().len(), now.items.runs().len());
                assert!({ runs }.all(|(a, b)| Arc::ptr_eq(a, b)), "{id:?} was made anew");
            }

            let mut settled = snapshot.to_scene();
            let lifted = snapshot.lift(&mut settled, &paths);
            lifted.move_to(&mut settled, by);
            for id in &own {
                assert_eq!(scene.layers.get(id), settled.layers.get(id));
            }
            assert_eq!(scene.bodies, settled.bodies);
            lifted.settle(&mut settled);
            following += assert_moved(&snapshot, &settled, &paths, by);
        }
        assert!(following > 20, "only {following} lines followed");
    }
}

#[test]
fn copper_dragged_over_the_copper_of_others_is_compared_and_marked() {
    for design in [blocks(&size(2)), routed(&size(2))] {
        let snapshot = board(&open(&design));
        // A part of a block says where it is in the block: the drawn pads say where they are on the board.
        let still = snapshot.to_scene();
        let copper = still.layers.values().filter(|l| l.role == LayerRole::Copper);
        let (mut own, mut others) = (Vec::new(), Vec::new());
        for item in copper.flat_map(|l| &l.items) {
            let is_pad = |p: &PickId| snapshot.pick(*p).is_some_and(|p| p.kind == PickKind::Pad);
            if let (Shape::Polygon(pad), true) = (&item.shape, item.pick.is_some_and(|p| is_pad(&p))) {
                let of_part = is_moved(&snapshot, item.pick, &["r_sda"]);
                if of_part { &mut own } else { &mut others }.push(pad.outer[0]);
            }
        }
        let mut scene = still.clone();
        let mut preview = snapshot.drag(&mut scene, &["r_sda"]);
        let mut marked = 0;
        for to in &others {
            preview.move_to(&mut scene, (Nm(to.x.0 - own[0].x.0), Nm(to.y.0 - own[0].y.0)));
            marked += usize::from(scene.layers.values().any(|l| l.name == CLEARANCE_LAYER));
        }
        let (pads, compared) = (others.len(), preview.compared());
        assert!(compared >= pads / 2, "{compared} pairs at {pads} pads");
        assert!(marked >= pads / 2, "{marked} places of {pads} pads");
    }
}
/// Without a clearance nothing is compared, so the board has to say it.
#[test]
fn the_board_says_the_clearance_of_its_fab() {
    let clearance = |editor: &Editor| editor.scene(&ViewKey::Board).unwrap().header.clearance;
    assert_eq!(clearance(&open(&blocks(&size(1)))), None, "no fab");
    let made = open(&targeted(blocks(&size(1)), "JlcpcbStandard2L"));
    let fab = zap_geom::layers::fab::profile("JlcpcbStandard2L").unwrap();
    assert_eq!(clearance(&made), Some(fab.min_clearance));
}
/// Where the first pad of `part` is drawn.
fn pad_of(snapshot: &SceneSnapshot, part: &str) -> Point2 {
    let copper = snapshot
        .layers
        .iter()
        .filter(|l| l.info.role == LayerRole::Copper);
    let mut items = copper.flat_map(|l| &l.groups).flat_map(|g| g.items.iter());
    let pad = items.find_map(|item| match &item.shape {
        Shape::Polygon(pad) if is_moved(snapshot, item.pick, &[part]) => pad.outer.first().copied(),
        _ => None,
    });
    pad.unwrap()
}
/// What a move costs is what is at the part: on a board of three times the parts it is the same.
#[test]
fn a_move_does_not_cost_more_on_a_larger_board() {
    for design in [blocks, routed] {
        let cost = |blocks: usize| {
            let snapshot = board(&open(&design(&size(blocks))));
            let mut scene = snapshot.to_scene();
            let mut preview = snapshot.drag(&mut scene, &["r_sda"]);
            // Onto a part of the first block, which lies there on both boards.
            let (from, to) = (pad_of(&snapshot, "r_sda"), pad_of(&snapshot, "g0.chan[\"c0\"].r"));
            preview.move_to(&mut scene, (Nm(to.x.0 - from.x.0), Nm(to.y.0 - from.y.0)));
            (preview.lifted().len(), preview.compared())
        };
        let (small, large) = (cost(2), cost(6));
        assert!(small.0 > 0 && small.1 > 0, "{small:?}");
        assert!(large.0 <= small.0 + 4, "{small:?} {large:?} items");
        assert!(large.1 <= small.1 + 4, "{small:?} {large:?} pairs");
    }
}

/// All but the designator in the silkscreen: laying out the board looks for a free place for it anew.
#[test]
fn the_dropped_part_is_where_the_preview_had_it() {
    let design = blocks(&size(2));
    let mut editor = open(&design);
    let before = board(&editor);
    let mut scene = before.to_scene();
    let lifted = before.lift(&mut scene, &["r_sda"]);
    lifted.move_to(&mut scene, (Nm(300_000), Nm::ZERO));
    lifted.settle(&mut scene);

    let path = "main.pcb.zap";
    let (_, text) = design.files.iter().find(|(p, _)| p == path).unwrap();
    let moved = text.replacen("place(r_sda, at: (15mm", "place(r_sda, at: (15.3mm", 1);
    assert_ne!(*text, moved);
    editor.handle(Input::Disk(vec![DiskChange {
        path: path.to_owned(),
        text: Some(moved),
    }]));
    editor.settle();
    let after = board(&editor);
    let dropped = after.to_scene();
    let of_part = |scene: &Scene| -> Vec<(LayerId, Item)> {
        let layers = scene.layers.iter().filter(|(_, l)| l.role != LayerRole::Silk);
        let items = layers.flat_map(|(id, l)| l.items.iter().map(|item| (*id, item.clone())));
        items
            .filter(|(_, item)| is_moved(&before, item.pick, &["r_sda"]))
            .collect()
    };
    let shown = of_part(&scene);
    assert!(!shown.is_empty());
    assert_eq!(shown, of_part(&dropped));
}
