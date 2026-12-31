//! The phases and how one size is measured.
//!
//! Every repetition starts from the same generated text and builds every intermediate result again; only
//! the call of the phase itself is inside the clock. Inputs a phase needs (sources, the elaborated design,
//! the sketch, the strokes) are made before its clock starts and dropped after it stopped.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zap_base::diag::{Diagnostic, FileId, Severity, Span};
use zap_base::num::{Nm, Point2};
use zap_base::world::{MANIFEST, MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::board::{Board, Placements};
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_geom::layers::{FabProfile, Stackup};
use zap_geom::poly::Shape as Region;
use zap_geom::sketch::{AnchorRole, Constraint, ConstraintKind, Entity, Ref, Segment, Sketch, Target};
use zap_geom::solve::{Solution, SolveOptions};
use zap_lang::incr;
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::context;
use zap_lang::query::outside::Outside;
use zap_model::Path;
use zap_scene::schematic::Measures;
use zap_test::designs::{self, Design, Shape};

use super::error::BenchError;

const MM: i64 = 1_000_000;

/// A timed phase, in the order of the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    /// `zap_syntax` on every project and std file.
    Parse,
    /// [`Build::elaborated`] from nothing: check, build, settling and the design model, as `zap check` runs it.
    Elaborate,
    /// The same after one file changed: everything the answer to an edit waits for.
    Edit,
    /// The netlist reference text of the derived nets.
    Netlist,
    /// `zap_model::schematic`: the root sheet and the sheet of every block.
    Schematic,
    /// `zap_scene::board::build_scene` with every placement.
    Board,
    /// `zap_solvers::board::tracks::route_board` with `route(all)` on that board: every net of the design routed by the
    /// negotiated grid router, on two layers with vias.
    Route,
    /// [`Build::layout`] of [`designs::routed`]: its stated tracks laid and its two zones poured.
    Layout,
    /// [`Build::drc`] on that board against `JlcpcbStandard2L`: the rules of std.
    Drc,
    /// `zap_geom::solve` on the synthetic sketch.
    Solve,
    /// `zap_geom::poly`: the union of all track strokes.
    Poly,
    /// `zap_lang::incr`: the first check of the design.
    Check,
    /// `zap_lang::incr`: that check and the first build.
    LangCold,
    /// `zap_lang::packages` and `symbols`: the land patterns and drawings of that design.
    LangParts,
    /// `zap_lang::incr`: the check after one file changed.
    LangCheck,
    /// `zap_lang::incr`: that check and the build after it, the whole answer to the edit.
    LangEdit,
    /// The land patterns and drawings after that edit.
    LangPartsEdit,
    /// `spec/corpus/sensor_node.zap`: the first check and build.
    LangNode,
    /// The land patterns and drawings of the sensor node after it.
    LangNodeParts,
}

impl Phase {
    pub const ALL: [Phase; 19] = [
        Phase::Parse,
        Phase::Elaborate,
        Phase::Edit,
        Phase::Netlist,
        Phase::Schematic,
        Phase::Board,
        Phase::Route,
        Phase::Layout,
        Phase::Drc,
        Phase::Solve,
        Phase::Poly,
        Phase::Check,
        Phase::LangCold,
        Phase::LangParts,
        Phase::LangCheck,
        Phase::LangEdit,
        Phase::LangPartsEdit,
        Phase::LangNode,
        Phase::LangNodeParts,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Phase::Parse => "parse",
            Phase::Check => "check",
            Phase::Elaborate => "elaborate",
            Phase::Edit => "edit",
            Phase::Netlist => "netlist",
            Phase::Schematic => "schematic",
            Phase::Board => "board",
            Phase::Route => "route",
            Phase::Layout => "layout",
            Phase::Drc => "drc",
            Phase::Solve => "solve",
            Phase::Poly => "poly",
            Phase::LangCold => "lang_cold",
            Phase::LangParts => "lang_parts",
            Phase::LangCheck => "lang_check",
            Phase::LangEdit => "lang_edit",
            Phase::LangPartsEdit => "lang_parts_edit",
            Phase::LangNode => "lang_node",
            Phase::LangNodeParts => "lang_node_parts",
        }
    }
}

/// A size to measure: the project shape and the sizes of the geometry workloads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Size {
    pub name: String,
    pub shape: Shape,
    /// Rectangles of the synthetic sketch (four constrained segments each).
    pub rects: usize,
    /// Track strokes of the polygon union.
    pub tracks: usize,
}

impl Size {
    /// About 50 instances.
    pub fn small() -> Size {
        Size::custom(1, 1).named_as("small")
    }

    /// About 500 instances.
    pub fn medium() -> Size {
        Size::custom(10, 4).named_as("medium")
    }

    /// About 5000 instances.
    pub fn large() -> Size {
        Size::custom(104, 16).named_as("large")
    }

    /// `blocks` blocks of eight channels in `files` block modules. The geometry workloads scale with the design: a
    /// rectangle per ten instances, two tracks per instance.
    pub fn custom(blocks: usize, files: usize) -> Size {
        let shape = Shape {
            blocks: blocks.max(1),
            files: files.max(1),
            channels: 8,
        };
        let instances = shape.instances();
        Size {
            name: "custom".to_owned(),
            shape,
            rects: (instances / 10).max(5),
            tracks: instances * 2,
        }
    }

    fn named_as(self, name: &str) -> Size {
        Size {
            name: name.to_owned(),
            ..self
        }
    }

    /// `small`, `medium` or `large`.
    pub fn named(name: &str) -> Option<Size> {
        match name {
            "small" => Some(Size::small()),
            "medium" => Some(Size::medium()),
            "large" => Some(Size::large()),
            _ => None,
        }
    }
}

/// Everything measured for one size.
#[derive(Clone, Debug)]
pub struct Measurement {
    pub size: Size,
    pub repeat: usize,
    /// Project files (std not counted), their lines and bytes.
    pub files: usize,
    pub lines: usize,
    pub bytes: usize,
    /// Elaborated instances and derived nets.
    pub instances: usize,
    pub nets: usize,
    /// Wall-clock time of every repetition, per phase.
    pub samples: BTreeMap<Phase, Vec<Duration>>,
    /// Error diagnostics of any phase (`phase: code: message`), from the first repetition.
    pub errors: Vec<String>,
    /// Warnings of check, elaboration and board, from the first repetition.
    pub warnings: usize,
    /// The queries the edit ran again.
    pub runs: incr::Counts,
    /// How the sheets of the schematic phase read, all together; nothing with the queries of the language alone.
    pub sheets: Option<Measures>,
}

/// Measures `size` `repeat` times (at least once); only the queries of the language with `only_lang`.
pub fn measure(size: &Size, repeat: usize, only_lang: bool) -> Result<Measurement, BenchError> {
    let design = designs::blocks(&size.shape);
    let routed = designs::routed(&size.shape);
    let sketch = sketch(size.rects)?;
    let strokes = strokes(size.tracks)?;
    let texts = || design.files.iter().map(|(_, text)| text);
    let mut measurement = Measurement {
        size: size.clone(),
        repeat: repeat.max(1),
        files: design.files.len(),
        lines: texts().map(|t| t.lines().count()).sum(),
        bytes: texts().map(String::len).sum(),
        instances: 0,
        nets: 0,
        samples: BTreeMap::new(),
        errors: Vec::new(),
        warnings: 0,
        runs: incr::Counts::default(),
        sheets: None,
    };
    if !only_lang {
        measurement.sheets = Some(sheets(&size.shape, &design)?);
    }
    for rep in 0..repeat.max(1) {
        let mut times = Vec::new();
        let mut findings = Findings::default();
        let queried = queries(&design, &mut times, &mut findings)?;
        measurement.runs = queried.runs;
        measurement.instances = queried.instances;
        if !only_lang {
            measurement.nets = whole(&size.shape, &design, &mut times, &mut findings)?;
            finished(&routed, &mut times, &mut findings)?;
            geometry(&sketch, &strokes, &mut times, &mut findings);
        }
        for (phase, time) in times {
            measurement.samples.entry(phase).or_default().push(time);
        }
        if rep == 0 {
            measurement.errors = findings.errors;
            measurement.warnings = findings.warnings;
        }
    }
    Ok(measurement)
}

/// The measures of the root sheet and the sheet of every block, arranged from nothing.
fn sheets(shape: &Shape, design: &Design) -> Result<Measures, BenchError> {
    let build = build(design, false, None)?;
    let realizer = zap_session::schematic::Realizer::of(build.elaborated());
    let blocks = (0..shape.blocks).map(|i| Path::root().child(format!("g{i}")));
    let mut all = Measures::default();
    for sheet in std::iter::once(Path::root()).chain(blocks) {
        all += Measures::of(&realizer.realize(&sheet, &zap_model::schematic::Options::default()));
    }
    Ok(all)
}

/// Collects errors and counts warnings, labelled with the phase.
#[derive(Default)]
struct Findings {
    errors: Vec<String>,
    warnings: usize,
}

impl Findings {
    fn add<'a>(&mut self, phase: Phase, diagnostics: impl IntoIterator<Item = &'a Diagnostic>) {
        for d in diagnostics {
            match d.severity {
                Severity::Error => {
                    let at = d.path.as_deref().map(|p| format!(" at {p}")).unwrap_or_default();
                    self.errors
                        .push(format!("{}: {}: {}{at}", phase.name(), d.code, d.message));
                }
                Severity::Warning => self.warnings += 1,
                _ => {}
            }
        }
    }
}

fn timed<T>(times: &mut Vec<(Phase, Duration)>, phase: Phase, call: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = black_box(call());
    times.push((phase, start.elapsed()));
    out
}

fn vpath(path: &str) -> Result<VPath, BenchError> {
    VPath::new(path).map_err(|_| BenchError::path(path.to_owned()))
}

/// The files of a design with std, with its one edit or without; and its root.
fn world(design: &Design, edited: bool) -> Result<(ProjectWorld<MemoryWorld>, FileId), BenchError> {
    let (changed, to) = &design.edit;
    let files = MemoryWorld::builder().file(MANIFEST, "[package]\nname = \"bench\"\n");
    let files = design.files.iter().fold(files, |b, (path, text)| {
        let text = if edited && path == changed { to } else { text };
        b.file(path.clone(), text.clone())
    });
    let files = files.build().map_err(|e| BenchError::world(e))?;
    let world = ProjectWorld::new(files, embedded());
    let root = world
        .resolve(&Root::Project, &vpath(design.root)?)
        .map_err(|e| BenchError::world(e))?;
    Ok((world, root))
}

/// The build of a design, of which nothing ran yet.
pub fn build(
    design: &Design,
    edited: bool,
    target: Option<&'static FabProfile>,
) -> Result<Build, BenchError> {
    let (world, root) = world(design, edited)?;
    let options = BuildOptions {
        target,
        ..BuildOptions::default()
    };
    Ok(Build::new(Arc::new(world), root, options))
}

/// From the texts to a routed board, each phase on what the one before made. Returns the number of nets.
fn whole(
    shape: &Shape,
    design: &Design,
    times: &mut Vec<(Phase, Duration)>,
    findings: &mut Findings,
) -> Result<usize, BenchError> {
    let std = embedded();
    let texts: Vec<&str> = design.files.iter().chain(&std).map(|(_, t)| t.as_str()).collect();
    let parses = timed(times, Phase::Parse, || {
        let files = (0u32..).map(FileId).zip(&texts);
        files
            .map(|(id, text)| zap_syntax::parse(id, text))
            .collect::<Vec<_>>()
    });
    for parse in &parses {
        findings.add(Phase::Parse, parse.diagnostics());
    }
    drop(parses);

    let first = build(design, false, None)?;
    let elaborated = timed(times, Phase::Elaborate, || Arc::clone(first.elaborated()));
    findings.add(Phase::Elaborate, elaborated.diagnostics.iter());
    if !elaborated.elaborated {
        findings.errors.push("elaborate: there is no design".to_owned());
    }
    let next = build(design, true, None)?;
    let edited = timed(times, Phase::Edit, || {
        let next = next.after(&first);
        next.elaborated();
        next
    });
    let errors: Vec<&Diagnostic> = edited.elaborated().diagnostics.errors().collect();
    findings.add(Phase::Edit, errors);
    drop((edited, first));

    let netlist = timed(times, Phase::Netlist, || {
        zap_lang::outcome::netlist_text(&elaborated.nets)
    });
    drop(netlist);

    let sch = zap_model::schematic::Options::default();
    let symbols = timed(times, Phase::Schematic, || {
        // One netlist and pin index for every sheet of the design.
        let realizer = zap_session::schematic::Realizer::of(&elaborated);
        let mut symbols = realizer.realize(&Path::root(), &sch).symbols.len();
        for i in 0..shape.blocks {
            let sheet = Path::root().child(format!("g{i}"));
            symbols += realizer.realize(&sheet, &sch).symbols.len();
        }
        symbols
    });
    if symbols == 0 {
        findings
            .errors
            .push("schematic: no symbol was realized".to_owned());
    }

    let (w, h) = shape.board();
    let mm = |v: usize| Nm(i64::try_from(v).unwrap_or(0) * MM);
    let mut board = Board::rectangle(mm(w), mm(h), Stackup::two_layer_fr4());
    board.placements = Placements::from_placed(elaborated.placements.iter());
    let footprints = zap_geom::board::Footprints {
        parts: (*elaborated.parts).clone(),
        ..Default::default()
    };
    let view = timed(times, Phase::Board, || {
        zap_scene::board::build_scene_with(&elaborated.design, &board, &footprints)
    });
    findings.add(Phase::Board, view.diagnostics.iter());
    drop(view);
    let mut layout = elaborated.layout.clone();
    layout
        .autoroutes
        .push(zap_model::AutoRouteSpec::of(None, Span::DETACHED));
    let routed = timed(times, Phase::Route, || {
        zap_solvers::board::tracks::route_board(
            &elaborated.design,
            &board,
            &layout,
            &footprints,
            &zap_solvers::board::tracks::GridRouter::default(),
            &zap_solvers::board::tracks::RouteOptions::default(),
        )
    });
    // The synthetic placement packs parts tightly; links that find no way are workload, not errors.
    findings.warnings += routed.diagnostics.len();
    incr::evict(0);
    Ok(elaborated.nets.len())
}

/// The board with stated tracks and zones, and its rules.
fn finished(
    design: &Design,
    times: &mut Vec<(Phase, Duration)>,
    findings: &mut Findings,
) -> Result<(), BenchError> {
    let build = build(design, false, Some(&JLCPCB_STANDARD_2L))?;
    findings.add(Phase::Layout, build.elaborated().diagnostics.iter());
    let layout = timed(times, Phase::Layout, || Arc::clone(build.layout()));
    if layout.board.copper.is_empty() || layout.board.vias.is_empty() {
        findings
            .errors
            .push("layout: the tracks were not laid".to_owned());
    }
    match timed(times, Phase::Drc, || build.drc().cloned()) {
        // The synthetic placement is not laid out to any rules; violations are workload, not errors.
        Some(drc) => findings.warnings += drc.violations.len(),
        None => findings.errors.push("drc: nothing was checked".to_owned()),
    }
    incr::evict(0);
    Ok(())
}

/// The workloads that need no design.
fn geometry(
    sketch: &Sketch,
    strokes: &[Region],
    times: &mut Vec<(Phase, Duration)>,
    findings: &mut Findings,
) {
    let solved = timed(times, Phase::Solve, || {
        zap_geom::solve::solve(sketch, &Solution::new(), &SolveOptions::default())
    });
    findings.add(Phase::Solve, solved.diagnostics.iter());
    if !solved.is_solved() {
        findings
            .errors
            .push("solve: a subsystem of the synthetic sketch did not solve".to_owned());
    }
    let union = timed(times, Phase::Poly, || Region::union_all(strokes.iter()));
    if union.is_empty() {
        findings.errors.push("poly: the union is empty".to_owned());
    }
}

/// What the edit of one design ran again, and how large the design is.
struct Queried {
    instances: usize,
    runs: incr::Counts,
}

/// The first check and build of a design, then the edit and the answer to it. Comemo's caches are global; they are
/// cleared afterwards so that repetitions do not see each other's results.
fn queries(
    design: &Design,
    times: &mut Vec<(Phase, Duration)>,
    findings: &mut Findings,
) -> Result<Queried, BenchError> {
    let ((before, root), (after, _)) = (world(design, false)?, world(design, true)?);
    let links = ProjectLinks::default();

    let start = Instant::now();
    let program = timed(times, Phase::Check, || incr::check(&before, root, &links));
    let (cold, _) = black_box(incr::build(
        &program,
        context::default(&program.checked.program),
        Outside::default(),
        &[],
        &[],
        None,
    ));
    times.push((Phase::LangCold, start.elapsed()));
    parts(times, Phase::LangParts, &program, cold.as_ref(), findings);
    drop((program, cold));
    let ran = incr::counts();
    let start = Instant::now();
    let checked = timed(times, Phase::LangCheck, || incr::check(&after, root, &links));
    let (built, found) = black_box(incr::build(
        &checked,
        context::default(&checked.checked.program),
        Outside::default(),
        &[],
        &[],
        None,
    ));
    times.push((Phase::LangEdit, start.elapsed()));
    let now = incr::counts();
    parts(times, Phase::LangPartsEdit, &checked, built.as_ref(), findings);

    findings.add(Phase::LangCheck, checked.checked.diagnostics.iter());
    findings.add(Phase::LangEdit, found.iter());
    let instances = built.as_ref().map_or(0, |d| d.instances.len());
    if instances == 0 {
        findings.errors.push("lang_edit: nothing was built".to_owned());
    }
    incr::evict(0);
    sensor_node(times, findings)?;
    Ok(Queried {
        instances,
        runs: incr::Counts {
            parsed: now.parsed - ran.parsed,
            units: now.units - ran.units,
            fragments: now.fragments - ran.fragments,
            settled: now.settled - ran.settled,
            poses: now.poses - ran.poses,
        },
    })
}

/// Measures the land patterns and drawings of a design.
fn parts(
    times: &mut Vec<(Phase, Duration)>,
    phase: Phase,
    program: &incr::KeyedProgram,
    design: Option<&zap_lang::query::design::Design>,
    findings: &mut Findings,
) {
    let Some(design) = design else { return };
    let options = zap_geom::footprint::Options::default();
    let (packages, symbols) = timed(times, phase, || incr::parts(program, design, &options));
    if packages.parts.is_empty() || !packages.findings.is_empty() || !symbols.findings.is_empty() {
        findings
            .errors
            .push(format!("{}: the parts have findings", phase.name()));
    }
}

/// The sensor node of the corpus from cold caches, which it leaves cold.
fn sensor_node(times: &mut Vec<(Phase, Duration)>, findings: &mut Findings) -> Result<(), BenchError> {
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let (files, _) = zap_test::discover(&corpus);
    let Some(case) = files
        .iter()
        .find(|f| f.stem() == "sensor_node")
        .and_then(|f| f.cases.first())
    else {
        findings
            .errors
            .push("lang_node: no sensor node in the corpus".to_owned());
        return Ok(());
    };
    let files = case.all_files().into_iter();
    let world = files.fold(MemoryWorld::builder(), |b, (path, text)| {
        b.file(path.to_owned(), text.to_owned())
    });
    let world = ProjectWorld::new(world.build().map_err(|e| BenchError::world(e))?, embedded());
    let root = world
        .resolve(&Root::Project, &vpath(zap_test::CASE_PATH)?)
        .map_err(|e| BenchError::world(e))?;
    let links = ProjectLinks::default();
    let (program, design) = timed(times, Phase::LangNode, || {
        let program = incr::check(&world, root, &links);
        let (design, _) = incr::build(
            &program,
            context::default(&program.checked.program),
            Outside::default(),
            &[],
            &[],
            None,
        );
        (program, design)
    });
    parts(times, Phase::LangNodeParts, &program, design.as_ref(), findings);
    incr::evict(0);
    Ok(())
}
/// Rows of ten rectangles, each of four segments joined at the corners, horizontal and vertical, its first
/// corner at a point and its width given; the first rectangle of a row has its height, the others are as
/// high as their left neighbour. The segments start a millimeter or two off, so the solver has to move
/// them. Every row is one subsystem of 160 unknowns.
pub fn sketch(rects: usize) -> Result<Sketch, BenchError> {
    const PER_ROW: usize = 10;
    let mut sketch = Sketch::new();
    let mut next = 0u32;
    let mut span = || {
        next += 2;
        Span::new(FileId(0), next, next + 1)
    };
    let p = |x: i64, y: i64| Point2::new(Nm(x * MM), Nm(y * MM));
    for i in 0..rects {
        let (row, col) = (i / PER_ROW, i % PER_ROW);
        let x = i64::try_from(col).unwrap_or(0) * 60;
        let y = i64::try_from(row).unwrap_or(0) * 40;
        let w = 20 + i64::try_from(col).unwrap_or(0);
        let h = 10;
        let name = |side: &str| format!("r{i}_{side}");
        let segments = [
            ("ab", p(x, y), p(x + w + 1, y + 1)),
            ("bc", p(x + w - 1, y + 2), p(x + w + 1, y + h + 1)),
            ("cd", p(x + w + 1, y + h - 1), p(x + 1, y + h + 1)),
            ("da", p(x + 2, y + h - 2), p(x, y + 1)),
        ];
        for (side, a, b) in segments {
            let n = name(side);
            sketch
                .add(n.clone(), Entity::Segment(Segment::new(a, b)), span())
                .map_err(|_| BenchError::sketch(n))?;
        }
        let mut constrain = |kind: ConstraintKind| sketch.constrain(Constraint::new(kind, span()));
        for (from, to) in [("ab", "bc"), ("bc", "cd"), ("cd", "da"), ("da", "ab")] {
            constrain(ConstraintKind::Coincident(
                Ref::anchor(name(from), AnchorRole::End),
                Ref::anchor(name(to), AnchorRole::Start),
            ));
        }
        constrain(ConstraintKind::Horizontal(Ref::entity(name("ab"))));
        constrain(ConstraintKind::Horizontal(Ref::entity(name("cd"))));
        constrain(ConstraintKind::Vertical(Ref::entity(name("bc"))));
        constrain(ConstraintKind::Vertical(Ref::entity(name("da"))));
        constrain(ConstraintKind::Length {
            of: Ref::entity(name("ab")),
            value: Target::Equal(Nm(w * MM)),
        });
        if col == 0 {
            constrain(ConstraintKind::Length {
                of: Ref::entity(name("bc")),
                value: Target::Equal(Nm(h * MM)),
            });
        } else {
            constrain(ConstraintKind::Equal(
                Ref::entity(name("bc")),
                Ref::entity(format!("r{}_bc", i - 1)),
            ));
        }
        constrain(ConstraintKind::At {
            point: Ref::anchor(name("ab"), AnchorRole::Start),
            at: p(x, y),
        });
    }
    Ok(sketch)
}

/// `tracks` L-shaped tracks of 0.25 mm, fifty to a row a millimeter apart, so the tracks of a row overlap
/// and merge into one region while rows stay apart.
pub fn strokes(tracks: usize) -> Result<Vec<Region>, BenchError> {
    const PER_ROW: usize = 50;
    let um = |v: i64| Nm(v * 1_000);
    let width = um(250);
    let tolerance = um(5);
    let mut out = Vec::with_capacity(tracks);
    for i in 0..tracks {
        let x = i64::try_from(i % PER_ROW).unwrap_or(0) * 1_000;
        let y = i64::try_from(i / PER_ROW).unwrap_or(0) * 2_000;
        let path = [
            Point2::new(um(x), um(y)),
            Point2::new(um(x + 3_000), um(y)),
            Point2::new(um(x + 3_000), um(y + 1_500)),
        ];
        out.push(zap_geom::poly::stroke_track(&path, width, tolerance).map_err(|e| BenchError::poly(e))?);
    }
    Ok(out)
}
