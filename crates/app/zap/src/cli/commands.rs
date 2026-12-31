//! `zap check`, `zap build` and `zap lint`: the commands over a whole program. Every command that reads a design asks
//! the one [`Build`] of its project ([`open`]).

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::releases::GitReleases;
use zap_base::diag::{Diagnostic, FileId, Value};
use zap_base::world::{IdeWorld, MemoryWorld, Root, Source, World};
use zap_build::modules::Runtime;
use zap_build::project::{Linked, Project};
use zap_build::routed::PIN_MISSING;
use zap_build::{Build, BuildOptions, Checks};
use zap_fs::FsWorld;
use zap_lang::project::{Analysis, ProjectWorld, Sources};
use zap_protocol::Role;
use zap_protocol::query::FindingList;

use crate::cad::{Importer, Settings};
use crate::cli::Env;
use crate::cli::args::{BuildArgs, CheckArgs, Common, LintArgs, NetlistFormat};
use crate::cli::error::CliError;
use crate::cli::report::{MessageFormat, Tally, emit, emit_list, write_all};
use crate::cli::{attach, project};
use crate::date;

/// A project on disk and its build.
#[derive(Debug)]
pub struct Run<W = FsWorld> {
    pub project: Project,
    pub world: Arc<ProjectWorld<W>>,
    pub build: Arc<Build>,
}

impl<W: World> Run<W> {
    /// The findings of the program only, without the checks of the design: what the commands that make something
    /// from the design report.
    pub fn analysis(&self) -> &Analysis {
        self.build.analysis(Checks::Program)
    }

    /// The program's findings with those of making something from it.
    pub fn analysis_with(&self, own: Vec<Diagnostic>) -> Analysis {
        let mut analysis = self.analysis().clone();
        analysis.with(&*self.world, own);
        analysis
    }

    /// The contexts of the campaign `name`; `None` where a context has that name, too.
    pub fn campaign(&self, name: &str) -> Option<Vec<String>> {
        if self.build.context_names().iter().any(|c| c == name) {
            return None;
        }
        let campaigns = self.build.campaigns().into_iter();
        campaigns.into_iter().find(|c| c.name == name).map(|c| c.contexts)
    }
    /// The same files built in the context `name`.
    pub fn in_context(&self, name: &str) -> Run<W> {
        self.changed(|options| options.context = Some(name.to_owned()))
    }

    /// The same files built with other options.
    pub fn changed(&self, change: impl FnOnce(&mut BuildOptions)) -> Run<W> {
        Run {
            project: self.project.clone(),
            world: self.world.clone(),
            build: Arc::new(self.rebuilt(change)),
        }
    }
    /// The build of the same files with other options.
    pub fn rebuilt(&self, change: impl FnOnce(&mut BuildOptions)) -> Build {
        let mut options = self.build.options().clone();
        change(&mut options);
        Build::new(self.build.files().clone(), self.build.root(), options)
    }
}

/// The build of `project`, from its files on disk, in the context called `context` or else in its default one; `code`
/// runs its WebAssembly modules.
pub fn open(project: Project, env: &Env, context: Option<&str>, code: Runtime) -> Result<Run, CliError> {
    let linked = linked(&project)?;
    let world = project::world(&project, &linked, env)?;
    build_of(project, linked, world, env, context, code)
}

fn linked(project: &Project) -> Result<Linked, CliError> {
    crate::deps::link(project).map_err(|e| CliError::project(e))
}

fn build_of<W: IdeWorld + Send + Sync + 'static>(
    project: Project,
    linked: Linked,
    world: ProjectWorld<W>,
    env: &Env,
    context: Option<&str>,
    code: Runtime,
) -> Result<Run<W>, CliError> {
    let world = Arc::new(world);
    let main = project::main_id(&project, &*world)?;
    let options = BuildOptions {
        name: project.name(),
        models: Some(Arc::new(Importer::new(
            &Settings::from_process().in_project(&project.dir),
        ))),
        context: context.map(str::to_owned),
        code,
        releases: Some(GitReleases::new(&project.dir, project::zap_std(env).as_deref())),
        libraries: Some(crate::libraries::KeptLibraries::new()),
        ..BuildOptions::linked(linked.links)
    };
    let build = Arc::new(Build::new(world.clone(), main, options));
    Ok(Run {
        project,
        world,
        build,
    })
}

/// The build of `project` as the session of its running editor has it, which may be ahead of the files; without one,
/// from the files. `code` is the command's own: whom the person at the editor trusts does not count here.
pub fn open_current(
    project: Project,
    env: &Env,
    context: Option<&str>,
    code: Runtime,
    err: &mut dyn Write,
) -> Result<Run<MemoryWorld>, CliError> {
    let seat = attach::running(&project.dir, Role::Viewer, err)?;
    open_session(project, env, context, code, seat.as_ref())
}

/// [`open_current`] of a command that is in the session already.
pub fn open_session(
    project: Project,
    env: &Env,
    context: Option<&str>,
    code: Runtime,
    seat: Option<&attach::Seat>,
) -> Result<Run<MemoryWorld>, CliError> {
    let linked = linked(&project)?;
    let texts = seat.map(attach::Seat::texts);
    let world = project::memory(&project, &linked, env, texts)?;
    build_of(project, linked, world, env, context, code)
}

pub(crate) fn report(
    sources: &Sources,
    diagnostics: &[Diagnostic],
    common: &Common,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<bool, CliError> {
    emit(diagnostics, sources, common.message_format, out, err)?;
    Ok(Tally::of(diagnostics).fails(common.deny_warnings))
}

/// [`report`] for a command whose artifact may go to standard output: then JSON diagnostics go to standard
/// error instead, so standard output carries only the artifact.
pub(crate) fn report_beside(
    sources: &Sources,
    diagnostics: &[Diagnostic],
    common: &Common,
    artifact_on_stdout: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<bool, CliError> {
    if !artifact_on_stdout {
        return report(sources, diagnostics, common, out, err);
    }
    let mut json = Vec::new();
    let failed = report(sources, diagnostics, common, &mut json, err)?;
    write_all(err, &String::from_utf8_lossy(&json))?;
    Ok(failed)
}

pub fn check(args: &CheckArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    let context = args.common.context.as_deref();
    let seat = match env.zap_std {
        None => attach::running(&project.dir, Role::Viewer, err)?,
        Some(_) => None,
    };
    // The session's findings are about what somebody chose to see, and the editor runs what only its person trusts and
    // gives up on a slow module. It is of today, a build of the day of its commit: a waiver that has not expired today
    // has not expired on an earlier day either, for others only a build knows. Where no routing is pinned the editor
    // shows what the router finds, a check only what is there. Anything else is built from its texts.
    let own = |list: &FindingList| {
        let mut codes = list.findings.iter().map(|f| f.code.as_str());
        codes.any(|c| c.starts_with("wasm.") || ["waive.expired", PIN_MISSING.as_str()].contains(&c))
    };
    let date = date::of_build(&project.dir, env.source_date.as_deref()).map_err(|e| CliError::date(e))?;
    if args.common.trust.is_empty()
        && context.is_none()
        && !args.all_contexts
        && date <= date::today()
        && let Some(seat) = &seat
        && !attach::shows_a_choice(&mut seat.agent())?
        && let Some(list) = attach::findings(&mut seat.agent(), &project.main)?
        && !own(&list)
    {
        emit_list(&list, args.common.message_format, out, err)?;
        let tally = Tally {
            errors: list.summary.errors,
            warnings: list.summary.warnings,
        };
        return Ok(u8::from(tally.fails(args.common.deny_warnings)));
    }
    let run = open_session(project, env, context, args.common.code(), seat.as_ref())?;
    let contexts = match context {
        None if args.all_contexts => run.build.context_names(),
        None => Vec::new(),
        Some(name) => run.campaign(name).unwrap_or_default(),
    };
    if contexts.is_empty() {
        let a = checked(&run);
        let failed = report(&a.sources, &a.diagnostics, &args.common, out, err)?;
        return Ok(u8::from(failed));
    }
    let mut found: Vec<(Diagnostic, Vec<&str>)> = Vec::new();
    for context in &contexts {
        for d in checked(&run.in_context(context)).diagnostics {
            match found.iter_mut().find(|(known, _)| *known == d) {
                Some((_, of)) => of.push(context),
                None => found.push((d, vec![context])),
            }
        }
    }
    let found = found.into_iter().map(|(d, of)| {
        let names = of.iter().map(|name| Value::Text((*name).to_owned())).collect();
        let d = d.with_arg("contexts", Value::List(names));
        if of.len() == contexts.len() {
            return d;
        }
        let s = if of.len() == 1 { "" } else { "s" };
        d.with_hint(format!("only in the context{s} `{}`", of.join("`, `")))
    });
    let found: Vec<Diagnostic> = found.collect();
    let sources = Sources::collect(&*run.world, &found);
    Ok(u8::from(report(&sources, &found, &args.common, out, err)?))
}

/// The findings of `zap check` in the context of `run`.
fn checked<W: IdeWorld + Send + Sync + 'static>(run: &Run<W>) -> Analysis {
    let build = run.rebuilt(|options| options.solve.read = true);
    let mut a = Analysis::clone(build.analysis(Checks::All));
    // The rules had the files imported.
    a.with(&*run.world, build.model_findings().to_vec());
    a
}

pub fn build(args: &BuildArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    let run = open_current(
        project,
        env,
        args.common.context.as_deref(),
        args.common.code(),
        err,
    )?;
    let a = run.build.analysis(Checks::Footprints);
    let to_stdout = args.netlist.as_deref().is_some_and(|p| p.as_os_str() == "-");
    if report_beside(&a.sources, &a.diagnostics, &args.common, to_stdout, out, err)? {
        return Ok(1);
    }
    let (text, extension) = match args.format {
        NetlistFormat::Zap => (run.build.netlist().to_owned(), "netlist"),
        NetlistFormat::Kicad => (run.build.kicad_netlist(), "net"),
    };
    let target = match &args.netlist {
        Some(path) if path.as_os_str() == "-" => {
            write_all(out, &text)?;
            return Ok(0);
        }
        Some(path) => env.cwd.join(path),
        None => out_dir(&run.project.dir, args.common.context.as_deref())
            .join(format!("{}.{extension}", run.project.name())),
    };
    write_file(&target, &text)?;
    if args.common.message_format == MessageFormat::Human {
        write_all(err, &format!("wrote {}\n", target.display()))?;
    }
    Ok(0)
}

pub fn lint(args: &LintArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    if args.fix {
        let run = open(
            project.clone(),
            env,
            args.common.context.as_deref(),
            args.common.code(),
        )?;
        let a = run.build.analysis(Checks::Design);
        // The design's own warnings are fixed with the lints: `erc.obligation_implicit` states the missing purpose.
        let mut fixable = a.findings.clone();
        fixable.extend(a.program_diagnostics.iter().cloned());
        // A `moved` nothing needs any more is deleted; whether the lock still needs it is a design check's.
        fixable.extend(
            a.design_findings
                .iter()
                .filter(|d| d.code == zap_model::codes::MOVED_STALE)
                .cloned(),
        );
        let fixed = apply_fixes(&project, &run.world, &fixable)?;
        if fixed > 0 && args.common.message_format == MessageFormat::Human {
            write_all(
                err,
                &format!("fixed {fixed} finding{}\n", if fixed == 1 { "" } else { "s" }),
            )?;
        }
    }
    let run = open(project, env, args.common.context.as_deref(), args.common.code())?;
    let diagnostics = run.analysis().lint_diagnostics();
    let failed = report(&run.analysis().sources, &diagnostics, &args.common, out, err)?;
    Ok(u8::from(failed))
}

/// Applies the unambiguous fixes of `fixable` to the project files through [`zap_base::diag::apply_findings`]:
/// each fix whole or not at all, alternatives never; std and package files are never written. All new
/// texts are computed before any file is written. Returns how many fixes were applied.
fn apply_fixes(
    project: &Project,
    world: &ProjectWorld<FsWorld>,
    fixable: &[Diagnostic],
) -> Result<usize, CliError> {
    let writable =
        |file: FileId| !world.is_std(file) && world.path(file).is_some_and(|p| p.root == Root::Project);
    let mut texts: BTreeMap<FileId, Source> = BTreeMap::new();
    for edit in fixable.iter().flat_map(|f| &f.fixes).flat_map(|fix| &fix.edits) {
        let file = edit.span.file;
        if writable(file) && !texts.contains_key(&file) {
            texts.insert(file, world.source(file).map_err(|e| CliError::world(e))?);
        }
    }
    let applied = zap_base::diag::apply_findings(fixable, &|file| texts.get(&file).map(Source::text));
    let mut writes = Vec::new();
    for (file, new) in &applied.files {
        let (Some(path), Some(old)) = (world.path(*file), texts.get(file)) else {
            continue;
        };
        if new != old.text() {
            let mut target = project.dir.clone();
            target.extend(path.path.components());
            writes.push((target, new));
        }
    }
    for (target, new) in &writes {
        write_file(target, new)?;
    }
    Ok(applied.applied.len())
}

/// Where the outputs of a project go by default. A context named on the command line has a directory of its own, so the
/// outputs of several stand side by side.
pub fn out_dir(project: &Path, context: Option<&str>) -> PathBuf {
    let out = project.join("out");
    context.map_or(out.clone(), |name| out.join(name))
}
/// Writes `text` to `path`, creating its directory.
pub fn write_file(path: &Path, text: &str) -> Result<(), CliError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| CliError::at(dir, e))?;
    }
    fs::write(path, text).map_err(|e| CliError::at(path, e))
}
