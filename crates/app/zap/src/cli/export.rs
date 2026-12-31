//! `zap export --fab [DIR]`: the manufacturing data of a project ([`zap_io::gerber::export`]) as a fab
//! folder, `out/fab` in the project by default, and the same files as `<name>-fab.zip` next to it. With
//! `--step [FILE]` also the populated board as STEP ([`zap_io::step::export`], `out/<name>.step` by default, bent along its bend lines unless `--fold` says else), with `--typst [DIR]` the data for Typst documents (`crate::cli::typst`).
//! Where the context has assembly stages, each one gets a directory beside the fab folder with only its own parts:
//! `smt/bom.csv` and `smt/cpl.csv`, `hand/bom.csv` and the sheet `hand/sheet.pdf`.
//! `--assembly HOUSE` adds the parts list and the placement file in the columns of that house.
//! `--ipc2581 [FILE]` also writes the product as one file of IPC-2581 revision C ([`zap_io::gerber::ipc2581`]), with the
//! parts list of each `--variant CONTEXT` that is made on the same board.
//! With `--context NAME` the default directory is `out/NAME`; the name of a campaign exports each of its contexts.
//!
//! The board is the one `zap view --board` draws: the evaluator's placements, the parts the layout
//! statements place by constraint (with the affinities as soft objectives), parts without a placement
//! auto-placed (`board.auto_placed`), the `outline` statement or a rectangle around the parts, and the
//! stackup, routing defaults and footprint options of the project's fab target (`crate::cli::drc`; two-layer FR4
//! without one). Nothing is written when the design or the export has errors, and no fab folder while there are findings against the
//! board ([`zap_build::Build::blockers`]), unless `--with-errors` says so. Files of an earlier export
//! that this one does not produce (`<name>-*.gbr`,
//! `<name>-*.drl`) are removed from the folder, so a fabricator never gets a stale layer.

use std::io::Write;
use std::path::{Path as FsPath, PathBuf};

use zap_base::diag::{Diagnostic, Severity};
use zap_base::world::World;
use zap_build::manufacture::{is_makeable, is_open_net};
use zap_build::{Build, Checks};
use zap_io::gerber::Assembler;

use crate::cli::Env;
use crate::cli::args::{AssemblyHouse, ExportArgs, StepSchema};
use crate::cli::commands::{Run, open_current, out_dir, report_beside, write_file};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{MessageFormat, Tally, write_all};
use crate::cli::{exchange, typst};
use crate::fab::{self, FabFolder};

pub fn export(
    args: &ExportArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    crate::cli::edit::not_in_a_tree(&project.dir)?;
    let named = args.common.context.as_deref();
    // With the trust of this person, to say that it is not enough rather than that there is none.
    let code = args.common.preview(&project.dir);
    let run = open_current(project, env, named, code, err)?.changed(fab::of_a_target);
    let Some(contexts) = named.and_then(|name| run.campaign(name)) else {
        return one(&run, named, None, args, env, out, err);
    };
    let mut worst = 0;
    for context in &contexts {
        let run = run.in_context(context);
        worst = worst.max(one(&run, Some(context), Some(context), args, env, out, err)?);
    }
    Ok(worst)
}

/// `file` in a directory of its own for one context of a campaign: they would overwrite each other's.
fn apart(file: PathBuf, context: Option<&str>) -> PathBuf {
    match (context, file.file_name()) {
        (Some(context), Some(name)) => file.with_file_name(context).join(name),
        _ => file,
    }
}

/// Says `text` to a person at the terminal.
fn note(args: &ExportArgs, text: &str, err: &mut dyn Write) -> Result<(), CliError> {
    match args.common.message_format {
        MessageFormat::Human => write_all(err, text),
        MessageFormat::Json => Ok(()),
    }
}

/// What was written, one line for each; relative to the working directory when it is below it.
fn wrote(written: &[String], env: &Env) -> String {
    let below = format!("{}/", env.cwd.display());
    let short = |path: &String| path.strip_prefix(&below).unwrap_or(path).to_owned();
    let mut lines = written.iter().map(short);
    match written.len() {
        1 => format!("wrote {}\n", lines.next().unwrap_or_default()),
        _ => format!(
            "wrote\n{}",
            lines.map(|line| format!("  {line}\n")).collect::<String>()
        ),
    }
}

/// `1 finding`, `3 findings`: those against the board.
fn findings(blockers: &[Diagnostic]) -> String {
    fab::counted(blockers.len(), "finding")
}

/// The warnings about what is made, one line for each code: how often, and the first of them.
fn warnings(cautions: &[Diagnostic]) -> String {
    if cautions.is_empty() {
        return String::new();
    }
    let mut codes: Vec<&str> = cautions.iter().map(|d| d.code.as_str()).collect();
    codes.sort_unstable();
    codes.dedup();
    let count = fab::counted(cautions.len(), "warning");
    let mut text = format!("{count} about what is manufactured (`zap check` lists them):\n");
    for code in codes {
        let mut of = cautions.iter().filter(|d| d.code.as_str() == code);
        let first = of.next().map_or("", |d| d.message.as_str());
        text.push_str(&format!("  {} × {code}: {first}\n", 1 + of.count()));
    }
    text
}

/// Why there is no fab folder, and what to do about it.
fn refusal(blockers: &[Diagnostic]) -> String {
    let copper = match blockers.iter().any(is_open_net) {
        true => "state `route(all)` in the layout, route with `zap solve`, or ",
        false => "",
    };
    format!(
        "no fab folder is made: {} against the board\n  = help: {copper}make it all the same with `--with-errors`\n",
        findings(blockers)
    )
}

/// Exports one build. `context` is the one named, `of_campaign` the same one when a campaign has others beside it.
fn one<W: World>(
    run: &Run<W>,
    context: Option<&str>,
    of_campaign: Option<&str>,
    args: &ExportArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let build = &run.build;
    let out_dir = out_dir(&run.project.dir, context);
    if let Some(mut problem) = build.preview_only() {
        problem.severity = Severity::Error;
        let a = run.analysis_with(vec![problem]);
        report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
        return Ok(1);
    }
    if build.is_unmakeable() {
        let a = build.analysis(Checks::Footprints);
        report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
        return Ok(1);
    }
    // The documents of a device are its own; every other file is about one board.
    if let Some(problem) = build.is_made_in_parts().filter(|_| args.is_of_a_board()) {
        let a = run.analysis_with(vec![problem]);
        report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
        return Ok(1);
    }
    let name = build.name().to_owned();
    let midnight = fab::midnight(build.date());
    let mut blockers = build.blockers();
    // Nobody said who assembles, and these files say it is JLCPCB.
    if args.assembly == Some(AssemblyHouse::Jlcpcb) && build.assembly_stages().is_empty() {
        blockers.extend(build.without_number(true));
    }
    let mut others = Vec::new();
    for name in &args.variant {
        let other = run.in_context(name);
        let a = other.build.analysis(Checks::Footprints);
        if a.has_errors() || !other.build.elaborated().elaborated {
            report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
            return Ok(1);
        }
        blockers.extend(
            other
                .build
                .blockers()
                .into_iter()
                .filter(|b| !blockers.contains(b))
                .collect::<Vec<_>>(),
        );
        others.push((name.as_str(), other));
    }
    let cautions = build.cautions();
    // A program reads all of them, a person how many there are.
    let listed = match args.common.message_format {
        MessageFormat::Human => Vec::new(),
        MessageFormat::Json => cautions.clone(),
    };
    let is_whole = args.with_errors || blockers.is_empty();
    if !is_whole && args.is_for_a_fab() {
        let a = run.analysis_with([blockers.clone(), listed].concat());
        report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
        note(args, &warnings(&cautions), err)?;
        note(args, &refusal(&blockers), err)?;
        return Ok(1);
    }
    let folder = match is_whole {
        true => match FabFolder::of(
            build,
            args.assembly.map(|house| match house {
                AssemblyHouse::Jlcpcb => Assembler::Jlcpcb,
                AssemblyHouse::Pcbway => Assembler::Pcbway,
            }),
            build.date(),
            &blockers,
        ) {
            Ok(folder) => Some(folder),
            Err(problem) => {
                let a = run.analysis_with(vec![problem]);
                report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
                return Ok(1);
            }
        },
        false => None,
    };
    let fold = match crate::cli::view::fold_state(&build.layout().board.regions, &args.fold) {
        Ok(fold) => fold,
        Err(message) => {
            write_all(err, &message)?;
            return Ok(2);
        }
    };
    let mut own = build.layout().solution.diagnostics.clone();
    let product = match (&args.ipc2581, &folder) {
        (Some(_), Some(_)) => {
            let builds: Vec<(&str, &Build)> = others.iter().map(|(name, r)| (*name, &*r.build)).collect();
            match fab::ipc2581(build, &builds, &blockers) {
                Ok(text) => text,
                Err(problem) => {
                    let a = run.analysis_with(vec![problem]);
                    report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
                    return Ok(1);
                }
            }
        }
        _ => None,
    };
    let kicad_text = args.kicad.is_some().then(|| build.kicad_board());
    let step_text = args.step.is_some().then(|| {
        let plain = zap_io::step::Options::default();
        let options = zap_io::step::Options {
            timestamp: midnight.clone().unwrap_or(plain.timestamp),
            schema: match args.step_schema {
                StepSchema::Ap214 => zap_io::step::Schema::Ap214,
                StepSchema::Ap242 => zap_io::step::Schema::Ap242,
            },
        };
        let step = build.step(&options, &fold);
        own.extend(step.diagnostics);
        step.text
    });
    let data = args.typst.is_some().then(|| typst::data(run));
    let made = folder.iter().flat_map(|f| f.diagnostics().iter().cloned());
    own.extend(made);
    let mut found = run.analysis_with(own.clone()).diagnostics.clone();
    // The blockers have them.
    found.retain(|d| !is_makeable(d));
    let failed = Tally::of(&found).fails(args.common.deny_warnings);
    own.extend(blockers.iter().filter(|_| args.with_errors).cloned());
    own.extend(listed);
    let a = run.analysis_with(own);
    report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
    note(args, &warnings(&cautions), err)?;
    if failed {
        return Ok(1);
    }
    let mut also = Vec::new();
    if let (Some(file), Some(text)) = (&args.kicad, &kicad_text) {
        let path = apart(env.cwd.join(file), of_campaign);
        write_file(&path, text)?;
        also.push(path.display().to_string());
    }
    if let (Some(file), Some(text)) = (&args.ipc2581, &product) {
        let path = match file {
            Some(file) => apart(env.cwd.join(file), of_campaign),
            None => out_dir.join(format!("{name}-ipc2581.xml")),
        };
        write_file(&path, text)?;
        also.push(path.display().to_string());
    }
    if let (Some(file), Some(text)) = (&args.step, &step_text) {
        let path = match file {
            Some(file) => apart(env.cwd.join(file), of_campaign),
            None => out_dir.join(format!("{name}.step")),
        };
        write_file(&path, text)?;
        also.push(path.display().to_string());
    }
    let timestamp = midnight.as_deref();
    let place = |file: &FsPath| apart(env.cwd.join(file), of_campaign);
    for (path, text) in exchange::files(args, build, timestamp, &out_dir, &place, env, err)? {
        write_file(&path, &text)?;
        also.push(path.display().to_string());
    }
    let dir = match &args.fab {
        Some(Some(dir)) => apart(env.cwd.join(dir), of_campaign),
        _ => out_dir.join("fab"),
    };
    // First, because it removes what earlier exports left in the directories of the stages.
    let made = folder.as_ref().map(|f| f.write(build, &dir)).transpose()?;
    if let Some(dir) = &args.fixture {
        for stage in build.test_stages_or_usual() {
            let of = match dir {
                Some(dir) => apart(env.cwd.join(dir), of_campaign).join(&stage.dir),
                None => out_dir.join(&stage.dir),
            };
            for (file, text) in fab::test_files(&stage) {
                write_file(&of.join(file), &text)?;
            }
            let (touched, all) = stage.touched();
            note(
                args,
                &format!("{}: a needle for {touched} of {all} nets\n", stage.dir),
                err,
            )?;
            also.push(of.display().to_string());
        }
    }
    if let (Some(dir), Some(data)) = (&args.typst, &data) {
        let dir = match dir {
            Some(dir) => env.cwd.join(dir),
            None => typst::default_dir(&run.project.dir, data),
        };
        typst::write(&dir, data)?;
        also.push(dir.display().to_string());
    }
    let (Some(folder), Some(made)) = (folder, made) else {
        note(args, &format!("{}{}", wrote(&also, env), refusal(&blockers)), err)?;
        return Ok(0);
    };
    let mut written = vec![format!("{} ({} files)", dir.display(), folder.len())];
    written.extend(made);
    written.extend(also);
    note(args, &wrote(&written, env), err)?;
    if !blockers.is_empty() {
        note(
            args,
            &format!(
                "made in spite of {}, which the job file names\n",
                findings(&blockers)
            ),
            err,
        )?;
    }
    Ok(0)
}
