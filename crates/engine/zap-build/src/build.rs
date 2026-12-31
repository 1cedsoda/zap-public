//! The one compilation ([`Build`], docs/20 @buildgraph): a snapshot of a project's files and how to read them, and
//! everything that follows from it as queries.
//!
//! ```text
//! world, root, options ─▶ checked ─▶ elaborated ─▶ analysis(checks)
//!                                        └─▶ setup ─▶ board ─▶ rules, fab, step, KiCad
//! ```
//!
//! A query runs when it is first asked and keeps its result; a build never changes. After an edit a front end makes
//! the next build from the next snapshot. What did not change is found again by content ([`zap_lang::incr`],
//! [`LayoutCache`]); only the design model is handed on ([`Build::after`]). Pure: files come through
//! the [`World`] port, and every query may run on any thread.

use std::collections::BTreeMap;
use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};

use crate::currents::CopperCurrents;
use zap_base::diag::{Code, Diagnostic, Diagnostics, FileId, Span};
use zap_base::world::{Date, IdeWorld, World};
use zap_geom::board::content::{Content as _, ContentHasher};
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::board::joins::Found;
use zap_geom::board::relation::{self, About};
use zap_geom::board::room;
use zap_geom::board::signal::Surveyed;
use zap_geom::board::{Board, Footprints, Placements};
use zap_geom::footprint::Body3d;
use zap_geom::layers::FabProfile;
use zap_geom::mech::{Models, Resolved};
use zap_geom::stack::FoldState;
use zap_geom::value::ModelFile;
use zap_io::gerber::bom::{BomSupplier, PartName, bought_as, mark_market, named_part, purchased};
use zap_lang::DefId;
use zap_lang::facts::numbering::{self, Plan};
use zap_lang::facts::production::{self, Campaign, Production};
use zap_lang::facts::{Judged, Kept, Lowered, Statements};
use zap_lang::incr::KeyedProgram;
use zap_lang::outcome::Elaborated;
use zap_lang::project::{Analysis, AnalyzeOptions, DesignRules, LintScope, Manifest, ProjectLinks};
use zap_lang::query::context;
use zap_lang::query::design::{self, Design};
use zap_lang::query::eval::Args;
use zap_lang::query::external::{Modules, Trust};
use zap_lang::query::outside::Outside;
use zap_lang::query::settle::Chosen;
use zap_lang::query::substitute::Place;
use zap_lang::query::value::Callable;
use zap_lang::tokens::semantic_tokens;
use zap_model::Path;
use zap_rules::drc::measure::Laid;
use zap_rules::drc::{Drc, Violation};
use zap_solvers::board::pinned::{FromPins, Outcome, Solve};
use zap_solvers::board::{BoardSetup, LayoutCache, LayoutSolution, layout_design, swap};
use zap_solvers::pcb::lines::FieldLines;
use zap_solvers::schematic::Layouts;
use zap_solvers::schematic::pinned::Arrangement;
use zap_syntax::highlight::Token;

use crate::designate::Numbering;
use crate::device::{Assembly, DeviceBoard};
use crate::fixture::UnderTest;
use crate::models::{Dressed, ModelSource};
use crate::modules::{self, Module, Runtime};
use crate::panel::{Panel, Part};
use crate::pins::PinSet;
use crate::release::Releases;
use crate::routed;
use crate::schematic::ArrangedFrom;
use crate::selection::Selection;
use crate::supply::LockSupplier;
use crate::{kicad, target};
use zap_solvers::library::Libraries;

#[cfg(test)]
mod tests;

/// The files of a project as a build reads them. They must not change while the build lives: an editor hands out a
/// copy of its working state (`MemoryWorld` shares its texts).
pub type Files = Arc<dyn IdeWorld + Send + Sync>;

/// The compiler broke a promise to itself (error, without a place).
pub const INTERNAL: Code = Code("build.internal");
/// How often a result may go unused before the memory of the front ends drops it, in [`Build::next_edit`]s.
const MAX_AGE: usize = 8;
/// Two bodies in each other's way (`std::layout::bodies`).
pub(crate) const COLLISION: Code = Code("mech.collision");

/// What a build is made of besides the files.
#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    /// The projects around this one.
    pub links: ProjectLinks,
    pub lint_scope: LintScope,
    /// The name outputs carry when the manifest states none: the directory's.
    pub name: String,
    /// The context to build in, by name (`--context`), instead of the project's default.
    pub context: Option<String>,
    /// A module to build as its own root in the unnamed context, by its file and name: how one is looked at that no
    /// context uses. The ordinary root when there is no such module.
    pub module: Option<(String, String)>,
    /// The fab target instead of the context's.
    pub target: Option<&'static FabProfile>,
    /// The fab target when neither this nor the context selects one.
    pub fallback_target: Option<&'static FabProfile>,
    /// Part bodies by instance, in place of the stated and the generated ones.
    pub bodies: BTreeMap<Path, Body3d>,
    /// Imports the STEP files the design names; without it they are not shown.
    pub models: Option<Arc<dyn ModelSource>>,
    /// The libraries on this machine that parts can be taken from.
    pub libraries: Option<Arc<dyn Libraries>>,
    /// The results somebody wants solved now.
    pub solve: Solve,
    /// What earlier layouts keep for later ones: speed, never another board.
    pub layouts: Arc<Mutex<LayoutCache>>,
    /// Where the release is looked up that a context compares with.
    pub releases: Option<Arc<dyn Releases>>,
    /// What runs WebAssembly modules, and the trust that is not in the manifest.
    pub code: Runtime,
    /// The design with the parts its source names, whatever is chosen for them: what parts are chosen for.
    pub as_written: bool,
}

impl BuildOptions {
    /// The defaults with the projects around this one.
    pub fn linked(links: ProjectLinks) -> BuildOptions {
        BuildOptions {
            links,
            ..BuildOptions::default()
        }
    }
}

/// Which findings about the design an analysis has besides those of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    /// None: the commands that show or choose something.
    Program,
    /// The footprints of the parts: the commands that make something from the design (`zap build`, `zap export`).
    /// All others have them too.
    Footprints,
    /// What needs no board: the lock (`lock.*`) and stated placements.
    Design,
    /// Stated placements, the design rules and what the routing did not reach, without the lock (`zap drc`).
    Rules,
    /// All of them: `zap check` and every front end once the board is laid out.
    All,
    /// [`Checks::Design`] without the rules over the whole design, for a front end that shows an edit before they have
    /// run: [`Build::design_rule_findings`] has what is missing. All waivers that are idle so far are among them:
    /// [`Build::undecided_waivers`] says of which one nobody knows yet.
    Edit,
}

/// A board and how it was arrived at.
#[derive(Clone, Debug)]
pub struct Layout {
    pub board: Board,
    /// [`zap_solvers::board::PinnedBoard::joins`]; empty for a preview and a panel.
    pub joins: Found,
    pub solution: LayoutSolution,
    /// Where the statements of its copper stood when it was laid out, in the order of [`routed::places`]: a later build
    /// that adopts the layout may have moved them.
    pub places: Vec<Span>,
    /// How the solvers came to it; `None` where nothing is pinned by design ([`Build::pins`]).
    pub pinned: Option<Outcomes>,
}

/// What the placement and the routing of a board say of themselves.
#[derive(Clone, Debug)]
pub struct Outcomes {
    pub place: Outcome,
    pub route: Outcome,
}

/// Design rule findings with levels and waivers applied, and the waivers they used.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleFindings {
    pub found: Vec<Diagnostic>,
    pub used: Vec<Span>,
}

/// A design with the findings of its query core.
type Built = (Option<Design>, Vec<Diagnostic>);
/// A design that was lowered, for the build after the next edit.
#[derive(Clone)]
struct Past {
    program: Arc<KeyedProgram>,
    built: Arc<Built>,
    kept: Arc<Kept>,
    /// Of the design as written, where this one is built with other parts.
    written: Option<Arc<Past>>,
}
/// The one compilation (see the module docs).
pub struct Build {
    files: Files,
    root: FileId,
    options: BuildOptions,
    manifest: OnceLock<Manifest>,
    trust: OnceLock<Trust>,
    checked: OnceLock<Arc<KeyedProgram>>,
    context: OnceLock<Result<Option<DefId>, Diagnostic>>,
    /// The design as written and the second sources that stand in it here; `None` where it is this one.
    written: OnceLock<Option<(Box<Build>, Vec<Chosen>)>>,
    /// The instances that a second source may stand for, by path.
    pub(crate) places: OnceLock<BTreeMap<String, Place>>,
    built: OnceLock<Arc<Built>>,
    production: OnceLock<Option<Production>>,
    elaborated: OnceLock<Arc<Elaborated>>,
    /// The facts behind the layout of `elaborated`.
    statements: OnceLock<Statements>,
    /// What lowering keeps for the build after this one, and how many instances it took anew.
    kept: OnceLock<Option<(Arc<Kept>, usize)>>,
    /// Of the build before this one, until the design is lowered.
    past: Mutex<Option<Past>>,
    /// What the rules over the design find; `None` without one.
    judged: OnceLock<Option<Arc<Judged>>>,
    program_analysis: OnceLock<Arc<Analysis>>,
    analyses: [OnceLock<Arc<Analysis>>; 6],
    setup: OnceLock<BoardSetup>,
    /// The land patterns that the parts of the design make, with what is wrong with them.
    pub(crate) dressed: OnceLock<Dressed>,
    /// Set where this build makes one board of a panel or of a device.
    part: Option<Part>,
    /// Of a design that is a panel; set with `built`.
    pub(crate) panel: OnceLock<Option<Box<Panel>>>,
    /// Of a design of several boards: each of them.
    pub(crate) device: OnceLock<Option<Vec<DeviceBoard>>>,
    pub(crate) assembly: OnceLock<Option<Assembly>>,
    /// Of a design that is a test fixture; set with `built`.
    pub(crate) under_test: OnceLock<Option<Box<UnderTest>>>,
    pub(crate) pins: OnceLock<Option<PinSet>>,
    pub(crate) board_key: OnceLock<u128>,
    /// The build of the release the context names.
    pub(crate) base: OnceLock<Option<Result<Arc<Build>, Diagnostic>>>,
    layout: OnceLock<Arc<Layout>>,
    drc: OnceLock<Option<Arc<Drc>>>,
    /// What the rules asked of the copper, kept beside [`Build::drc`].
    currents: OnceLock<Arc<CopperCurrents>>,
    supplier: OnceLock<Result<Option<LockSupplier>, Diagnostic>>,
    pub(crate) selection: OnceLock<Option<Result<Selection, Diagnostic>>>,
    pub(crate) stocked: OnceLock<crate::series::Stocked>,
    /// What all sheets are arranged with: [`crate::schematic::schematic_options`] without the parameters.
    pub(crate) sheet_options: OnceLock<zap_model::schematic::Options>,
    pub(crate) arrangements: Mutex<BTreeMap<Path, Arc<Arrangement>>>,
    /// [`Build::arrange_after`].
    pub(crate) arranged_before: Mutex<BTreeMap<Path, (ArrangedFrom, Arc<Arrangement>)>>,
    /// Of the builds before this one.
    pub(crate) layouts: Mutex<BTreeMap<Path, Arc<Layouts>>>,
    pub(crate) numbering: OnceLock<Numbering>,
    pub(crate) quote_found: OnceLock<Vec<Diagnostic>>,
    pub(crate) markets: OnceLock<crate::lifecycle::Known>,
    pub(crate) drafted: OnceLock<BTreeMap<zap_model::Path, crate::datasheet::Drafted>>,
}

impl std::fmt::Debug for Build {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Build")
            .field("root", &self.root)
            .field("name", &self.name())
            .finish_non_exhaustive()
    }
}

impl Build {
    /// The program rooted at the file `root` of `files`. Nothing runs yet.
    pub fn new(files: Files, root: FileId, options: BuildOptions) -> Build {
        Build {
            files,
            root,
            options,
            manifest: OnceLock::new(),
            trust: OnceLock::new(),
            checked: OnceLock::new(),
            context: OnceLock::new(),
            written: OnceLock::new(),
            places: OnceLock::new(),
            built: OnceLock::new(),
            production: OnceLock::new(),
            elaborated: OnceLock::new(),
            statements: OnceLock::new(),
            kept: OnceLock::new(),
            past: Mutex::default(),
            judged: OnceLock::new(),
            program_analysis: OnceLock::new(),
            analyses: Default::default(),
            setup: OnceLock::new(),
            dressed: OnceLock::new(),
            part: None,
            panel: OnceLock::new(),
            device: OnceLock::new(),
            assembly: OnceLock::new(),
            under_test: OnceLock::new(),
            pins: OnceLock::new(),
            board_key: OnceLock::new(),
            base: OnceLock::new(),
            layout: OnceLock::new(),
            drc: OnceLock::new(),
            currents: OnceLock::new(),
            supplier: OnceLock::new(),
            selection: OnceLock::new(),
            stocked: OnceLock::new(),
            sheet_options: OnceLock::new(),
            arrangements: Mutex::default(),
            arranged_before: Mutex::default(),
            layouts: Mutex::default(),
            numbering: OnceLock::new(),
            quote_found: OnceLock::new(),
            markets: OnceLock::new(),
            drafted: OnceLock::new(),
        }
    }

    /// The build of one board of the panel that `of` makes, from the same files.
    pub(crate) fn part_of(of: &Build, options: BuildOptions, part: Part) -> Build {
        let build = Build {
            part: Some(part),
            ..Build::new(of.files.clone(), of.root, options)
        };
        let _ = build.checked.set(Arc::clone(of.checked()));
        build
    }

    /// Who uses the pins of a board of a panel.
    pub(crate) fn part_user(&self) -> Option<&str> {
        self.part.as_ref().map(|p| p.user.as_str())
    }
    /// The build after an edit of `before`: speed, never another result. A build that never came to a design passes on
    /// the last one that did.
    #[must_use]
    pub fn after(self, before: &Build) -> Build {
        *self.past.lock().unwrap_or_else(PoisonError::into_inner) = before.lowered();
        self
    }

    fn lowered(&self) -> Option<Past> {
        match self.kept.get() {
            Some(Some((kept, _))) => Some(Past {
                program: Arc::clone(self.checked()),
                built: Arc::clone(self.built.get()?),
                kept: Arc::clone(kept),
                written: match self.written.get() {
                    Some(Some((written, _))) => written.lowered().map(Arc::new),
                    _ => None,
                },
            }),
            _ => self.past.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        }
    }

    /// How many instances lowering took anew; the others are those of the build before. `None` without a design.
    pub fn instances_anew(&self) -> Option<usize> {
        self.elaborated();
        self.kept.get()?.as_ref().map(|(_, anew)| *anew)
    }
    /// Ages what earlier builds left in memory; a front end that builds after every edit calls it once for each.
    pub fn next_edit() {
        zap_lang::incr::evict(MAX_AGE);
    }

    pub fn world(&self) -> &dyn World {
        &*self.files
    }

    pub fn files(&self) -> &Files {
        &self.files
    }

    pub fn root(&self) -> FileId {
        self.root
    }

    pub fn options(&self) -> &BuildOptions {
        &self.options
    }

    /// `zap.toml`; its problems are part of every [`Build::analysis`].
    pub fn manifest(&self) -> &Manifest {
        self.manifest.get_or_init(|| Manifest::of(self.world()).0)
    }

    /// `[package] name`, else the one of the options.
    pub fn name(&self) -> &str {
        self.manifest().name_or(&self.options.name)
    }

    /// The day this build is of: what it makes says so, and waivers expire by it.
    pub fn date(&self) -> Option<Date> {
        self.world().today()
    }

    /// Names and types of the program.
    pub fn checked(&self) -> &Arc<KeyedProgram> {
        self.checked.get_or_init(|| {
            let links = &self.options.links;
            Arc::new(zap_lang::incr::check(self.world(), self.root, links))
        })
    }
    /// Whether the root is the project's main file.
    pub(crate) fn is_main(&self) -> bool {
        let root = self.world().path(self.root);
        root.is_some_and(|p| p.path.to_string() == self.manifest().main())
    }

    /// The context in force (spec 10.1): the one of the options, else `default_context` of the manifest, else `Default`,
    /// else the unnamed one, `None`. An error names a context that does not exist.
    pub(crate) fn context(&self) -> Result<Option<DefId>, Diagnostic> {
        self.context
            .get_or_init(|| {
                let program = &self.checked().checked.program;
                let configured = self.manifest().default_context.as_ref();
                // The default context is about the main file; another root file is looked at on its own.
                let configured = configured
                    .filter(|_| self.is_main())
                    .map(|(name, span)| (name, *span));
                let wanted = self.options.context.as_ref().map(|name| (name, Span::DETACHED));
                match wanted.or(configured) {
                    Some((name, span)) => context::named(program, name)
                        .map(Some)
                        .ok_or_else(|| target::unknown_context(name, span, &self.context_names())),
                    None => Ok(context::default(program)),
                }
            })
            .clone()
    }

    /// The module of the options, if the program has it.
    pub(crate) fn module(&self) -> Option<DefId> {
        if let Some(part) = &self.part {
            return Some(part.of.def);
        }
        let (file, name) = self.options.module.as_ref()?;
        let program = &self.checked().checked.program;
        context::modules(program).into_iter().find(|d| {
            let def = program.def(*d);
            def.name == *name && program.file(def.file).path.path.as_str() == file
        })
    }

    /// The modules of the project that hold others, by file and name, with the design paths where the build has them, in
    /// path order; `""` is the root.
    pub fn blocks(&self) -> Vec<((String, String), Vec<String>)> {
        let program = self.checked();
        let values = program.values(self.outside());
        let program = &program.checked.program;
        let instances = self.design().map_or(&[][..], |d| &d.instances);
        let all = context::modules(program).into_iter();
        let all = all.filter(|def| !values.is_component(*def));
        all.map(|def| {
            let of = program.def(def);
            let file = program.file(of.file).path.path.to_string();
            let mut paths: Vec<_> = instances.iter().filter(|i| i.fragment.module == def).collect();
            paths.sort_by(|a, b| a.path.cmp(&b.path));
            let paths = paths.iter().map(|i| i.path.to_string()).collect();
            ((file, of.name.clone()), paths)
        })
        .collect()
    }
    /// The contexts of the project, those of the main file first.
    pub fn context_names(&self) -> Vec<String> {
        let program = &self.checked().checked.program;
        let mut out: Vec<String> = Vec::new();
        for def in context::all(program) {
            let name = &program.def(def).name;
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }

    /// The name of the context in force; `None` for the unnamed one.
    pub fn context_name(&self) -> Option<String> {
        if self.module().is_some() {
            return None;
        }
        let def = self.context().ok()??;
        Some(self.checked().checked.program.def(def).name.clone())
    }

    /// The statement of the context it is built in; `None` as for [`Build::context_name`].
    pub fn context_statement(&self) -> Option<Span> {
        if self.module().is_some() {
            return None;
        }
        let def = self.context().ok()??;
        Some(self.checked().checked.program.def(def).span)
    }

    /// The campaigns the project states.
    pub fn campaigns(&self) -> Vec<Campaign> {
        production::campaigns(&self.checked().values(self.outside()))
    }

    /// The settings of the context the design is made in; `None` without a design.
    pub fn production(&self) -> Option<&Production> {
        self.production
            .get_or_init(|| {
                Some(production::of(
                    &self.checked().values(self.outside()),
                    self.design()?,
                ))
            })
            .as_ref()
    }

    /// What elaboration may read besides the program: the files, the drawings among them, and the modules that
    /// `[limits]` and `[trust]` let run.
    pub fn outside(&self) -> Outside<'_> {
        let code = &self.options.code;
        Outside {
            world: Some(self.world()),
            drawings: Some(&zap_io::drawing::Reader),
            modules: Modules {
                host: code.host.as_deref(),
                limits: self.manifest().limits,
                trust: Some(self.trust.get_or_init(|| code.trust(self.manifest()))),
            },
            steps: self.manifest().steps,
        }
    }

    /// The WebAssembly modules that the program names, used or not, with where they stand.
    pub fn modules(&self) -> Vec<Module> {
        let program = self.checked();
        let named = program.values(self.outside()).external_modules();
        named
            .into_iter()
            .map(|named| Module::new(named, program, self.manifest()))
            .collect()
    }

    /// The first WebAssembly module that did not give its part of the design, which nothing may be made from then:
    /// whoever reads the result would not see that something is missing.
    pub fn unmade(&self) -> Option<&Diagnostic> {
        let mut found = self.built().1.iter();
        found.find(|d| d.is_error() && d.code.as_str().starts_with("wasm."))
    }

    /// Why nothing may be exported from this build: it ran a module that only this person trusts.
    pub fn preview_only(&self) -> Option<Diagnostic> {
        let design = self.design()?;
        let trust = self.outside().modules.trust?;
        let paths = modules::on_personal_trust(design, trust);
        (!paths.is_empty()).then(|| modules::personal_warning(&paths))
    }

    /// The build of the design as its source has it, which parts are chosen for: this one, unless a second source is
    /// pinned for one of its instances.
    pub fn as_written(&self) -> &Build {
        self.other_parts().map_or(self, |(written, _)| written)
    }

    /// [`Build::as_written`] and the components that the instances are built with instead of those the source names, where
    /// some are.
    fn other_parts(&self) -> Option<&(Box<Build>, Vec<Chosen>)> {
        self.written
            .get_or_init(|| {
                if self.options.as_written || !self.names_components() {
                    return None;
                }
                let options = BuildOptions {
                    as_written: true,
                    ..self.options.clone()
                };
                let written = Build::new(self.files.clone(), self.root, options);
                let _ = written.checked.set(Arc::clone(self.checked()));
                let past = self.past.lock().unwrap_or_else(PoisonError::into_inner).clone();
                if let Some(past) = past.and_then(|p| p.written) {
                    *written.past.lock().unwrap_or_else(PoisonError::into_inner) = Some((*past).clone());
                }
                let chosen = written.chosen_components();
                Some((Box::new(written), chosen))
            })
            .as_ref()
    }

    /// The components that are chosen in place of those the source names; none in a build of the design as written.
    pub(crate) fn components(&self) -> &[Chosen] {
        self.other_parts().map_or(&[], |(_, chosen)| chosen)
    }
    fn built(&self) -> &Built {
        self.built.get_or_init(|| {
            let program = self.checked();
            let outside = self.outside();
            if let Some(part) = &self.part {
                let context = self.context().ok().flatten();
                let made = zap_lang::incr::build_part(program, context, &part.of, &part.chosen, outside);
                return Arc::new(made);
            }
            if let Some(module) = self.module() {
                return Arc::new(zap_lang::incr::build_module(program, module, outside));
            }
            Arc::new(match self.context() {
                Ok(context) => {
                    let past = self.past.lock().unwrap_or_else(PoisonError::into_inner).clone();
                    let earlier = past.as_ref().and_then(|past| past.built.0.as_ref());
                    let chosen = self.components();
                    let build =
                        |given| zap_lang::incr::build(program, context, outside, chosen, given, earlier);
                    let made = build(&[]);
                    let panel = made.0.as_ref().and_then(|design| self.planned(design));
                    let panel = self.panel.get_or_init(|| panel.map(Box::new));
                    match panel {
                        Some(panel) => build(&panel.given),
                        None => {
                            let test = made.0.as_ref().and_then(|design| self.needled(design));
                            let test = self.under_test.get_or_init(|| test.map(Box::new));
                            test.as_ref().map_or(made, |test| build(&test.given))
                        }
                    }
                }
                Err(problem) => (None, vec![problem]),
            })
        })
    }
    /// The instance tree of the program with its fields and nets of every medium; `None` without a module that can be the
    /// root. An instance that a second source is pinned for is built as that one (spec section 10.5).
    pub fn design(&self) -> Option<&Design> {
        self.built().0.as_ref()
    }

    /// The design as written with the parts `chosen`, and what is wrong with it then; `None` where there is no design.
    pub(crate) fn lowered_with(&self, chosen: &[Chosen]) -> Option<Lowered> {
        let program = self.checked();
        let values = program.values(self.outside()).with_chosen(chosen);
        let design = match self.module() {
            Some(module) => design::build_root(&values, module, Args::default()),
            None => design::build_in(&values, self.context().ok()?),
        }?;
        let options = target::footprints(self.target()).options;
        Some(zap_lang::facts::lower(
            &values,
            &design,
            &options,
            self.world().today(),
        ))
    }
    /// The facts behind the lists of the layout.
    pub(crate) fn board_statements(&self) -> Option<&Statements> {
        self.elaborated();
        self.statements.get()
    }

    /// The elaborated design. `elaborated.elaborated` says whether there is one.
    pub fn elaborated(&self) -> &Arc<Elaborated> {
        self.elaborated.get_or_init(|| Arc::new(self.lowered_design()))
    }

    fn lowered_design(&self) -> Elaborated {
        let program = self.checked();
        let values = program.values(self.outside());
        let options = target::footprints(self.target()).options;
        let mut diagnostics = Diagnostics::new();
        diagnostics.extend_iter(program.checked.diagnostics.iter().cloned());
        diagnostics.extend_iter(self.preview_only());
        let Some(design) = self.design() else {
            diagnostics.extend_iter(zap_lang::facts::without_design(&values, &options));
            // A context that does not exist is why there is no design.
            if self.module().is_none() {
                diagnostics.extend_iter(self.context().err());
            }
            return Elaborated {
                diagnostics,
                ..Elaborated::default()
            };
        };
        let lowered = {
            let past = self.past.lock().unwrap_or_else(PoisonError::into_inner).take();
            let earlier = past.as_ref().and_then(|past| {
                let before = past.built.0.as_ref()?;
                program.earlier(&past.program, before, &past.kept)
            });
            zap_lang::facts::lower_design(
                &values,
                design,
                self.target(),
                &options,
                self.world().today(),
                earlier.as_ref(),
            )
        };
        // This runs once for a build, so nothing is there yet.
        let _ = self.kept.set(lowered.kept.map(|kept| (kept, lowered.anew)));
        // Lowering knows the waivers: its findings are those of the query core and its own.
        diagnostics.extend_iter(lowered.diagnostics);
        let _ = self.statements.set(lowered.statements);
        if let Some(what) = &lowered.refused {
            let message = format!("the compiler lost part of the design: {what}");
            diagnostics.push(
                Diagnostic::error(INTERNAL, Span::DETACHED, message)
                    .with_hint("this is a defect of zap, not of the design"),
            );
        }
        Elaborated {
            elaborated: true,
            design: lowered.design,
            nets: lowered.nets,
            netlist_text: lowered.netlist_text,
            meanings: lowered.meanings,
            pin_meanings: lowered.pin_meanings,
            specs: lowered.specs,
            obligations: lowered.obligations,
            declared_in: lowered.declared_in,
            mechanics: lowered.mechanics,
            parts: lowered.parts,
            symbols: lowered.symbols,
            placements: lowered.placements,
            layout: lowered.layout,
            regions: lowered.regions,
            affinities: lowered.affinities,
            purposes: lowered.purposes,
            schematic: lowered.schematic,
            dimensions: lowered.dimensions,
            swaps: lowered.swaps,
            documents: lowered.documents,
            notes: lowered.notes,
            todos: lowered.todos,
            waivers: lowered.waivers,
            diagnostics,
        }
    }
    /// The findings of the rules over the design that need no board, waivers applied and levels not; `None` without a
    /// design. [`Build::elaborated`] is without them.
    pub fn judged(&self) -> Option<&Arc<Judged>> {
        self.judged
            .get_or_init(|| {
                let (program, design) = (self.checked(), self.design()?);
                let values = program.values(self.outside());
                let waivers = &self.elaborated().waivers;
                Some(Arc::new(zap_lang::facts::judge(&values, design, waivers)))
            })
            .as_ref()
    }

    /// What [`Checks::Edit`] leaves out of [`Checks::Design`].
    pub fn design_rule_findings(&self) -> RuleFindings {
        self.judged()
            .map_or_else(RuleFindings::default, |judged| RuleFindings {
                found: zap_lang::project::judged_levels(self.manifest(), judged),
                used: judged.used.clone(),
            })
    }

    /// The analysis of the program alone.
    fn program_analysis(&self, with_rules: bool) -> Arc<Analysis> {
        let options = AnalyzeOptions {
            links: self.options.links.clone(),
            lint_scope: self.options.lint_scope,
        };
        let rules = match with_rules {
            false => DesignRules::Pending,
            true => DesignRules::Judged(self.judged().map(|j| &**j)),
        };
        let elaborated = Arc::clone(self.elaborated());
        let program = self.checked();
        let names = |file| program.names(file);
        Arc::new(zap_lang::project::analyze_with(
            self.world(),
            self.root,
            elaborated,
            zap_lang::lint::Linted {
                checked: &program.checked,
                names: &names,
            },
            rules,
            &options,
        ))
    }

    /// The findings, with the manifest's levels and the design's waivers, in path order.
    pub fn analysis(&self, checks: Checks) -> &Arc<Analysis> {
        self.analyses[checks as usize].get_or_init(|| {
            let world = self.world();
            // Whether a waiver is of use, all that runs here has a say in; so what is left out is decided at the end.
            let program = match checks {
                Checks::Edit => self.program_analysis(false),
                _ => Arc::clone(self.whole_program()),
            };
            if checks == Checks::Program {
                let mut out = Analysis::clone(&program);
                self.without_undecided(checks, &mut out);
                return Arc::new(out);
            }
            let with_board = matches!(checks, Checks::Rules | Checks::All);
            let stated = Placements::from_placed(&self.elaborated().placements);
            let mut found = Vec::new();
            if self.elaborated().elaborated {
                let design = &self.elaborated().design;
                found.extend(zap_geom::board::findings(design, &self.setup().footprints));
            }
            if checks == Checks::Footprints {
                let mut out = program.judged(world, found, &stated);
                self.without_undecided(checks, &mut out);
                return Arc::new(out);
            }
            if self.elaborated().elaborated {
                // The lock is about the contexts; a module on its own is in none.
                if checks != Checks::Rules && self.module().is_none() {
                    found.extend(target::lock_findings(
                        world,
                        &self.elaborated().design,
                        &self.pinned_paths(),
                    ));
                    found.extend(self.series_findings());
                    found.extend(self.selection_findings());
                    found.extend(self.limit_findings());
                    found.extend(self.market_findings());
                    found.extend(self.verification_findings());
                    found.extend(self.unknown_limits());
                    found.extend(self.unconfirmed());
                    found.extend(modules::lock_findings(world, &self.modules()));
                    found.extend(self.context_supply().into_iter().flat_map(|(_, missing)| missing));
                }
                found.extend(self.designators().findings.iter().cloned());
                found.extend(target::drawing_findings(self.elaborated()));
                found.extend(self.sheet_findings());
                found.extend(self.relation_findings(About::Stated));
            }
            if with_board {
                found.extend(self.copper_findings());
                found.extend(self.pin_findings());
                found.extend(self.relation_findings(About::Solved));
                if checks == Checks::All {
                    found.extend(self.change_findings());
                }
            }
            let placements = if with_board {
                &self.layout().board.placements
            } else {
                &stated
            };
            let mut out = program.judged(world, found, placements);
            self.drop_decided(&mut out);
            // A front end that shows an edit has the rest of the rules to come.
            if checks != Checks::Edit {
                self.without_undecided(checks, &mut out);
            }
            Arc::new(out)
        })
    }

    /// The findings of the program and its rules, all waivers that are idle so far among them.
    pub(crate) fn whole_program(&self) -> &Arc<Analysis> {
        self.program_analysis.get_or_init(|| self.program_analysis(true))
    }

    /// The fab target: the one of the options, else the context's, else the fallback of the options.
    pub fn target(&self) -> Option<&FabProfile> {
        if let Some(target) = self.options.target {
            return Some(target);
        }
        let stated = self.production().and_then(|p| p.target.as_ref());
        stated.or(self.options.fallback_target)
    }

    /// The STEP files that the bodies of the design name, each with the first instance that shows it and where.
    pub fn model_files(&self) -> BTreeMap<ModelFile, (Path, Span)> {
        self.elaborated().mechanics.files()
    }

    /// The project's footprints with the stated bodies, those of files as far as `models` has them.
    pub(crate) fn footprints(&self, models: &Models) -> Footprints {
        let elaborated = self.elaborated();
        let mut footprints = target::project_footprints(self.world(), &elaborated.design, self.target());
        footprints.parts.clone_from(&*elaborated.parts);
        // A solid of the design whose geometry the kernel cannot compute is a finding of the design already.
        let Resolved { parts, fixtures } = elaborated.mechanics.resolve(models).unwrap_or_default();
        footprints.bodies = parts;
        footprints.bodies.extend(self.options.bodies.clone());
        footprints.fixtures = fixtures;
        footprints
    }

    /// What the board is laid out with: the target's stackup and rules, the project's footprints and part bodies,
    /// the reference designators of its lock.
    pub fn setup(&self) -> &BoardSetup {
        self.setup.get_or_init(|| BoardSetup {
            designators: Some(self.designators().print.clone()),
            ..self.bare_setup()
        })
    }

    /// The key of everything the board and its view read: two builds with one key have the same board. For caches inside
    /// one process.
    pub fn board_key(&self) -> u128 {
        *self.board_key.get_or_init(|| {
            let e = self.elaborated();
            let mut into = ContentHasher::default();
            e.design.content(&mut into);
            e.placements.content(&mut into);
            e.layout.content(&mut into);
            into.debug(&e.affinities);
            into.debug(&e.purposes);
            into.debug(&e.mechanics);
            self.setup().content(&mut into);
            let mut pins = Fingerprint::new();
            // The view tells its clients, who hold a dragged part against it; the setup has only the routing default.
            self.target().map(|t| t.min_clearance).hash(&mut into);
            self.pins_fingerprint(&mut pins);
            for board in self.panel().into_iter().flat_map(|p| &p.boards) {
                board.board_key().hash(&mut into);
            }
            for board in self.device().unwrap_or_default() {
                board.build.board_key().hash(&mut into);
            }
            into.write_u128(pins.finish());
            into.key()
        })
    }
    /// [`Build::setup`] without designators, which may need the places of the parts.
    fn bare_setup(&self) -> BoardSetup {
        BoardSetup {
            footprints: self.footprints(&Models::new()),
            ..BoardSetup::of(self.target()).with_regions(self.elaborated().regions.clone())
        }
    }

    /// What the board is laid out from.
    fn pins_or_none(&self) -> FromPins<'_> {
        self.pins()
            .map_or_else(FromPins::none, |pins| pins.from(&self.options.solve))
    }
    /// Where the parts lie, without wires and texts.
    pub(crate) fn placements(&self) -> Placements {
        let e = self.elaborated();
        let setup = self.bare_setup();
        zap_solvers::board::pinned::placements(
            &e.design,
            &e.placements,
            &e.layout,
            &e.affinities,
            &setup,
            &self.pins_or_none(),
        )
    }

    /// What the context in force says about designators; `None` without a design.
    pub(crate) fn numbering_plan(&self) -> Option<Plan> {
        let values = self.checked().values(self.outside());
        let design = self.design()?;
        Some(numbering::plan(&values, design, &self.elaborated().design))
    }

    /// What a function of the context makes of parts and their numbers.
    pub(crate) fn texts_by(
        &self,
        plan: &Plan,
        f: &Callable,
        numbers: &[(usize, u32)],
    ) -> (Vec<Option<String>>, Vec<Diagnostic>) {
        match self.design() {
            Some(design) => plan.texts(&self.checked().values(self.outside()), design, f, numbers),
            None => (Vec::new(), Vec::new()),
        }
    }

    /// The board: parts placed, tracks routed, zones poured. Slow on a routed design.
    pub fn layout(&self) -> &Arc<Layout> {
        self.layout.get_or_init(|| {
            if let Some(panel) = self.panel() {
                return Arc::new(self.composed(panel));
            }
            if self.device().is_some() {
                return Arc::new(self.without_board());
            }
            let e = self.elaborated();
            // The cache changes how fast, never what: a layout that finds it in use does without.
            let mut fresh = LayoutCache::default();
            let mut held = match self.options.layouts.try_lock() {
                Ok(guard) => Some(guard),
                Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
                Err(TryLockError::WouldBlock) => None,
            };
            let cache = held.as_deref_mut().unwrap_or(&mut fresh);
            let made = layout_design(
                &e.design,
                &e.placements,
                &e.layout,
                &e.affinities,
                self.setup(),
                cache,
                &self.pins_or_none(),
            );
            let (place, route) = (made.place, made.route);
            Arc::new(Layout {
                board: made.board,
                joins: made.joins,
                solution: made.solution,
                places: routed::places(&e.layout),
                pinned: self.pins().map(|_| Outcomes { place, route }),
            })
        })
    }

    /// Lays out this board and the much alike one of `other`, faster than each by itself: the zones start from the pours of
    /// the other one. The two builds share no cache.
    pub fn layout_beside(&self, other: &Build) {
        if self.layout.get().is_some() || Arc::ptr_eq(&self.options.layouts, &other.options.layouts) {
            return;
        }
        other.layout();
        let pours = other.held_layouts().pours();
        *self.held_layouts() = pours;
        self.layout();
        // Nobody edits what is compared.
        *self.held_layouts() = LayoutCache::default();
    }

    fn held_layouts(&self) -> MutexGuard<'_, LayoutCache> {
        self.options
            .layouts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes `layout` for the board: an earlier build laid out the same design with the same [`Build::setup`]
    /// ([`Build::board_key`]). Without effect once this build has a board.
    pub fn adopt(&self, layout: Arc<Layout>) {
        let _ = self.layout.set(layout);
    }

    /// The board when it is there already.
    pub fn laid_out(&self) -> Option<&Arc<Layout>> {
        self.layout.get()
    }

    /// What the rules have to say to whoever orders the board, once they have run: it does not run them.
    pub(crate) fn notes(&self) -> Vec<Diagnostic> {
        let drc = self.drc.get().and_then(Option::as_ref);
        drc.map_or_else(Vec::new, |d| d.notes.iter().map(Violation::diagnostic).collect())
    }
    /// The design rules of the target on the board; `None` without a target or a design. They are the `check` modules of
    /// std, of the project and of its packages. They look at the bodies, too, so this imports the STEP files that are not
    /// there yet.
    pub fn drc(&self) -> Option<&Arc<Drc>> {
        self.drc
            .get_or_init(|| {
                let e = self.elaborated();
                // Each board of a device is judged as it is alone.
                let target = self
                    .target()
                    .filter(|_| e.elaborated && self.device().is_none())?;
                let board = &self.layout().board;
                // What a file shows can be in the way as well.
                let footprints = if self.model_files().is_empty() {
                    &self.setup().footprints
                } else {
                    &self.with_models().footprints
                };
                let laid = Laid::new(&e.design, board, &e.layout, footprints)
                    .made_by(target.process.as_deref())
                    .with_lines(&FieldLines);
                let drc = self.drc_of(&laid).map(Arc::new);
                if let Some(statements) = self.statements.get() {
                    let _ = self.currents.set(Arc::new(CopperCurrents::of(statements, &laid)));
                }
                drc
            })
            .as_ref()
    }

    /// What the design states of the direct current through its nets.
    pub fn rails(&self) -> &[zap_lang::facts::Rail] {
        self.board_statements().map_or(&[], Statements::rails)
    }

    /// The direct current through the copper, as the design rules see it. Without a target no rule runs, but the copper
    /// carries what it carries. `None` without a design.
    pub fn currents(&self) -> Option<&Arc<CopperCurrents>> {
        if self.drc().is_some() {
            return self.currents.get();
        }
        let e = self.elaborated();
        let statements = self
            .statements
            .get()
            .filter(|_| e.elaborated && self.device().is_none())?;
        Some(self.currents.get_or_init(|| {
            let laid = Laid::new(
                &e.design,
                &self.layout().board,
                &e.layout,
                &self.setup().footprints,
            );
            Arc::new(CopperCurrents::of(statements, &laid))
        }))
    }
    /// The bodies in each other's way in the fold state `state` that a finding is about, one that nobody waived: for a
    /// view of that state. A finding is about all states, so those of this one are asked for again.
    pub fn collisions(&self, state: &FoldState) -> Vec<(Path, Option<Path>)> {
        let Some(drc) = self.drc() else {
            return Vec::new();
        };
        let e = self.elaborated();
        let board = &self.layout().board;
        let is_found = |v: &&Violation| {
            let alone = Drc {
                target: drc.target.clone(),
                violations: vec![(*v).clone()],
                notes: Vec::new(),
            };
            let mut found = target::drc_findings(self.manifest(), &alone);
            found.retain(|d| d.code == COLLISION);
            zap_lang::project::waive(&e.waivers, &mut found, &board.placements);
            !found.is_empty()
        };
        let hits = drc.violations.iter().filter(|v| v.code == COLLISION);
        let hits: Vec<&Violation> = hits.filter(is_found).collect();
        if hits.is_empty() {
            return Vec::new();
        }
        let footprints = &self.with_models().footprints;
        let here = zap_rules::drc::colliding(&e.design, board, &e.layout, footprints, state);
        let is_hit = |(a, b): &(Path, Option<Path>)| {
            hits.iter().any(|v| {
                v.paths.len() == 1 + usize::from(b.is_some())
                    && std::iter::once(a).chain(b).all(|p| v.paths.contains(p))
            })
        };
        here.into_iter().filter(is_hit).collect()
    }
    /// The design rules of the target asked of `measured`, a board of this design that may be a changed one; `None`
    /// without a target or a design.
    pub fn drc_of(&self, measured: &dyn Surveyed) -> Option<Drc> {
        let target = self.target().filter(|_| self.elaborated().elaborated)?;
        let (program, design) = (self.checked(), self.design()?);
        let board = &self.layout().board;
        let found = zap_lang::facts::over_board(
            &program.values(self.outside()),
            design,
            self.statements.get()?,
            measured,
            &board.stackup.copper(),
            target,
        );
        Some(target::found_on_board(board, target, found))
    }

    /// The findings that need the board (of [`Build::drc`], of its routing, of the pins and of the release) alone, for a
    /// front end that shows [`Checks::Design`] while the board is laid out: together they are [`Checks::All`].
    pub fn rule_findings(&self) -> RuleFindings {
        let mut found = self.copper_findings();
        found.extend(self.pin_findings());
        found.extend(self.relation_findings(About::Solved));
        found.extend(self.change_findings());
        let used = zap_lang::project::waive(
            &self.elaborated().waivers,
            &mut found,
            &self.layout().board.placements,
        );
        zap_lang::project::once(&mut found);
        RuleFindings { found, used }
    }

    /// `layout.relation` for the relations between stated places, or for those about a part that the
    /// solver placed and about tracks. Without one of these nothing is laid out.
    fn relation_findings(&self, about: About) -> Vec<Diagnostic> {
        if about == About::Solved && self.device().is_some() {
            return Vec::new();
        }
        let e = self.elaborated();
        let stated = Placements::from_placed(&e.placements);
        let footprints = &self.setup().footprints;
        let judged = |placements| {
            let on = (placements, footprints);
            let mut found = relation::findings(&e.design, &e.layout, &e.purposes, on, &stated, about);
            found.extend(room::findings(&e.design, &e.layout, on, &stated, about));
            found
        };
        match about {
            About::Stated => judged(&stated),
            About::Solved => {
                let mut found = Vec::new();
                if relation::needs_solver(&e.design, &e.layout, &stated) {
                    found = judged(&self.layout().board.placements);
                }
                if !e.layout.track_relations.is_empty() {
                    let board = &self.layout().board;
                    found.extend(relation::tracks::findings(
                        &e.design, &e.layout, board, footprints,
                    ));
                }
                found
            }
        }
    }
    /// The relations of a board of a device about what the solver placed.
    pub(crate) fn solved_relations(&self) -> Vec<Diagnostic> {
        self.relation_findings(About::Solved)
    }

    /// Which members of the swap groups should trade their nets on the board as it is laid out.
    pub fn swaps(&self) -> Vec<swap::SwapProposal> {
        let e = self.elaborated();
        if e.swaps.is_empty() {
            return Vec::new();
        }
        let zones = &e.layout.zones;
        let netlist = e.design.netlist();
        let nets = netlist.nets().iter();
        let poured = nets.filter(|n| zones.iter().any(|z| n.members.contains(&z.net)));
        let poured = poured.flat_map(|n| n.pins.iter().cloned()).collect();
        swap::propose(&swap::SwapInput {
            design: &e.design,
            placements: &self.layout().board.placements,
            footprints: &self.setup().footprints,
            groups: &e.swaps,
            poured: &poured,
        })
    }

    /// The classes of the tokens of `file` by what its names mean. A file the program does not read is taken for a
    /// program of its own.
    pub fn tokens(&self, file: FileId) -> Vec<Token> {
        let own = self.checked();
        if own.checked.program.files.iter().any(|f| f.id == file) {
            return semantic_tokens(&own.checked, file);
        }
        let links = &self.options.links;
        let alone = zap_lang::incr::check(self.world(), file, links);
        semantic_tokens(&alone.checked, file)
    }

    /// The nets in the reference format (spec section 16).
    pub fn netlist(&self) -> &str {
        &self.elaborated().netlist_text
    }

    /// The nets as a KiCad netlist.
    pub fn kicad_netlist(&self) -> String {
        let source = self.world().path(self.root).map(|p| p.path.to_string());
        kicad::netlist(
            self.elaborated(),
            &self.setup().footprints,
            &source.unwrap_or_default(),
        )
    }

    /// The board as a `.kicad_pcb`.
    pub fn kicad_board(&self) -> String {
        kicad::board(
            &self.elaborated().design,
            &self.layout().board,
            &self.setup().footprints,
        )
    }

    /// The pinned parts and what they were chosen from: how the parts are bought. An error when one cannot be read.
    pub fn supplier(&self) -> Result<Option<&LockSupplier>, Diagnostic> {
        self.supplier
            .get_or_init(|| match self.selection() {
                Some(Ok(selection)) => Ok(Some(LockSupplier {
                    lock: selection.lock.clone(),
                    supply: selection.supply.clone(),
                    named: self.named_parts(),
                })),
                Some(Err(problem)) => Err(problem.clone()),
                None => Ok(None),
            })
            .as_ref()
            .map(Option::as_ref)
            .map_err(Clone::clone)
    }

    /// What the instance at `path` is bought as ([`bought_as`]); with an unreadable lock what the design names.
    pub fn bought(&self, path: &Path) -> Option<PartName> {
        let supplier = self.supplier().ok().flatten().map(|s| s as &dyn BomSupplier);
        bought_as(&self.elaborated().design, path, supplier)
    }

    /// The parts that the source names, by instance.
    fn named_parts(&self) -> BTreeMap<String, PartName> {
        let design = &self.as_written().elaborated().design;
        let named = |path: &Path| Some((path.to_string(), named_part(design, path)?));
        design.instances().keys().filter_map(named).collect()
    }
    /// The bill of materials, by designator; with what the lock buys when it can be read.
    pub fn bom(&self, options: &zap_base::units::DisplayOptions) -> Vec<zap_io::gerber::bom::BomLine> {
        let mut lines = self.purchase(options);
        zap_io::gerber::bom::designate(&mut lines, &self.designators().assembly);
        lines
    }

    /// [`Build::bom`] with the design paths of the parts in place of their designators.
    pub(crate) fn purchase(
        &self,
        options: &zap_base::units::DisplayOptions,
    ) -> Vec<zap_io::gerber::bom::BomLine> {
        // Without the lock where nobody can read it; the check says so.
        let supplier = self.supplier().ok().flatten().map(|s| s as &dyn BomSupplier);
        let design = &self.elaborated().design;
        let mut lines = purchased(
            design,
            &self.setup().footprints,
            options,
            &self.stage_parts(),
            supplier,
        );
        mark_market(&mut lines, self.market_texts());
        lines
    }

    /// The manufacturing files: Gerbers, drills, placement, BOM, with the designators of the assembly. None where
    /// they do not tell the parts apart.
    pub fn fab(&self, options: &zap_io::gerber::Options) -> Result<zap_io::gerber::Fab, Diagnostic> {
        self.with_fab_input(|input| zap_io::gerber::export(input, options))
    }

    /// What this build puts on its board, as the variant `name` of an IPC-2581 file, with what collecting it found. None
    /// where [`Build::fab`] makes none.
    pub fn variant(
        &self,
        name: &str,
        options: &zap_io::gerber::Options,
    ) -> Result<(zap_io::gerber::ipc2581::Variant, Vec<Diagnostic>), Diagnostic> {
        self.with_fab_input(|input| zap_io::gerber::variant(input, options, name))
    }

    fn with_fab_input<T>(&self, make: impl FnOnce(&zap_io::gerber::FabInput) -> T) -> Result<T, Diagnostic> {
        if let Some(why) = self.is_made_in_parts() {
            return Err(why);
        }
        if let Some(clash) = self.assembly_clash() {
            return Err(clash);
        }
        let wrong = self.designators().findings.iter().find(|d| d.is_error());
        if let Some(wrong) = wrong {
            return Err(wrong.clone());
        }
        let design = &self.elaborated().design;
        let setup = self.setup();
        let stages = self.stage_parts();
        let input = zap_io::gerber::FabInput {
            stages: &stages,
            supply: self.supplier()?.map(|s| s as &dyn BomSupplier),
            markets: Some(self.market_texts()),
            designators: Some(&self.designators().assembly),
            breaks: &self.elaborated().layout.break_lines,
            scores_apart: self.panel().is_some_and(|p| p.scores_apart),
            ..zap_io::gerber::FabInput::new(self.name(), design, &self.layout().board, &setup.footprints)
        };
        Ok(make(&input))
    }

    /// The populated board as STEP in one fold state: the bare board with its holes and the part bodies, one product
    /// per body.
    pub fn step(&self, options: &zap_io::step::Options, fold: &FoldState) -> zap_io::step::Step {
        let dressed = self.with_models();
        let input = zap_io::step::StepInput {
            name: self.name(),
            design: &self.elaborated().design,
            board: &self.layout().board,
            footprints: &dressed.footprints,
            designators: Some(&self.designators().assembly),
            supply: self.supplier().ok().flatten().map(|s| s as &dyn BomSupplier),
            fold,
        };
        let mut step = zap_io::step::export(&input, options);
        step.diagnostics.extend(dressed.found.iter().cloned());
        step
    }
}
