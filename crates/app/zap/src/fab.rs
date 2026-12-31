//! The fab folder of a design: what a fabricator and each assembler get. `zap export` and the editor server make the same.

use std::fs;
use std::path::{Path as FsPath, PathBuf};

use zap_base::diag::{Diagnostic, Report, Severity, Span};
use zap_base::world::Date;
use zap_build::manufacture::is_about_the_board;
use zap_build::stages::{AssemblyStage, Probing};
use zap_build::{Build, BuildOptions, Checks};
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_io::gerber::{Assembler, Fab, Options, Software, fmt};
use zap_lang::facts::production::StageKind;
use zap_scene::board::HandRow;
use zap_session::editor::{Made, NotMade, codes};

use crate::cli::commands::{out_dir, write_file};
use crate::cli::error::CliError;

/// Without a target the board is the one `zap drc` looks at.
pub fn of_a_target(options: &mut BuildOptions) {
    options.fallback_target = Some(&JLCPCB_STANDARD_2L);
}

/// Midnight of `date`, which files name that carry a time.
pub fn midnight(date: Option<Date>) -> Option<String> {
    date.map(|date| format!("{date}T00:00:00"))
}

/// `1 warning`, `3 warnings`.
pub fn counted(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// The program and the day that files of a build name.
fn software(date: Option<Date>) -> Software {
    Software {
        date: midnight(date).map(|at| format!("{at}Z")),
        ..Software::default()
    }
}

/// The board of `build` as one file of IPC-2581, with the parts lists of the contexts `others`, too. An error where one of
/// them is made on another board. `in_spite_of` are the findings it is made in spite of: the file says how many.
pub fn ipc2581(
    build: &Build,
    others: &[(&str, &Build)],
    in_spite_of: &[Diagnostic],
) -> Result<Option<String>, Diagnostic> {
    let options = Options {
        software: software(build.date()),
        ..Options::default()
    };
    let own = build.context_name().unwrap_or_else(|| build.name().to_owned());
    let mut variants = vec![build.variant(&own, &options)?.0];
    for (name, other) in others.iter().filter(|(name, _)| *name != own) {
        variants.push(other.variant(name, &options)?.0);
    }
    zap_io::gerber::ipc2581::write(&variants, &options.software, in_spite_of.len()).map_err(|other| {
        let message = format!(
            "`{}` is not made on the board of `{own}`: {} is different",
            other.variant, other.what
        );
        Diagnostic::error(zap_io::gerber::codes::OTHER_BOARD, Span::DETACHED, message)
            .with_hint("write a file of its own for it: `--context` and `--ipc2581`")
    })
}

/// Everything in the folder and beside it, made but not written.
#[derive(Debug)]
pub struct FabFolder {
    name: String,
    fab: Fab,
    drawings: Vec<(String, Vec<u8>)>,
    assembler: Option<Assembler>,
}

impl FabFolder {
    /// The folder for the board of `build`, on `date`; with an `assembler` also the files it asks for. `in_spite_of` are the
    /// findings it is made in spite of: the job file names them.
    pub fn of(
        build: &Build,
        assembler: Option<Assembler>,
        date: Option<Date>,
        in_spite_of: &[Diagnostic],
    ) -> Result<FabFolder, Diagnostic> {
        let options = Options {
            assembler,
            software: software(date),
            findings: in_spite_of.to_vec(),
            ..Options::default()
        };
        // With a `zap.lock` the BOM also says what each line is bought as.
        Ok(FabFolder {
            name: build.name().to_owned(),
            fab: build.fab(&options)?,
            drawings: drawings(build, assembler.is_some()),
            assembler,
        })
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.fab.diagnostics
    }

    /// How many files a fabricator gets.
    pub fn len(&self) -> usize {
        self.fab.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fab.files.is_empty()
    }

    /// Writes the folder to `dir` and the rest beside it. Returns what is beside it.
    pub fn write(&self, build: &Build, dir: &FsPath) -> Result<Vec<String>, CliError> {
        let FabFolder { name, fab, .. } = self;
        fs::create_dir_all(dir).map_err(|e| CliError::at(dir, e))?;
        remove_stale(dir, name, fab)?;
        for file in &fab.files {
            let path = dir.join(&file.name);
            fs::write(&path, &file.bytes).map_err(|e| CliError::at(&path, e))?;
        }
        let zip = fab.zip().map_err(CliError::fab)?;
        let beside = dir
            .parent()
            .map_or_else(|| PathBuf::from("."), FsPath::to_path_buf);
        let zip_path = beside.join(format!("{name}-fab.zip"));
        fs::write(&zip_path, &zip).map_err(|e| CliError::at(&zip_path, e))?;
        let mut written = vec![zip_path.display().to_string()];
        // The two numbers of a part, where the assembler has others than the board.
        let references = beside.join("designators.csv");
        if build.designators().differs() {
            write_file(&references, &build.designators().csv())?;
            written.push(references.display().to_string());
        } else if references.is_file() {
            fs::remove_file(&references).map_err(|e| CliError::at(&references, e))?;
        }
        written.extend(write_stages(build, fab, &beside)?);
        for (file, bytes) in &self.drawings {
            let path = dir.join(file);
            fs::write(&path, bytes).map_err(|e| CliError::at(&path, e))?;
        }
        if let Some(assembler) = self.assembler {
            let board_zip = zap_io::gerber::zip::zip(
                fab.files
                    .iter()
                    .filter(|f| zap_io::gerber::is_board_file(&f.name))
                    .map(|f| (f.name.as_str(), f.bytes.as_slice())),
            )
            .map_err(CliError::fab)?;
            let path = beside.join(format!("{name}-{}-gerbers.zip", assembler.name()));
            fs::write(&path, &board_zip).map_err(|e| CliError::at(&path, e))?;
            written.push(path.display().to_string());
        }
        Ok(written)
    }
}

/// Makes the fab folder of a session in the project in `dir`: where `zap export` puts that of the same context, from the
/// texts as `build` has them. Made or not, the answer has the warnings about what is manufactured.
pub fn make(dir: &FsPath, build: &Build, with_errors: bool) -> Result<Made, NotMade> {
    let mut options = build.options().clone();
    if options.module.is_some() {
        let why = "a module on its own is no board to make: show the project's root";
        return Err(NotMade::new(codes::NO_DESIGN, why));
    }
    of_a_target(&mut options);
    // What a command makes, not what the session chose to see.
    options.solve = Default::default();
    let context = options.context.clone();
    let build = Build::new(build.files().clone(), build.root(), options);
    // What is against the board first, then the warnings about it.
    let said = |found: Vec<Diagnostic>| {
        let mut analysis = build.analysis(Checks::Program).as_ref().clone();
        analysis.with(build.world(), found);
        let (mut findings, rest): (Vec<Report>, Vec<Report>) = analysis
            .reports
            .into_iter()
            .partition(|r| r.severity == Severity::Error);
        let is_caution = |r: &Report| r.severity == Severity::Warning && is_about_the_board(r.code.as_str());
        findings.extend(rest.into_iter().filter(is_caution));
        findings
    };
    let refused = |code: &str, message: String, found: Vec<Diagnostic>| {
        Err(NotMade {
            code: code.to_owned(),
            message,
            findings: said(found),
        })
    };
    if let Some(problem) = build.preview_only() {
        return refused(problem.code.as_str(), problem.message, Vec::new());
    }
    if build.is_unmakeable() {
        let found = build.analysis(Checks::Footprints).design_findings.clone();
        return refused(codes::NOT_MADE, "the design has errors".to_owned(), found);
    }
    let blockers = build.blockers();
    let cautions = build.cautions();
    if !blockers.is_empty() && !with_errors {
        let verb = if blockers.len() == 1 { "is" } else { "are" };
        let mut message = format!(
            "there {verb} {} against the board",
            counted(blockers.len(), "finding")
        );
        if !cautions.is_empty() {
            message.push_str(&format!(", and {} about it", counted(cautions.len(), "warning")));
        }
        return refused(codes::NOT_MADE, message, [blockers, cautions].concat());
    }
    let date = crate::date::of_build(dir, None).ok().flatten();
    let folder = match FabFolder::of(&build, None, date, &blockers) {
        Ok(folder) => folder,
        Err(problem) => return refused(problem.code.as_str(), problem.message.clone(), vec![problem]),
    };
    if let Some(wrong) = folder.diagnostics().iter().find(|d| d.is_error()) {
        return refused(
            wrong.code.as_str(),
            wrong.message.clone(),
            folder.diagnostics().to_vec(),
        );
    }
    let to = out_dir(dir, context.as_deref()).join("fab");
    // The project may come from anybody: a link in it must not lead the files elsewhere.
    let within = to.ancestors().take_while(|p| *p != dir);
    if let Some(link) = within.into_iter().find(|p| p.is_symlink()) {
        return Err(NotMade::new(
            codes::BAD_FILE,
            format!("`{}` is a link", link.display()),
        ));
    }
    let failed = |e: CliError| NotMade::new(codes::BAD_FILE, e.to_string());
    let beside = folder.write(&build, &to).map_err(failed)?;
    let relative = |path: &FsPath| path.strip_prefix(dir).unwrap_or(path).display().to_string();
    let mut written = vec![relative(&to)];
    written.extend(beside.iter().map(|path| relative(FsPath::new(path))));
    Ok(Made {
        written,
        findings: said([blockers, cautions].concat()),
    })
}
/// What a stage may have in its directory.
const STAGE_FILES: [&str; 5] = ["bom.csv", "cpl.csv", "sheet.pdf", "coverage.csv", "fixture.csv"];

/// The files of a test stage by name.
pub fn test_files(stage: &Probing) -> [(&'static str, String); 2] {
    [
        (STAGE_FILES[3], stage.coverage_csv()),
        (STAGE_FILES[4], stage.fixture_csv()),
    ]
}

/// Writes what each assembly and test stage of the context needs into a directory of its own in `dir`, and removes the files of
/// stages an earlier export had. Returns the directories.
fn write_stages(build: &Build, fab: &zap_io::gerber::Fab, dir: &FsPath) -> Result<Vec<String>, CliError> {
    let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut written = Vec::new();
    for (stage, made) in build.assembly_stages().iter().zip(&fab.stages) {
        let own = dir.join(&stage.dir);
        files.push((own.join(STAGE_FILES[0]), made.bom.clone().into_bytes()));
        files.push(match stage.kind {
            StageKind::Hand => (own.join(STAGE_FILES[2]), hand_sheet(build, stage)?),
            _ => (own.join(STAGE_FILES[1]), made.cpl.clone().into_bytes()),
        });
        written.push(own.display().to_string());
    }
    for stage in build.test_stages() {
        let own = dir.join(&stage.dir);
        let made = test_files(&stage).map(|(file, text)| (own.join(file), text.into_bytes()));
        files.extend(made);
        written.push(own.display().to_string());
    }
    for entry in fs::read_dir(dir).map_err(|e| CliError::at(dir, e))? {
        let of = entry.map_err(|e| CliError::at(dir, e))?.path();
        let name = of.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if !["smt", "tht", "hand", "test"].contains(&name.split('-').next().unwrap_or_default()) {
            continue;
        }
        for old in STAGE_FILES.map(|file| of.join(file)) {
            if old.is_file() && !files.iter().any(|(path, _)| *path == old) {
                fs::remove_file(&old).map_err(|e| CliError::at(&old, e))?;
            }
        }
    }
    for (path, bytes) in files {
        let of = path.parent().unwrap_or(dir);
        fs::create_dir_all(of).map_err(|e| CliError::at(of, e))?;
        fs::write(&path, bytes).map_err(|e| CliError::at(&path, e))?;
    }
    Ok(written)
}

/// The sheet of a stage done by hand, as PDF.
fn hand_sheet(build: &Build, stage: &AssemblyStage) -> Result<Vec<u8>, CliError> {
    // The export has read the lock before, so there is nothing left that could fail.
    let parts = build.hand_parts(stage).unwrap_or_default();
    let rows: Vec<HandRow> = parts
        .into_iter()
        .map(|p| {
            let place = p.at.map(|(at, rotation, side)| {
                let side = if side.is_bottom() { "bottom" } else { "top" };
                let (x, y) = (fmt::mm(at.x), fmt::mm(at.y));
                [x, y, fmt::degrees(rotation), side.to_owned()]
            });
            let mut cells = vec![p.designator.clone(), p.part, p.value, p.package, p.source];
            cells.extend(place.unwrap_or_default());
            HandRow {
                path: p.path,
                cells,
                designator: p.designator,
            }
        })
        .collect();
    let title = format!(
        "{}: {} part{} by hand ({}), places in mm from the origin of the board",
        build.name(),
        rows.len(),
        if rows.len() == 1 { "" } else { "s" },
        stage.by
    );
    let columns = [
        "Ref",
        "Part",
        "Value",
        "Footprint",
        "From",
        "X",
        "Y",
        "Rot",
        "Side",
    ];
    let (design, board) = (&build.elaborated().design, &build.layout().board);
    let sheet =
        zap_scene::board::hand_sheet(design, board, &build.setup().footprints, &title, &columns, &rows);
    Ok(zap_scene::to_pdf(&sheet))
}

/// The drill map and, for an assembly house, the assembly drawings of both sides, as (file name, contents).
fn drawings(build: &Build, assembly: bool) -> Vec<(String, Vec<u8>)> {
    let name = build.name();
    let (design, board) = (&build.elaborated().design, &build.layout().board);
    let setup = build.setup();
    let designators = build.designators();
    let mut scenes = vec![(
        format!("{name}-drill-map"),
        zap_scene::board::drill_drawing(design, board, &setup.footprints, &designators.print),
    )];
    if assembly {
        for (side, suffix) in [
            (zap_geom::layers::Side::Top, "top"),
            (zap_geom::layers::Side::Bottom, "bottom"),
        ] {
            scenes.push((
                format!("{name}-assembly-{suffix}"),
                zap_scene::board::assembly_drawing(
                    design,
                    board,
                    &setup.footprints,
                    (&designators.print, &designators.assembly),
                    side,
                ),
            ));
        }
    }
    scenes
        .into_iter()
        .flat_map(|(file, view)| {
            let svg = crate::cli::view::svg(build, &view.scene, &view.sources, &zap_model::Path::root());
            [
                (format!("{file}.svg"), svg.into_bytes()),
                (format!("{file}.pdf"), zap_scene::to_pdf(&view.scene)),
            ]
        })
        .collect()
}

/// Removes `<name>-*.gbr` and `<name>-*.drl` files in `dir` that `fab` does not write.
fn remove_stale(dir: &FsPath, name: &str, fab: &zap_io::gerber::Fab) -> Result<(), CliError> {
    let entries = fs::read_dir(dir).map_err(|e| CliError::at(dir, e))?;
    let prefix = format!("{name}-");
    for entry in entries {
        let entry = entry.map_err(|e| CliError::at(dir, e))?;
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        // The files of an earlier `--assembly` run go too; this run writes its own again.
        let ours = file.starts_with(&prefix)
            && (file.ends_with(".gbr")
                || file.ends_with(".drl")
                || file.contains("-jlcpcb-")
                || file.contains("-pcbway-")
                || file.contains("-assembly-"));
        if ours && !fab.files.iter().any(|f| f.name == file) {
            let path = entry.path();
            fs::remove_file(&path).map_err(|e| CliError::at(&path, e))?;
        }
    }
    Ok(())
}
