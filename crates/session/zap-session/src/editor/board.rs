//! The editor's board view, fast after an edit and exact once settled.
//!
//! Laying out a board (placement by constraint, routing, zone pour) takes far longer than a frame on a
//! routed design, so an edit gets several answers:
//! - *first*, when parts moved: what is shown now with these parts, their pads and the lines of their nets changed
//!   ([`BoardState::moved`]). It is told before the design is checked;
//! - *at once*, in the edit's own delta or after the first answer: the board laid out before, if the edit changed nothing the board
//!   reads (the key, [`Build::board_key`]), or one of the last boards laid out if the design is back
//!   at it (undo, a part moved back); otherwise a *preview* ([`zap_solvers::board::preview_board`]: the parts where
//!   they are now, the previous copper without the tracks of nets on parts that moved) or, with no board before,
//!   the parts and the tracks the layout states ([`zap_solvers::board::first_board`]);
//! - *settled*, when the layout of the new design is done: a [`BoardJob`] the adapter runs off the editor's
//!   thread ([`crate::editor::Editor::take_board_job`]) and hands back ([`crate::editor::Input::Board`]), or that
//!   [`crate::editor::Editor::settle`] runs in place. A settled board is exactly the board `zap view` lays out for
//!   the same design ([`Build::layout`]); its delta has the cause [`Cause::Board`] and the same
//!   revision.
//!
//! A design whose layout has no constraints, poses, tracks, bundles or zones is laid out at once when its key is new:
//! there is nothing slow to leave for later.
//!
//! Importing the STEP files that bodies name is slow too, the first time a file is seen. Until the job has done it the
//! view shows the parts with their generated bodies and is not settled.
//!
//! Bodies in each other's way are colored as soon as the rules have found them. Like the findings, the colors stay
//! through an edit until its rules are done.
//!
//! [`Cause::Board`]: zap_protocol::Cause::Board

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_build::currents::CopperCurrents;
use zap_build::labels::Labels;
use zap_build::{Build, Layout, RuleFindings};
use zap_geom::stack::FoldState;
use zap_model::{BoardLayout, DimensionSpec};
use zap_scene::PickId;
use zap_scene::board::SceneCache;
use zap_solvers::board::LayoutSolution;

use crate::editor::views::{Drawn, Shared};

mod moved;
pub(crate) use moved::First;
mod packed;

/// How many laid-out boards the editor keeps for edits that return to them.
const KEPT: usize = 8;

/// How many of them keep their scene: the one shown and the one before, so that a single undo shows at once. A scene of a
/// routed board is several times as large as its layout, and drawing it again is quick beside laying out.
const SCENES: usize = 2;

/// The layout of one design state, to run anywhere ([`BoardJob::run`] is pure and `Send`): the board laid
/// out (unless it is known already) and, with a fab target, its design rule findings.
#[derive(Clone, Debug)]
pub struct BoardJob {
    key: u128,
    /// The analysis the job was made from (rule findings carry its spans).
    generation: u64,
    build: Arc<Build>,
    lays_out: bool,
    rules: bool,
}

impl BoardJob {
    /// Whether the job lays the board out (rather than only checking the rules of a board laid out before).
    pub fn lays_out(&self) -> bool {
        self.lays_out
    }

    /// Imports the models of the bodies, lays the board out (slow: placement, routing, zones) and checks its design
    /// rules.
    pub fn run(&self) -> BoardDone {
        self.build.with_models();
        self.build.assembly();
        // The view shows the board as it lies flat.
        let colliding = || super::views::colliding(&self.build, &FoldState::Flat);
        BoardDone {
            key: self.key,
            generation: self.generation,
            laid_out: Arc::clone(self.build.layout()),
            rules: self.rules.then(|| self.build.rule_findings()),
            currents: self.rules.then(|| self.build.currents().cloned()).flatten(),
            colliding: self.rules.then(|| Arc::new(colliding())),
        }
    }
}

/// A finished [`BoardJob`], for [`crate::editor::Input::Board`].
#[derive(Clone, Debug)]
pub struct BoardDone {
    key: u128,
    generation: u64,
    laid_out: Arc<Layout>,
    rules: Option<RuleFindings>,
    currents: Option<Arc<CopperCurrents>>,
    colliding: Option<Arc<BTreeSet<PickId>>>,
}

impl BoardDone {
    /// The analysis the job was made from.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// What the rules saw of the currents, on the board they saw it on.
    pub(crate) fn currents(&self) -> Option<(Arc<CopperCurrents>, Arc<Layout>)> {
        Some((self.currents.clone()?, Arc::clone(&self.laid_out)))
    }
    /// The rule findings and the analysis they belong to, if the job checked rules.
    pub(crate) fn rules(&self) -> Option<(u64, &RuleFindings)> {
        self.rules.as_ref().map(|r| (self.generation, r))
    }
}

// A layout is a function of its key, its rule findings of the key and the analysis.
impl PartialEq for BoardDone {
    fn eq(&self, other: &BoardDone) -> bool {
        self.key == other.key
            && self.generation == other.generation
            && self.rules.is_some() == other.rules.is_some()
    }
}

impl Eq for BoardDone {}

/// What the subscribed board scene shows now.
#[derive(Clone, Debug)]
struct Shown {
    key: u128,
    laid_out: Arc<Layout>,
    /// Whether `laid_out` is the layout of `key` (not a preview).
    settled: bool,
}

/// A scene, the designators in it and the bodies it shows in each other's way.
#[derive(Clone, Debug)]
struct Kept {
    labels: Arc<Labels>,
    colliding: Arc<BTreeSet<PickId>>,
    dimensions: Vec<DimensionSpec>,
    drawn: Drawn,
}

/// The board view's state in the editor.
#[derive(Debug, Default)]
pub(crate) struct BoardState {
    scenes: SceneCache,
    /// Laid-out boards by key, oldest first; the last [`SCENES`] with their scenes, those before packed.
    kept: Vec<(u128, packed::Board, Option<Kept>)>,
    shown: Option<Shown>,
    /// What the last rules found in each other's way.
    colliding: Arc<BTreeSet<PickId>>,
    /// The key whose layout or rules are wanted and not handed out yet. Showing a board leaves it: a view opened before
    /// the job is taken must not lose the rules somebody asked for.
    pending: Option<u128>,
}

/// The dimensions of `build` without the places of their statements, which other edits move.
fn dimensions(build: &Build) -> Vec<DimensionSpec> {
    let bare = |of: &DimensionSpec| DimensionSpec {
        span: Span::DETACHED,
        ..of.clone()
    };
    build.elaborated().dimensions.iter().map(bare).collect()
}
/// Whether laying out `layout` can take long: anything beyond fixed placements.
fn slow(layout: &BoardLayout) -> bool {
    !(layout.constraints.is_empty()
        && layout.poses.is_empty()
        && layout.tracks.is_empty()
        && layout.bundles.is_empty()
        && layout.zones.is_empty()
        && layout.artwork.is_empty())
}

impl BoardState {
    /// The board scene of `build` now: settled when known (or quick to lay out), else a preview; a preview
    /// leaves the key pending for [`BoardState::take_job`].
    pub(crate) fn scene(&mut self, view: &zap_protocol::ViewKey, build: &Build, shared: &Shared) -> Drawn {
        if !build.checks_board() {
            // Without a target nobody looks for them again.
            self.colliding = Arc::default();
        }
        let e = build.elaborated();
        // The boards of a panel are laid out before it is planned; what is left is to put them there.
        let is_slow = slow(&e.layout) && build.panel_outcome().is_none() || !build.is_assembled();
        let key = build.board_key();
        if let Some((laid_out, scene)) = self.kept(key) {
            build.adopt(Arc::clone(&laid_out));
            // The key is the board's: a color that a schematic file states and the dimensions are not in it.
            let scene = scene.filter(|kept| {
                kept.labels == shared.labels
                    && kept.colliding == self.colliding
                    && kept.drawn.scene.nets == shared.table
                    && kept.dimensions == dimensions(build)
            });
            return match scene {
                Some(kept) => {
                    self.show(key, laid_out, true);
                    kept.drawn
                }
                None => self.shown_now(view, build, key, laid_out, shared),
            };
        }
        if !is_slow {
            let laid_out = Arc::clone(build.layout());
            return self.shown_now(view, build, key, laid_out, shared);
        }
        if build.device().is_some() {
            let laid_out = Arc::new(build.without_board());
            let scene = self.draw(view, build, &laid_out, shared);
            self.show(key, laid_out, false);
            self.pending = Some(key);
            return scene;
        }
        let previous = self.shown.as_ref().map(|s| Arc::clone(&s.laid_out));
        let (board, solution, places) = match previous {
            Some(previous) => {
                let board = zap_solvers::board::preview_board(
                    &e.design,
                    &e.placements,
                    &e.layout,
                    build.setup(),
                    &previous.board,
                    &previous.solution.moved,
                );
                (board, previous.solution.clone(), previous.places.clone())
            }
            None => {
                let board =
                    zap_solvers::board::first_board(&e.design, &e.placements, &e.layout, build.setup());
                let solution = LayoutSolution {
                    placements: board.placements.clone(),
                    moved: Vec::new(),
                    solved: false,
                    diagnostics: Vec::new(),
                };
                (board, solution, Vec::new())
            }
        };
        let laid_out = Arc::new(Layout {
            board,
            joins: Default::default(),
            solution,
            places,
            pinned: None,
        });
        let scene = self.draw(view, build, &laid_out, shared);
        self.show(key, laid_out, false);
        self.pending = Some(key);
        scene
    }

    /// Shows the board of `key`, settled unless models are still to be imported.
    fn shown_now(
        &mut self,
        view: &zap_protocol::ViewKey,
        build: &Build,
        key: u128,
        laid_out: Arc<Layout>,
        shared: &Shared,
    ) -> Drawn {
        let settled = build.has_models() && build.is_assembled();
        let scene = self.snapshot(view, build, key, &laid_out, shared);
        self.show(key, laid_out, settled);
        if !settled {
            self.pending = Some(key);
        }
        scene
    }

    fn show(&mut self, key: u128, laid_out: Arc<Layout>, settled: bool) {
        self.shown = Some(Shown {
            key,
            laid_out,
            settled,
        });
    }

    /// The pending work as a job, handed out once; `build` must be the one the pending key was made of. A
    /// key laid out before only gets its rules checked.
    pub(crate) fn take_job(
        &mut self,
        build: Option<&Arc<Build>>,
        generation: u64,
        rules: bool,
    ) -> Option<BoardJob> {
        let pending = self.pending.take()?;
        let build = build?;
        if build.board_key() != pending {
            return None;
        }
        let known = self.settle(build);
        let is_whole = build.has_models() && build.is_assembled();
        if known && !rules && is_whole && self.kept.iter().any(|(k, _, _)| *k == pending) {
            return None;
        }
        Some(BoardJob {
            key: pending,
            generation,
            build: Arc::clone(build),
            lays_out: !known,
            rules,
        })
    }

    /// Asks for the layout (or the rule check) of the board of `build`, whether or not a client looks at it.
    pub(crate) fn request(&mut self, build: &Build) {
        self.pending = Some(build.board_key());
    }

    /// Takes in a finished layout. Returns the new scene when it is the layout of what is shown as a preview or when other
    /// bodies are in each other's way than is shown, `None` when it only goes to the kept boards.
    pub(crate) fn done(
        &mut self,
        view: &zap_protocol::ViewKey,
        build: Option<(&Build, &Shared)>,
        done: BoardDone,
    ) -> Option<Drawn> {
        self.keep(done.key, done.laid_out.clone(), None);
        let settled = match &self.shown {
            Some(shown) if shown.key != done.key => return None,
            shown => shown.as_ref().map(|s| s.settled),
        };
        let new = done.colliding.filter(|new| *new != self.colliding);
        let is_same = new.is_none();
        self.colliding = new.unwrap_or_else(|| Arc::clone(&self.colliding));
        if settled? && is_same {
            return None;
        }
        let (build, shared) = build?;
        build.assembly();
        self.shown = Some(Shown {
            key: done.key,
            laid_out: done.laid_out.clone(),
            settled: true,
        });
        Some(self.snapshot(view, build, done.key, &done.laid_out, shared))
    }

    /// Forgets what is shown (no client looks at the board any more); kept boards stay. So does the work nobody took yet
    /// where the findings need it (`is_checked`): they are of the design, not of the view.
    pub(crate) fn hide(&mut self, is_checked: bool) {
        self.shown = None;
        if !is_checked {
            self.pending = None;
        }
    }

    fn draw(
        &mut self,
        view: &zap_protocol::ViewKey,
        build: &Build,
        laid_out: &Layout,
        shared: &Shared,
    ) -> Drawn {
        // While a device is put together the last one that was stays.
        let last = self.kept.iter().rev().find_map(|(.., scene)| scene.as_ref());
        if let Some(last) = last.filter(|_| !build.is_assembled()) {
            return last.drawn.clone();
        }
        self.scenes.learn(&laid_out.joins);
        let mut drawn =
            crate::editor::views::board_snapshot(view, build, &laid_out.board, &mut self.scenes, shared);
        if !self.colliding.is_empty() {
            let scene = drawn.scene_mut();
            zap_scene::board::mark_bodies(&mut scene.bodies, &self.colliding);
        }
        drawn
    }

    fn snapshot(
        &mut self,
        view: &zap_protocol::ViewKey,
        build: &Build,
        key: u128,
        laid_out: &Arc<Layout>,
        shared: &Shared,
    ) -> Drawn {
        let scene = self.draw(view, build, laid_out, shared);
        let kept = || Kept {
            labels: Arc::clone(&shared.labels),
            colliding: Arc::clone(&self.colliding),
            dimensions: dimensions(build),
            drawn: scene.clone(),
        };
        let is_whole = build.has_models() && build.is_assembled();
        self.keep(key, laid_out.clone(), is_whole.then(kept));
        scene
    }

    /// The board that the view shows, a preview included.
    pub(crate) fn seen(&self) -> Option<&zap_geom::board::Board> {
        self.shown.as_ref().map(|s| &s.laid_out.board)
    }

    /// Whether the board of `build` is there: laid out already, or taken from the kept ones.
    pub(crate) fn settle(&mut self, build: &Build) -> bool {
        if build.laid_out().is_some() {
            return true;
        }
        let key = build.board_key();
        let kept = self.kept.iter_mut().find(|(k, _, _)| *k == key);
        let is_kept = kept.is_some();
        if let Some((_, board, _)) = kept {
            build.adopt(board.whole());
        }
        is_kept
    }

    fn kept(&mut self, key: u128) -> Option<(Arc<Layout>, Option<Kept>)> {
        let i = self.kept.iter().position(|(k, _, _)| *k == key)?;
        let mut entry = self.kept.remove(i);
        let found = (entry.1.whole(), entry.2.clone());
        self.kept.push(entry);
        Some(found)
    }

    fn keep(&mut self, key: u128, laid_out: Arc<Layout>, scene: Option<Kept>) {
        let board = packed::Board::new(laid_out);
        if let Some(i) = self.kept.iter().position(|(k, _, _)| *k == key) {
            let (_, _, old) = self.kept.remove(i);
            self.kept.push((key, board, scene.or(old)));
        } else {
            self.kept.push((key, board, scene));
        }
        while self.kept.len() > KEPT {
            self.kept.remove(0);
        }

        let old = self.kept.len().saturating_sub(SCENES);
        for (_, _, scene) in &mut self.kept[..old] {
            *scene = None;
        }
        let mut before: Vec<_> = self.kept[..old].iter_mut().map(|(_, board, _)| board).collect();
        packed::pack(&mut before);
    }
}
#[cfg(test)]
mod tests {
    use zap_base::world::{MemoryWorld, Root, VPath, World};
    use zap_build::BuildOptions;
    use zap_lang::project::{ProjectWorld, stdlib::embedded};
    use zap_protocol::ViewKey;
    use zap_protocol::scene::SceneSnapshot;

    use super::*;

    pub(super) fn layout() -> Arc<Layout> {
        let manifest = "[package]\nname = \"case\"\n";
        let world = MemoryWorld::builder()
            .file("zap.toml", manifest)
            .file("main.zap", "module Main() {}\n");
        let world = ProjectWorld::new(world.build().unwrap(), embedded());
        let root = world
            .resolve(&Root::Project, &VPath::new("main.zap").unwrap())
            .unwrap();
        let build = Build::new(Arc::new(world), root, BuildOptions::default());
        Arc::clone(build.layout())
    }

    /// A scene of a routed board of 5,000 parts takes 170 MB.
    #[test]
    fn the_board_shown_and_the_one_before_keep_their_scenes() {
        let laid_out = layout();
        let scene = SceneSnapshot::new(ViewKey::Board, &zap_scene::Scene::default(), vec![], vec![]);
        let drawn = Drawn::unsourced(scene);
        let mut state = BoardState::default();
        let keep = |state: &mut BoardState, key: u128| {
            let kept = Kept {
                labels: Arc::default(),
                colliding: Arc::default(),
                dimensions: Vec::new(),
                drawn: drawn.clone(),
            };
            state.keep(key, Arc::clone(&laid_out), None);
            state.keep(key, Arc::clone(&laid_out), Some(kept));
        };
        for key in 0..12 {
            keep(&mut state, key);
        }
        let with_scene = |state: &BoardState| -> Vec<(u128, bool)> {
            state.kept.iter().map(|(k, _, s)| (*k, s.is_some())).collect()
        };
        let all: Vec<u128> = state.kept.iter().map(|k| k.0).collect();
        assert_eq!(all, (4..12).collect::<Vec<_>>());
        assert!(state.kept(10).is_some_and(|(_, scene)| scene.is_some()));
        assert!(state.kept(5).is_some_and(|(_, scene)| scene.is_none()));
        keep(&mut state, 5);
        let scenes: Vec<u128> = with_scene(&state)
            .into_iter()
            .filter(|s| s.1)
            .map(|s| s.0)
            .collect();
        assert_eq!(scenes, [10, 5]);
    }
}
