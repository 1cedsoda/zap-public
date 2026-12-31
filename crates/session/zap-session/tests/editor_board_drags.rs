//! What dragging parts of a routed board costs behind the first answer, and that it gives the board and the scene of a
//! build that knows nothing.

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::board::PourWork;
use zap_geom::board::joins::JoinWork;
use zap_geom::schematic::DesignNets;
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_scene::board::{BoardView, SceneCache, build_scene_cached};
use zap_session::editor::views::net_colors;
use zap_test::designs::{Design, Shape, routed};

const MANIFEST: &str = "[package]\nname = \"bench\"\nversion = \"0.1.0\"\nmain = \"main.zap\"\n";

/// A routed board of `blocks` blocks, each a module of its own.
fn design(blocks: usize) -> Design {
    routed(&Shape {
        blocks,
        files: blocks,
        channels: 2,
    })
}

fn build(design: &Design, options: BuildOptions) -> Build {
    let mut world = MemoryWorld::builder().file("zap.toml", MANIFEST);
    for (path, text) in &design.files {
        world = world.file(path.clone(), text.clone());
    }
    let world = ProjectWorld::new(world.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(design.root).unwrap())
        .unwrap();
    Build::new(Arc::new(world), root, options)
}

fn scene(build: &Build, cache: &mut SceneCache) -> BoardView {
    let e = build.elaborated();
    let colors = net_colors(e, &DesignNets::new(&e.design));
    let footprints = &build.setup().footprints;
    build_scene_cached(&e.design, &build.layout().board, footprints, &colors, cache)
}

/// Puts `place(part, at: (..` of the file `path` to other coordinates, in micrometers.
fn put(design: &mut Design, path: &str, part: &str, (x, y): (i64, i64)) {
    let (_, text) = design.files.iter_mut().find(|(p, _)| p == path).unwrap();
    let head = format!("place({part}, at: (");
    let from = text.find(&head).unwrap() + head.len();
    let to = from + text[from..].find(')').unwrap();
    let mm = |um: i64| format!("{}.{:03}mm", um / 1000, um % 1000);
    text.replace_range(from..to, &format!("{}, {}", mm(x), mm(y)));
}

/// What a state of the design had to do after the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Work {
    poured: PourWork,
    /// By the layout, and what was left to the scene.
    laid: JoinWork,
    joined: JoinWork,
    /// Tiles of large copper and of the slab, a part of the meshes.
    tiles: usize,
    /// Meshes of all else.
    meshes: usize,
}

/// An editor's caches over the states of a design.
struct Kept {
    options: BuildOptions,
    scenes: SceneCache,
}

impl Kept {
    fn new() -> Kept {
        Kept {
            options: BuildOptions::default(),
            scenes: SceneCache::default(),
        }
    }

    fn work(&self) -> Work {
        let (joined, meshes) = self.scenes.work();
        let layouts = self.options.layouts.lock().unwrap();
        Work {
            poured: layouts.pour_work(),
            laid: layouts.join_work(),
            joined,
            tiles: self.scenes.tiles(),
            meshes: meshes - self.scenes.tiles(),
        }
    }

    fn show(&mut self, design: &Design) -> (Build, BoardView, Work) {
        let before = self.work();
        let build = build(design, self.options.clone());
        // As the editor does it: the scene does not ask again what the layout found.
        self.scenes.learn(&build.layout().joins);
        let view = scene(&build, &mut self.scenes);
        let now = self.work();
        let joins = |now: JoinWork, before: JoinWork| JoinWork {
            nets: now.nets - before.nets,
            grown: now.grown - before.grown,
            pairs: now.pairs - before.pairs,
            groups: now.groups - before.groups,
        };
        let work = Work {
            poured: PourWork {
                whole: now.poured.whole - before.poured.whole,
                around: now.poured.around - before.poured.around,
                windows: now.poured.windows - before.poured.windows,
            },
            laid: joins(now.laid, before.laid),
            joined: joins(now.joined, before.joined),
            tiles: now.tiles - before.tiles,
            meshes: now.meshes - before.meshes,
        };
        (build, view, work)
    }
}

/// Parts of the board and of a block, dragged over the copper of others, some of them back to where they were.
#[test]
fn a_dragged_board_is_the_board_and_the_scene_from_scratch() {
    let mut design = design(2);
    let mut kept = Kept::new();
    kept.show(&design);
    let mut numbers = 0x5eed_u64;
    let mut below = |n: i64| {
        numbers ^= numbers << 13;
        numbers ^= numbers >> 7;
        numbers ^= numbers << 17;
        i64::try_from(numbers % u64::try_from(n).unwrap()).unwrap()
    };
    let parts = [
        ("main.pcb.zap", "r_sda"),
        ("main.pcb.zap", "r_scl"),
        ("main.pcb.zap", "mcu"),
        ("group_0.pcb.zap", "c_dec"),
        ("group_1.pcb.zap", "sensor"),
        ("group_0.pcb.zap", "chan[\"c1\"].r"),
        ("group_1.pcb.zap", "chan[\"c0\"].led"),
    ];
    let mut around = 0;
    for step in 0..14 {
        let (path, part) = parts[usize::try_from(below(7)).unwrap()];
        let at = (100 * below(300), 100 * below(300));
        put(&mut design, path, part, at);
        let (warm, view, work) = kept.show(&design);
        around += work.poured.around;

        let cold = build(&design, BuildOptions::default());
        let what = format!("step {step}: `{part}` to {at:?}");
        assert!(warm.layout().board == cold.layout().board, "the board, {what}");
        assert_eq!(
            warm.layout().solution.diagnostics,
            cold.layout().solution.diagnostics,
            "{what}"
        );
        let fresh = scene(&cold, &mut SceneCache::default());
        assert!(view.scene == fresh.scene, "the scene, {what}");
        assert_eq!(view.picks, fresh.picks, "{what}");
        assert_eq!(view.sources, fresh.sources, "{what}");
    }
    assert!(around > 5, "only {around} zones poured around a change");
}
/// The same drag on a board three times as large: as many zones, places in them, nets, tiles and meshes anew, and no shape
/// grown. A client gets no other mesh than those.
#[test]
fn a_drag_does_not_do_more_on_a_larger_board() {
    let work = |blocks: usize| {
        let mut design = design(blocks);
        let mut kept = Kept::new();
        let (_, mut before, first) = kept.show(&design);
        let drags = [(15_300, 5_000), (12_000, 17_000)].map(|at| {
            put(&mut design, "main.pcb.zap", "r_sda", at);
            let (_, after, work) = kept.show(&design);
            let known: BTreeSet<_> = before.scene.meshes.keys().copied().collect();
            let sent = after.scene.meshes.keys().filter(|id| !known.contains(id));
            assert!(sent.count() <= work.tiles + work.meshes, "{work:?}");
            before = after;
            work
        });
        (first.tiles, drags)
    };
    let ((few, small), (many, large)) = (work(2), work(6));
    assert!(few >= 6 && many > 2 * few, "both are in tiles: {few}, {many}");
    for (small, large) in small.into_iter().zip(large) {
        let what = format!("{small:?} {large:?}");
        assert_eq!(small.poured, large.poured, "{what}");
        assert_eq!(small.poured.whole, 0, "no zone is poured as a whole");
        assert_eq!(small.joined.nets, large.joined.nets, "{what}");
        assert_eq!(small.laid.groups, large.laid.groups, "{what}");
        assert_eq!(small.joined.groups, large.joined.groups, "{what}");
        assert_eq!(small.tiles, large.tiles, "{what}");
        assert!((1..=4).contains(&large.tiles), "{what}");
        assert_eq!(small.meshes, large.meshes, "{what}");
        assert!(large.joined.grown <= small.joined.grown, "{what}");
        assert!(large.laid.grown <= small.laid.grown, "{what}");
    }
}
