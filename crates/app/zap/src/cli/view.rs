//! `zap view`: the board or the schematic of a project as SVG, without a GPU.
//!
//! The board is laid out as `zap export` lays it out (the project's `zap_solvers::board::BoardSetup`): the
//! elaborated design and its
//! placements on the stackup of the project's fab target (two-layer FR4 without one); parts without a
//! placement are put on a grid next to the placed ones (`board.auto_placed`), and the outline is a
//! rectangle around the parts unless the design states one. With a target the design rule violations are
//! marked ([`zap_scene::board::mark`]). The scene is the editor's ([`zap_session::editor::views::board_view`]), so both
//! draw alike.
//! The schematic is the sheet of the root component ([`zap_session::schematic::realize`]). Both are written with
//! [`zap_scene::to_svg`]. The view's own diagnostics are reported with the program's.

use std::io::Write;

use std::collections::BTreeMap;

use zap_base::diag::Diagnostic;
use zap_build::Build;
use zap_build::device::DeviceBoard;
use zap_build::labels::{Labels, NoLabels, Shown};
use zap_model::Path;
use zap_scene::{Scene, Source, SourceId, SvgOptions};

use crate::cli::Env;
use crate::cli::args::{DesignatorRole, ViewArgs, ViewKind};
use crate::cli::commands::{Run, open, out_dir, report_beside, write_file};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{MessageFormat, write_all};

/// The laid-out board of a build as a scene with the designators of `labels`, its design rule violations marked when it has
/// a target.
pub fn board_scene(build: &Build, labels: &Labels) -> (Scene, Sourced, Vec<Diagnostic>) {
    let e = build.elaborated();
    let layout = build.layout();
    let dressed = build.with_models();
    let mut cache = zap_scene::board::SceneCache::default();
    let colors = zap_session::editor::views::net_colors(e, &zap_geom::schematic::DesignNets::new(&e.design));
    let (mut view, _) = zap_session::editor::views::board_view(
        e,
        &build.labelled(&layout.board, labels),
        &dressed.footprints,
        &colors,
        &mut cache,
        |view| mark_findings(build, view),
    );
    mark_collisions(build, &mut view.scene, &zap_geom::stack::FoldState::Flat);
    let mut diagnostics = layout.solution.diagnostics.clone();
    diagnostics.extend(view.diagnostics);
    diagnostics.extend(dressed.found.iter().cloned());
    (view.scene, view.sources, diagnostics)
}

/// The fold state a flag names, or what to say instead.
pub(crate) fn fold_state(
    stack: &zap_geom::stack::BoardStack,
    name: &str,
) -> Result<zap_geom::stack::FoldState, String> {
    stack.state(name).ok_or_else(|| {
        let stated = stack.states.iter().map(|(name, _)| name.as_str());
        let known: Vec<&str> = ["flat", "bent"].into_iter().chain(stated).collect();
        format!(
            "error: the board has no fold state `{name}` ({})\n",
            known.join(", ")
        )
    })
}

/// The laid-out board folded into `state`.
fn folded_scene(build: &Build, state: &zap_geom::stack::FoldState) -> (Scene, Sourced, Vec<Diagnostic>) {
    let e = build.elaborated();
    let layout = build.layout();
    let dressed = build.with_models();
    let colors = zap_session::editor::views::net_colors(e, &zap_geom::schematic::DesignNets::new(&e.design));
    let board = &layout.board;
    let mut view =
        zap_scene::board::build_folded_scene(&e.design, board, &dressed.footprints, &colors, state);
    mark_collisions(build, &mut view.scene, state);
    let mut diagnostics = layout.solution.diagnostics.clone();
    diagnostics.extend(view.diagnostics);
    diagnostics.extend(dressed.found.iter().cloned());
    (view.scene, view.sources, diagnostics)
}
/// Draws the design rule violations of a build with a target. A mark is made by what the finding is about:
/// its first part, else its first net.
pub(crate) fn mark_findings(build: &Build, view: &mut zap_scene::board::BoardView) {
    let Some(drc) = build.drc() else { return };
    zap_scene::board::mark(&mut view.scene, drc.marks());
    let marked = drc.violations.iter().filter(|v| v.at.is_some());
    for (index, violation) in marked.enumerate() {
        let about = match (violation.paths.first(), violation.nets.first()) {
            (Some(path), _) => Source::Pin(path.clone()),
            (None, Some(net)) => Source::Net(net.clone()),
            (None, None) => Source::Board,
        };
        view.sources.insert(Source::Finding(index).id(), about);
    }
}

/// Colors the bodies that are in each other's way in the fold state shown, as the editor does.
fn mark_collisions(build: &Build, scene: &mut Scene, state: &zap_geom::stack::FoldState) {
    let hits = zap_session::editor::views::colliding(build, state);
    zap_scene::board::mark_bodies(&mut scene.bodies, &hits);
}

/// What the items of a scene are made by.
type Sourced = BTreeMap<SourceId, Source>;

/// `scene` as SVG, its items with their design paths and statements.
pub(crate) fn svg(build: &Build, scene: &Scene, sources: &Sourced, sheet: &Path) -> String {
    let made = crate::doc::sources(build, scene, sources, sheet);
    zap_scene::to_svg_sourced(scene, &SvgOptions::default(), &|id| made.get(&id).cloned())
}

/// The scene of `kind`, and the diagnostics building it produced.
pub fn scene(
    build: &Build,
    labels: &Labels,
    kind: ViewKind,
    theme: zap_model::schematic::Theme,
    sheet: &Path,
) -> (Scene, Sourced, Vec<Diagnostic>) {
    match kind {
        ViewKind::Board => board_scene(build, labels),
        ViewKind::Schematic => {
            let elaborated = build.elaborated();
            let arrangement = build.labelled_arrangement(sheet, &labels.texts);
            let realizer = zap_session::schematic::Realizer::of(elaborated);
            let inside = |block: &Path| build.labelled_arrangement(block, &labels.texts);
            let sheet = realizer.draw(sheet, &arrangement, &inside, theme);
            let diagnostics = sheet
                .diagnostics
                .into_iter()
                .map(|(path, d)| d.with_path(path.to_string()))
                .collect();
            (sheet.scene, sheet.sources, diagnostics)
        }
    }
}

/// Renders `scene` headless on the GPU (a software adapter is enough) and writes it as PNG.
pub(crate) fn render_png(
    scene: &Scene,
    camera: &zap_scene::Camera,
    size: (u32, u32),
    target: &std::path::Path,
) -> Result<(), CliError> {
    let image = crate::doc::picture::png(scene, camera, size).map_err(|e| CliError::doc(e))?;
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| CliError::at(dir, e))?;
    }
    std::fs::write(target, image).map_err(|e| CliError::at(target, e))
}
/// The designators the command line asks for, or why there are none.
fn labels(build: &Build, args: &ViewArgs) -> Result<Labels, String> {
    let role = match args.designators {
        DesignatorRole::Print => zap_build::Role::Print,
        DesignatorRole::Assembly => zap_build::Role::Assembly,
    };
    let of = args.designators_of.as_deref().unwrap_or_default();
    let (context, place) = match of.split_once(':') {
        Some((context, text)) => {
            let place = Path::parse(text).ok_or_else(|| format!("`{text}` is not an instance path"))?;
            (context, Some(place))
        }
        None => (of, None),
    };
    let shown = Shown {
        role,
        context: (!context.is_empty()).then(|| context.to_owned()),
        place: place.clone(),
    };
    let labels = build.labels(&shown).map_err(|why| match why {
        NoLabels::UnknownContext => {
            format!(
                "there is no context `{context}` (contexts: {})",
                build.context_names().join(", ")
            )
        }
        NoLabels::Broken => format!("the context `{context}` does not elaborate"),
        NoLabels::Unrelated => format!("the context `{context}` has no board in common with what is drawn"),
    })?;
    match place.filter(|p| !labels.places.contains(p)) {
        Some(place) => Err(format!(
            "what is drawn is not at `{place}` in the context `{context}`"
        )),
        None => Ok(labels),
    }
}
/// A device of several boards: all of them in one picture in 3D. In 2D it has nothing to draw.
fn device(
    run: &Run,
    args: &ViewArgs,
    boards: &[DeviceBoard],
    env: &Env,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let Some(png) = args.png.as_ref().filter(|_| args.three_d) else {
        let names: Vec<String> = boards.iter().map(|b| format!("`{}`", b.path)).collect();
        write_all(
            err,
            &format!(
                "error: the design is a device of several boards ({}), shown together with `--3d --png FILE`; to draw one \
                 board, choose a context that has it as its root\n",
                names.join(", ")
            ),
        )?;
        return Ok(2);
    };
    let view = zap_session::editor::views::device_view(&run.build).unwrap_or_default();
    let a = run.analysis_with(view.diagnostics);
    report_beside(
        &a.sources,
        &a.diagnostics,
        &args.common,
        false,
        &mut std::io::sink(),
        err,
    )?;
    let target = env.cwd.join(png);
    let (lo, hi) = view.scene.bounds_3d().unwrap_or_default();
    let camera = zap_scene::Camera::around(lo, hi, args.size.0, args.size.1);
    render_png(&view.scene, &camera, args.size, &target)?;
    if args.common.message_format == MessageFormat::Human {
        write_all(err, &format!("wrote {}\n", target.display()))?;
    }
    Ok(0)
}
pub fn view(args: &ViewArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    if args.three_d && args.png.is_none() {
        write_all(
            err,
            "error: `--3d` draws through the GPU renderer and needs `--png FILE`\n",
        )?;
        return Ok(2);
    }
    let project = project::open(env, args.common.path.as_deref())?;
    let code = args.common.preview(&project.dir);
    let run = open(project, env, args.common.context.as_deref(), code)?;
    let to_stdout = args.svg.as_deref().is_some_and(|p| p.as_os_str() == "-");
    let elaborated = run.build.elaborated().elaborated;
    if run.analysis().has_errors() || !elaborated {
        let a = run.analysis();
        let failed = report_beside(&a.sources, &a.diagnostics, &args.common, to_stdout, out, err)?;
        // Nothing to draw without an elaborated root component.
        return Ok(u8::from(failed || !elaborated));
    }
    let kind = args.kind();
    let sheet = match args.sheet.as_deref() {
        Some(text) => match Path::parse(text) {
            Some(path) => path,
            None => {
                write_all(err, &format!("error: `{text}` is not an instance path\n"))?;
                return Ok(2);
            }
        },
        None => Path::root(),
    };
    let labels = match labels(&run.build, args) {
        Ok(labels) => labels,
        Err(why) => {
            write_all(err, &format!("error: {why}\n"))?;
            return Ok(2);
        }
    };
    if let Some(boards) = run.build.device().filter(|_| kind == ViewKind::Board) {
        return device(&run, args, boards, env, err);
    }
    let stack = &run.build.layout().board.regions;
    let state = match fold_state(stack, &args.fold) {
        Ok(state) => (args.three_d && !stack.bends.is_empty()).then_some(state),
        Err(message) => {
            write_all(err, &message)?;
            return Ok(2);
        }
    };
    let (scene, sources, own) = match &state {
        Some(state) => folded_scene(&run.build, state),
        None => scene(&run.build, &labels, kind, args.theme(), &sheet),
    };
    let a = &run.analysis_with(own);
    if report_beside(&a.sources, &a.diagnostics, &args.common, to_stdout, out, err)? {
        return Ok(1);
    }
    if let Some(png) = &args.png {
        let target = env.cwd.join(png);
        // The flat layers of a folded board are hidden; the camera looks at where it lies flat.
        let outline = zap_geom::poly::Shape::polygon(&run.build.layout().board.outline.outer).ok();
        let flat = state.and(outline.and_then(|o| o.bbox())).map(|r| (r.min, r.max));
        let (a, b) = flat.or_else(|| scene.bounds_2d()).unwrap_or_default();
        let camera = zap_scene::Camera::overview(a, b, args.size.0, args.size.1, args.three_d);
        render_png(&scene, &camera, args.size, &target)?;
        if args.common.message_format == MessageFormat::Human {
            write_all(err, &format!("wrote {}\n", target.display()))?;
        }
        return Ok(0);
    }
    let svg = svg(&run.build, &scene, &sources, &sheet);
    let target = match &args.svg {
        Some(path) if path.as_os_str() == "-" => {
            write_all(out, &svg)?;
            return Ok(0);
        }
        Some(path) => env.cwd.join(path),
        None => out_dir(&run.project.dir, args.common.context.as_deref()).join(format!(
            "{}.{}.svg",
            run.project.name(),
            kind.name()
        )),
    };
    write_file(&target, &svg)?;
    if args.common.message_format == MessageFormat::Human {
        write_all(err, &format!("wrote {}\n", target.display()))?;
    }
    Ok(0)
}
