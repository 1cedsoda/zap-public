//! `zap supply fetch`, `zap supply price` and `zap lock`, and the lock check of `zap check`.
//!
//! `fetch` asks the supply adapters for the parts that the contexts of the project have chosen or name, and for
//! candidates of each passive, and writes the answers as `supply/<date>.json`; it is the only command that
//! goes to the network. `lock` resolves every part instance against the newest snapshot (or `--snapshot`)
//! and writes `zap.lock`, keeping locked parts that still fit unless `--update` names them. `price` prices
//! the lock for a number of boards: MPN, SKU, unit and extended price per part and offer.

use std::fs;
use std::io::Write;
use std::path::{Path as FsPath, PathBuf};

use zap_base::diag::Diagnostic;
use zap_base::files::LOCK;
use zap_base::world::World;
use zap_build::modules::Runtime;
use zap_build::pins::PinWrite;
use zap_build::supply::{Instead, LockRequest, LockSupplier, Lost};
use zap_build::{Build, BuildOptions};
use zap_lang::facts::production::SupplyLayer;
use zap_model::Path;
use zap_session::editor::{NotMade, Offers};
use zap_solvers::parts::PartId;
use zap_solvers::solver::State;
use zap_solvers::supply::{
    Change, ChangeClass, FetchReport, LayerKind, LayerName, Locked, Offer, PartOrigin, SUPPLY_DIR, Snapshot,
    SnapshotSource, Supply, SupplySource, fetch, import, priced, priced_csv, totals,
};

use crate::cli::Env;
use crate::cli::args::{Common, LockArgs, SelectArgs, SupplyFetchArgs, SupplyImportArgs, SupplyPriceArgs};
use crate::cli::attach::LockWriter;
use crate::cli::commands::{Run, open, open_current, open_session, report, write_file};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{MessageFormat, Tally, write_all};
use crate::date;
use zap_solvers::supply::wanted::{CANDIDATES, WantedParts};

pub mod digikey;
pub mod element14;
pub mod jlcpcb_api;
pub mod mouser;
pub mod nexar;
mod private;
pub mod service;
#[cfg(test)]
mod tests;

/// Today's date (UTC) as `YYYY-MM-DD`; empty for a clock beyond the calendar.
fn today() -> String {
    date::today().map_or_else(String::new, |d| d.to_string())
}

fn read(path: &FsPath) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|e| CliError::at(path, e))
}

/// The snapshot in `file`.
pub fn read_snapshot(file: &FsPath) -> Result<Snapshot, CliError> {
    Snapshot::from_json(&read(file)?).map_err(|e| CliError::supply(file.display().to_string(), e))
}

/// The newest snapshot file of the project (by name, so by date), if any.
pub fn newest_snapshot(project_dir: &FsPath) -> Result<Option<PathBuf>, CliError> {
    let dir = project_dir.join(SUPPLY_DIR);
    if !dir.is_dir() {
        return Ok(None);
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| CliError::at(&dir, e))? {
        let path = entry.map_err(|e| CliError::at(&dir, e))?.path();
        if path.extension().is_some_and(|e| e == "json") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files.pop())
}

/// `file` relative to the project directory with `/` separators, as a lock records it.
fn project_relative(project_dir: &FsPath, file: &FsPath) -> String {
    let rel = file.strip_prefix(project_dir).unwrap_or(file);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// A source by its name; `known` gives the offers of earlier snapshots.
fn source_of(
    spec: &str,
    cwd: &FsPath,
    known: &dyn Fn() -> Vec<Offer>,
) -> Result<Box<dyn SupplySource>, CliError> {
    let lookup = |name: &str| std::env::var(name).ok();
    let https = service::Https::new();
    if let Some(file) = spec.strip_prefix("snapshot:") {
        let snapshot = read_snapshot(&cwd.join(file))?;
        return Ok(Box::new(SnapshotSource::new("snapshot", snapshot)));
    }
    Ok(match spec {
        "jlcpcb" => return Err(CliError::supply_paused()),
        jlcpcb_api::NAME => {
            let keys = service::keys(spec, jlcpcb_api::KEYS, &lookup)?;
            Box::new(jlcpcb_api::JlcpcbApi::new(https, keys, known()))
        }
        mouser::NAME => Box::new(mouser::Mouser::new(
            https,
            service::keys(spec, mouser::KEYS, &lookup)?,
        )),
        digikey::NAME => Box::new(digikey::DigiKey::new(
            https,
            service::keys(spec, digikey::KEYS, &lookup)?,
        )),
        element14::NAME => {
            let key = service::keys(spec, element14::KEYS, &lookup)?;
            Box::new(element14::Element14::new(https, key, element14::store(&lookup)?))
        }
        nexar::NAME => Box::new(nexar::Nexar::new(
            https,
            service::keys(spec, nexar::KEYS, &lookup)?,
        )),
        _ => return Err(CliError::supply_source(spec.to_owned())),
    })
}

/// The sources that need a key, with the names it has in the environment.
const KEYED: [(&str, &[&str]); 5] = [
    (mouser::NAME, &mouser::KEYS),
    (digikey::NAME, &digikey::KEYS),
    (element14::NAME, &element14::KEYS),
    (nexar::NAME, &nexar::KEYS),
    (jlcpcb_api::NAME, &jlcpcb_api::KEYS),
];

/// The layer the offers of a source belong to: another seller's offers in the layer of JLCPCB would take the order numbers
/// of the parts it assembles.
fn layer_of(source: &str) -> LayerKind {
    match source {
        mouser::NAME | digikey::NAME | element14::NAME | nexar::NAME => LayerKind::Distributors,
        _ => LayerKind::Jlcpcb,
    }
}

/// Who is asked when nobody is named: the sources that have their key in the environment and whose offers go to `layer`, or
/// else to the first layer the context states that anybody can be asked for. Without layers all of them.
fn default_sources(
    stated: &[SupplyLayer],
    layer: Option<&LayerName>,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<String>, CliError> {
    let has = |name: &&str| lookup(name).is_some_and(|v| !v.trim().is_empty());
    let keyed = KEYED.iter().filter(|(_, keys)| keys.iter().all(&has));
    let keyed: Vec<&str> = keyed.map(|(name, _)| *name).collect();
    let of = |kind: LayerKind| -> Vec<String> {
        let of_kind = keyed.iter().filter(|name| layer_of(name) == kind);
        of_kind.map(|name| (*name).to_owned()).collect()
    };
    let kinds = stated.iter().filter_map(|layer| match layer {
        SupplyLayer::Jlcpcb => Some(LayerKind::Jlcpcb),
        SupplyLayer::Distributors(_) => Some(LayerKind::Distributors),
        SupplyLayer::Shelf(_) | SupplyLayer::JlcpcbPrivate(_) => None,
    });
    let sources = match layer {
        Some(layer) => of(layer.kind),
        None if stated.is_empty() => keyed.iter().map(|name| (*name).to_owned()).collect(),
        None => kinds.map(of).find(|found| !found.is_empty()).unwrap_or_default(),
    };
    match sources.is_empty() {
        true => Err(CliError::no_supply_source()),
        false => Ok(sources),
    }
}
/// The offers of all snapshots of the project, those of the last date first. A file that cannot be read has none; whoever
/// needs it says so.
fn known_offers(project_dir: &FsPath) -> Vec<Offer> {
    let mut files = Vec::new();
    let mut folders = vec![project_dir.join(SUPPLY_DIR)];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "json") {
                files.push(path);
            }
        }
    }
    let mut snapshots: Vec<(PathBuf, Snapshot)> = files
        .into_iter()
        .filter_map(|file| Some((file.clone(), read_snapshot(&file).ok()?)))
        .collect();
    snapshots.sort_by(|(a, x), (b, y)| (&y.date, a).cmp(&(&x.date, b)));
    snapshots
        .into_iter()
        .flat_map(|(_, snapshot)| snapshot.parts.into_values().flatten())
        .collect()
}

pub fn supply_fetch(
    args: &SupplyFetchArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    let run = open(project, env, args.common.context.as_deref(), args.common.code())?;
    let a = run.analysis();
    if Tally::of(&a.diagnostics).fails(args.common.deny_warnings) {
        report(&a.sources, &a.diagnostics, &args.common, out, err)?;
        return Ok(1);
    }
    let mut wanted = WantedParts::default();
    let contexts = every_context(&run);
    for of in &contexts {
        let name = of.build.context_name().unwrap_or_default();
        if !of.build.elaborated().elaborated {
            let text = format!("warning: the parts of `{name}` are not asked for: it has errors\n");
            write_all(err, &text)?;
            continue;
        }
        let lock = match of.build.selection() {
            Some(Ok(selection)) => Some(&selection.lock),
            // Their parts would lose their offers without a word.
            Some(Err(problem)) => return refused(of, problem.clone(), &args.common, out, err),
            None => None,
        };
        let design = &of.build.as_written().elaborated().design;
        let substitutes = |path: &Path| of.build.substitutes(path);
        wanted.add(design, lock, &substitutes, of.build.catalog(), args.candidates);
    }

    // Nobody, and no key is missed, where nothing is wanted.
    let specs = if !args.source.is_empty() {
        args.source.clone()
    } else if wanted.parts().len() == 0 {
        Vec::new()
    } else {
        default_sources(layers_of(&run.build), args.layer.as_ref(), &|name| {
            std::env::var(name).ok()
        })?
    };
    let mut sources = specs
        .iter()
        .map(|s| source_of(s, &env.cwd, &|| known_offers(&run.project.dir)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut refs: Vec<&mut dyn SupplySource> = sources
        .iter_mut()
        .map(|s| &mut **s as &mut dyn SupplySource)
        .collect();
    let date = args.date.clone().unwrap_or_else(today);
    let (snapshot, fetched) = fetch(&mut refs, wanted.parts(), &date);
    for failure in failures(&fetched) {
        write_all(err, &format!("warning: {failure}\n"))?;
    }
    for note in refs.iter().flat_map(|source| source.notes()) {
        write_all(err, &format!("note: {note}\n"))?;
    }
    let unanswered = unanswered(&fetched);
    if unanswered > 0 {
        let text = format!(
            "nothing written: there is no answer for {unanswered} of the parts that are chosen, and without their \
             offers they would lose their order numbers. Try again.\n"
        );
        write_all(err, &text)?;
        return Ok(1);
    }
    let own = || target_of(&run.build, args.layer.clone(), &specs, &date);
    let target = match &args.out {
        Some(path) => env.cwd.join(path),
        None => run
            .project
            .dir
            .join(own().unwrap_or_else(|| snapshot.file_name())),
    };
    write_file(&target, &snapshot.to_json())?;
    // Where `--out` names a place outside of the project, the user looks after it.
    if target.starts_with(&run.project.dir) {
        let allowed = &run.project.manifest.supply_commit;
        if let Some(told) = private::keep_out(&target, &snapshot, allowed)? {
            write_all(err, &format!("note: {told}\n"))?;
        }
    }
    if args.common.message_format == MessageFormat::Human {
        let offers: usize = snapshot.parts.values().map(Vec::len).sum();
        write_all(
            err,
            &format!(
                "wrote {} ({} parts, {offers} offers, {} without an offer)\n",
                target.display(),
                wanted.parts().len(),
                fetched.missing.len()
            ),
        )?;
        let given = args.out.as_ref().map(|_| target.as_path());
        write_all(err, &lost_everywhere(&args.common, env, given)?)?;
    }
    Ok(0)
}

/// One line for each failure, however many parts it is about: a source that refuses a key or has no quota left says the same
/// of every part.
fn failures(fetched: &FetchReport) -> Vec<String> {
    let mut failures: Vec<(String, &PartId, usize)> = Vec::new();
    for (wanted, error) in &fetched.failed {
        let error = error.told();
        match failures.iter_mut().find(|(said, ..)| *said == error) {
            Some((.., count)) => *count += 1,
            None => failures.push((error, &wanted.part, 1)),
        }
    }
    let line = |(error, part, count): (String, &PartId, usize)| {
        let more = if count > 1 {
            format!(" and {} more parts", count - 1)
        } else {
            String::new()
        };
        format!("{part}{more}: {error}")
    };
    failures.into_iter().map(line).collect()
}

/// How many of the parts that are chosen nobody answered for: without their offers they would lose their order numbers.
fn unanswered(fetched: &FetchReport) -> usize {
    fetched.failed.iter().filter(|(w, _)| !w.held.is_empty()).count()
}

/// The supply layers the context states.
fn layers_of(build: &Build) -> &[SupplyLayer] {
    build.production().map_or(&[][..], |p| &p.supply)
}

/// The snapshot file for what was asked of `sources`: that of `layer`, or of their own layer where the context states it.
fn target_of(build: &Build, layer: Option<LayerName>, sources: &[String], date: &str) -> Option<String> {
    let stated = layers_of(build);
    let has = |kind: LayerKind| {
        stated.iter().any(|layer| match layer {
            SupplyLayer::Jlcpcb => kind == LayerKind::Jlcpcb,
            SupplyLayer::Distributors(_) => kind == LayerKind::Distributors,
            SupplyLayer::Shelf(_) | SupplyLayer::JlcpcbPrivate(_) => false,
        })
    };
    let is_sellers = !sources.is_empty() && sources.iter().all(|s| layer_of(s) == LayerKind::Distributors);
    let own = match is_sellers {
        true => LayerKind::Distributors,
        false => LayerKind::Jlcpcb,
    };
    let layer = layer.or_else(|| has(own).then(|| LayerName::new(own, "")))?;
    Some(format!("{}/{date}.json", layer.dir()))
}

/// The offers for the parts of the project in every context, for an editor: what [`supply_fetch`] writes when
/// nothing else is said.
pub fn offers(build: &Build, dir: &FsPath) -> Result<Offers, NotMade> {
    let not_made = |message: String| NotMade::new("supply.fetch", message);
    let mut names = build.context_names();
    names.extend(build.context_name().filter(|_| names.is_empty()));
    let options = |context: Option<String>| BuildOptions {
        context,
        module: None,
        layouts: Default::default(),
        ..build.options().clone()
    };
    let of = |context| Build::new(build.files().clone(), build.root(), options(context));
    let contexts: Vec<Build> = match names.is_empty() {
        true => vec![of(None)],
        false => names.into_iter().map(|name| of(Some(name))).collect(),
    };
    let mut wanted = WantedParts::default();
    for of in contexts.iter().filter(|b| b.elaborated().elaborated) {
        let lock = match of.selection() {
            Some(Ok(selection)) => Some(&selection.lock),
            Some(Err(problem)) => return Err(not_made(problem.message.clone())),
            None => None,
        };
        let design = &of.as_written().elaborated().design;
        let substitutes = |path: &Path| of.substitutes(path);
        wanted.add(design, lock, &substitutes, of.catalog(), CANDIDATES);
    }
    let date = today();
    let failed = |e: CliError| not_made(e.to_string());
    let lookup = |name: &str| std::env::var(name).ok();
    let specs = match wanted.parts().len() {
        0 => Vec::new(),
        _ => default_sources(layers_of(build), None, &lookup).map_err(failed)?,
    };
    let known = || known_offers(dir);
    let mut sources = specs
        .iter()
        .map(|s| source_of(s, dir, &known))
        .collect::<Result<Vec<_>, _>>()
        .map_err(failed)?;
    let mut refs: Vec<&mut dyn SupplySource> = sources
        .iter_mut()
        .map(|s| &mut **s as &mut dyn SupplySource)
        .collect();
    let (snapshot, fetched) = fetch(&mut refs, wanted.parts(), &date);
    let mut notes = failures(&fetched);
    let open = unanswered(&fetched);
    if open > 0 || !notes.is_empty() && snapshot.parts.is_empty() {
        let why = notes.join("; ");
        return Err(not_made(format!("no answer of {}: {why}", specs.join(", "))));
    }
    notes.extend(refs.iter().flat_map(|source| source.notes()));
    let path = target_of(build, None, &specs, &date).unwrap_or_else(|| snapshot.file_name());
    let mut snapshot = snapshot;
    // What was asked earlier today and not now stays: another part may count on it.
    if let Ok(before) = read_snapshot(&dir.join(&path)) {
        for (mpn, offers) in before.parts {
            snapshot.parts.entry(mpn).or_insert(offers);
        }
    }
    // The editor writes the file, so what keeps it out of Git has to be there first.
    let allowed = zap_build::project::read_manifest(&zap_fs::OsDisk, dir).map(|m| m.supply_commit);
    notes.extend(
        private::keep_out(&dir.join(&path), &snapshot, &allowed.unwrap_or_default()).map_err(failed)?,
    );
    Ok(Offers {
        file: PinWrite {
            path,
            text: snapshot.to_json(),
        },
        notes,
    })
}
/// The project in each of its contexts, or as it is where it has none.
fn every_context(run: &Run) -> Vec<Run> {
    let mut names = run.build.context_names();
    if names.is_empty() {
        names.extend(run.build.context_name());
    }
    match names.is_empty() {
        true => vec![run.changed(|_| ())],
        false => names.iter().map(|name| run.in_context(name)).collect(),
    }
}

/// What the chosen parts of all contexts lose with the snapshot that was just written, or with the one in `given`.
fn lost_everywhere(common: &Common, env: &Env, given: Option<&FsPath>) -> Result<String, CliError> {
    // Read again, with the new snapshot.
    let run = open(
        project::open(env, common.path.as_deref())?,
        env,
        common.context.as_deref(),
        common.code(),
    )?;
    let contexts = every_context(&run);
    let mut told: Vec<(Lost, Vec<String>)> = Vec::new();
    for of in &contexts {
        if !matches!(of.build.selection(), Some(Ok(_))) {
            continue;
        }
        let inputs = inputs(
            &of.build,
            &run.project.dir,
            given.map(FsPath::to_owned),
            None,
            None,
        )?;
        let Some(Ok(kept)) = of.build.lock(&inputs) else {
            continue;
        };
        for lost in of.build.lost(&inputs, &kept).unwrap_or_default() {
            let name = of.build.context_name();
            match told.iter_mut().find(|(known, _)| *known == lost) {
                Some((_, contexts)) => contexts.extend(name),
                None => told.push((lost, name.into_iter().collect())),
            }
        }
    }
    Ok(lost_text(&told))
}

/// One line for each part that was lost, with the contexts it is chosen in.
fn lost_text(lost: &[(Lost, Vec<String>)]) -> String {
    let mut out = String::new();
    for (lost, contexts) in lost {
        let had = match (lost.left, lost.was.as_str()) {
            (Some(left), was) => format!("has only {left} pieces left at {was}"),
            (None, "") => "has no offer".to_owned(),
            (None, was) => format!("has no offer any more (it was {was})"),
        };
        let paths = lost.paths.join(" ");
        let instead = match &lost.instead {
            Instead::Part(part, offer) => {
                let context = contexts
                    .first()
                    .map(|c| format!(" --context {c}"))
                    .unwrap_or_default();
                let paths: Vec<String> = lost
                    .paths
                    .iter()
                    .map(|p| {
                        if p.contains('[') {
                            format!("'{p}'")
                        } else {
                            p.clone()
                        }
                    })
                    .collect();
                let update = paths.join(" ");
                format!("{part} would replace it ({offer}): `zap lock{context} --update {update}`")
            }
            Instead::Nothing => "nothing else that fits is offered".to_owned(),
            Instead::Frozen => "the context allows no other part".to_owned(),
        };
        let within = match contexts.is_empty() {
            true => String::new(),
            false => format!(" ({})", contexts.join(", ")),
        };
        out.push_str(&format!(
            "warning: {paths}{within}: {} {had}; {instead}\n",
            lost.part
        ));
    }
    out
}
/// What parts are chosen from when nothing is said: the newest snapshots, with the least change.
pub fn newest(build: &Build, dir: &FsPath) -> Result<LockRequest, CliError> {
    inputs(build, dir, None, None, None)
}

fn snapshot_file(project_dir: &FsPath, layer: &LayerName, date: &str) -> PathBuf {
    project_dir.join(layer.dir()).join(format!("{date}.json"))
}

pub fn supply_import(args: &SupplyImportArgs, env: &Env, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.project.as_deref())?;
    let read_as = match args.layer.kind {
        LayerKind::Shelf => import::shelf,
        LayerKind::JlcpcbPrivate => import::jlcpcb_private,
        LayerKind::Jlcpcb | LayerKind::Distributors => {
            return Err(CliError::supply_layer(args.layer.to_string()));
        }
    };
    let file = env.cwd.join(&args.file);
    let date = args.date.clone().unwrap_or_else(today);
    let imported =
        read_as(&read(&file)?, &date).map_err(|e| CliError::supply(file.display().to_string(), e))?;
    let target = snapshot_file(&project.dir, &args.layer, &date);
    write_file(&target, &imported.snapshot.to_json())?;
    for note in &imported.notes {
        write_all(err, &format!("warning: {note}\n"))?;
    }
    write_all(
        err,
        &format!(
            "wrote {} ({} parts)\n",
            target.display(),
            imported.snapshot.parts.len()
        ),
    )?;
    Ok(0)
}
/// What `zap lock` and `zap select` make a lock from besides the design. The context states the weights
/// and the number of boards.
fn inputs(
    build: &Build,
    dir: &FsPath,
    snapshot: Option<PathBuf>,
    update: Option<&[String]>,
    boards: Option<u64>,
) -> Result<LockRequest, CliError> {
    let previous = match build.selection() {
        Some(Ok(selection)) => Some(selection.lock.clone()),
        _ => None,
    };
    let one = |file: Option<PathBuf>| -> Result<Option<(String, Snapshot)>, CliError> {
        let read = |file: PathBuf| Ok((project_relative(dir, &file), read_snapshot(&file)?));
        file.map(read).transpose()
    };
    let update: Option<Vec<Path>> = match update {
        None => None,
        Some(paths) => Some(
            paths
                .iter()
                .map(|p| Path::parse(p).ok_or_else(|| CliError::instance(p.clone())))
                .collect::<Result<_, _>>()?,
        ),
    };
    let boards = boards
        .or_else(|| Some(build.production().filter(|p| p.context.is_some())?.plan_quantity))
        .or_else(|| previous.as_ref().map(|l| l.boards))
        .unwrap_or(1);
    let supply = match (snapshot, build.context_supply()) {
        (Some(file), _) => Supply::flat(one(Some(file))?),
        (None, Some((supply, _))) => supply,
        (None, None) => Supply::flat(one(newest_snapshot(dir)?)?),
    };
    Ok(LockRequest {
        previous,
        supply,
        update,
        boards,
        profile: build.selection_profile().unwrap_or_default(),
    })
}

/// Tells of the supply layers of the context that have no data; whether there are some.
pub fn supply_is_missing<W: World>(
    run: &Run<W>,
    common: &Common,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<bool, CliError> {
    let problems = run.build.context_supply().map_or_else(Vec::new, |(_, p)| p);
    if problems.is_empty() {
        return Ok(false);
    }
    let a = run.analysis_with(problems);
    report(&a.sources, &a.diagnostics, common, out, err)?;
    Ok(true)
}

/// The findings of selection as lines of text: changes against the previous lock, choices that break a
/// check, candidates excluded for breaking one.
fn findings_text(locked: &Locked, supply: &Supply) -> String {
    let mut out = String::new();
    for short in supply.overdrawn(&locked.resolved.assignment.purchases) {
        out.push_str(&format!("  {short}\n"));
    }
    for change in &locked.changes {
        out.push_str(&format!(
            "  {}: {} {} → {} ({})\n",
            change.path,
            change.class,
            if change.from.is_empty() {
                "(none)"
            } else {
                &change.from
            },
            if change.to.is_empty() {
                "(none)"
            } else {
                &change.to
            },
            change.why
        ));
    }
    for (path, diags) in &locked.resolved.broken {
        for d in diags {
            out.push_str(&format!(
                "  {path}: the chosen part breaks {}: {}\n",
                d.code.0, d.message
            ));
        }
    }
    for d in &locked.resolved.together {
        out.push_str(&format!(
            "  the chosen parts together break {}: {}\n",
            d.code.0, d.message
        ));
    }
    for (path, mpn, why) in &locked.resolved.excluded {
        out.push_str(&format!("  {path}: {mpn} not taken, {why}\n"));
    }
    out
}

pub fn lock(args: &LockArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    // Before the old lock is read: nobody changes it in between.
    let writer = LockWriter::claim(&project.dir, err)?;
    let run = open_session(
        project,
        env,
        args.common.context.as_deref(),
        args.common.code(),
        writer.seat(),
    )?;
    let a = run.analysis();
    if Tally::of(&a.diagnostics).fails(args.common.deny_warnings) {
        report(&a.sources, &a.diagnostics, &args.common, out, err)?;
        return Ok(1);
    }
    if args.snapshot.is_none() && supply_is_missing(&run, &args.common, out, err)? {
        return Ok(1);
    }
    let dir = run.project.dir.clone();
    let inputs = inputs(
        &run.build,
        &dir,
        args.snapshot.as_ref().map(|file| env.cwd.join(file)),
        args.update.as_deref(),
        args.boards,
    )?;
    let planned = run.build.production().filter(|p| p.context.is_some());
    if let Some(planned) = planned.filter(|p| p.plan_quantity != inputs.boards) {
        return Err(CliError::boards_in_context(
            planned.context.clone().unwrap_or_default(),
        ));
    }
    let new = match run.build.lock(&inputs) {
        Some(Ok(new)) => new,
        Some(Err(problem)) => return refused(&run, problem, &args.common, out, err),
        None => return Err(CliError::no_pins(dir.display().to_string())),
    };
    let locked = &new.locked;
    if new.selection.outcome.state == State::Stale {
        let text = "zap.lock not written: a context these parts are for allows no change (`allow: Frozen`)\n";
        write_all(err, text)?;
        return Ok(1);
    }
    let human = args.common.message_format == MessageFormat::Human;
    if let Some(allow) = args.allow {
        let over: Vec<&Change> = locked.changes.iter().filter(|c| c.class > allow).collect();
        if !over.is_empty() {
            let mut text = format!(
                "zap.lock not written: {} change(s) beyond `{allow}`:\n",
                over.len()
            );
            for c in over {
                text.push_str(&format!(
                    "  {}: {} {} → {} ({})\n",
                    c.path, c.class, c.from, c.to, c.why
                ));
            }
            write_all(err, &text)?;
            return Ok(1);
        }
    }
    let writes = new
        .writes()
        .map_err(|e| CliError::supply(dir.join(LOCK).display().to_string(), e))?;
    for write in &writes {
        writer.write_at(&dir, &write.path, &write.text)?;
    }
    if human {
        let unchanged = inputs.previous.as_ref().map_or(0, |_| {
            locked.lock.parts.len()
                - locked
                    .changes
                    .iter()
                    .filter(|c| c.class != ChangeClass::Unchanged)
                    .count()
        });
        let open = locked
            .lock
            .parts
            .values()
            .filter(|p| p.origin == PartOrigin::Open)
            .count();
        let distinct = locked.resolved.assignment.purchases.len();
        let mut summary = format!(
            "wrote {} ({} instances, {distinct} distinct parts: {unchanged} unchanged, {open} without a part",
            dir.join(LOCK).display(),
            locked.lock.parts.len()
        );
        let lines = priced(&locked.lock, &inputs.supply, inputs.boards);
        for (currency, total) in totals(&lines) {
            summary.push_str(&format!(
                "; {total} {currency} for {} board{}",
                inputs.boards,
                if inputs.boards == 1 { "" } else { "s" }
            ));
        }
        summary.push_str(")\n");
        if open > 0 {
            let parts = locked.lock.parts.iter();
            let open = parts.filter(|(_, p)| p.origin == PartOrigin::Open);
            let names: Vec<String> = open.map(|(path, _)| path.to_string()).collect();
            summary.push_str(&format!("  without a part: {}\n", names.join(", ")));
        }
        summary.push_str(&findings_text(locked, &new.selection.supply));
        let context = run.build.context_name();
        let lost = run.build.lost(&inputs, &new).unwrap_or_default().into_iter();
        let lost: Vec<_> = lost.map(|l| (l, context.clone().into_iter().collect())).collect();
        summary.push_str(&lost_text(&lost));
        write_all(err, &summary)?;
    }
    Ok(0)
}

/// Reports why there is no lock.
fn refused<W: World>(
    run: &Run<W>,
    problem: Diagnostic,
    common: &Common,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let a = run.analysis_with(vec![problem]);
    report(&a.sources, &a.diagnostics, common, out, err)?;
    Ok(1)
}
pub fn select(
    args: &SelectArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    let run = open_current(
        project,
        env,
        args.common.context.as_deref(),
        args.common.code(),
        err,
    )?;
    let a = run.analysis();
    if Tally::of(&a.diagnostics).fails(args.common.deny_warnings) {
        report(&a.sources, &a.diagnostics, &args.common, out, err)?;
        return Ok(1);
    }
    if args.snapshot.is_none() && supply_is_missing(&run, &args.common, out, err)? {
        return Ok(1);
    }
    let dir = run.project.dir.clone();
    let inputs = inputs(
        &run.build,
        &dir,
        args.snapshot.as_ref().map(|file| env.cwd.join(file)),
        args.update.as_deref(),
        args.boards,
    )?;
    let new = match run.build.lock(&inputs) {
        Some(Ok(new)) => new,
        Some(Err(problem)) => return refused(&run, problem, &args.common, out, err),
        None => return Err(CliError::no_pins(dir.display().to_string())),
    };
    let locked = &new.locked;
    let text = match &args.explain {
        Some(instance) => {
            let Some(path) = Path::parse(instance) else {
                return Err(CliError::instance(instance.clone()));
            };
            match explain(locked, new.item(&path.to_string())) {
                Some(text) => text,
                None => return Err(CliError::instance(instance.clone())),
            }
        }
        None => assignment_text(locked, &inputs, &new.selection.supply),
    };
    write_all(out, &text)?;
    Ok(0)
}

/// One line per instance: path, part, offer, its share of what the parts cost (money, in the offer's
/// currency) and of the selection's penalties (a score: stock, preference, distinct parts and fees, policy,
/// unavailability, as the profile weighs them); then the purchases and the totals, money and score apart.
fn assignment_text(locked: &Locked, inputs: &LockRequest, supply: &Supply) -> String {
    let resolved = &locked.resolved;
    let mut out = format!(
        "profile {}, {} board{}\n{:<14} {:<40} {:<18} {:>14} {:>9}\n",
        inputs.profile.name,
        inputs.boards,
        if inputs.boards == 1 { "" } else { "s" },
        "instance",
        "part",
        "offer",
        "cost",
        "penalty",
    );
    for assigned in &resolved.assignment.lines {
        let (part, offer) = match &assigned.choice {
            Some(c) => (
                format!("{} {}", c.manufacturer, c.mpn),
                c.offer.as_ref().map_or_else(
                    || {
                        let shelves: Vec<&str> = c.taken.iter().map(|t| t.layer.as_str()).collect();
                        match shelves.iter().any(|s| !s.is_empty()) {
                            true => shelves.join(", "),
                            false => "(no offer)".to_owned(),
                        }
                    },
                    |o| format!("{} {}", o.distributor, o.sku),
                ),
            ),
            None => ("(none)".to_owned(), String::new()),
        };
        let cost = money_share(&resolved.assignment.purchases, &assigned.path).map_or_else(
            || "-".to_owned(),
            |(v, currency)| format!("{} {currency}", fixed4(v)),
        );
        let alternates = resolved.verified.get(&assigned.path).map_or(0, Vec::len);
        out.push_str(&format!(
            "{:<14} {:<40} {:<18} {:>14} {:>9.4}  {} alt\n",
            assigned.path,
            part,
            offer,
            cost,
            penalty(&assigned.breakdown),
            alternates
        ));
    }
    let total = &resolved.assignment.total;
    let mut money: std::collections::BTreeMap<String, i128> = std::collections::BTreeMap::new();
    for p in &resolved.assignment.purchases {
        if let Some((v, currency)) = purchase_money(p) {
            *money.entry(currency).or_default() += v;
        }
    }
    let money: Vec<String> = money
        .iter()
        .map(|(currency, v)| format!("{} {currency}", fixed4(*v)))
        .collect();
    let mut penalties = *total;
    penalties.price = 0.0;
    out.push_str(&format!(
        "{} distinct parts; parts cost {} for {} board{}; penalties {:.4} ({}); objective {:.4}\n",
        resolved.assignment.purchases.len(),
        if money.is_empty() {
            "nothing".to_owned()
        } else {
            money.join(" + ")
        },
        inputs.boards,
        if inputs.boards == 1 { "" } else { "s" },
        penalty(total),
        penalties.text(),
        total.total(),
    ));
    out.push_str(&findings_text(locked, supply));
    out
}

/// The terms of `b` that are no purchase price: the selection's penalties.
fn penalty(b: &zap_solvers::supply::Breakdown) -> f64 {
    b.stock + b.prefer + b.parts + b.policy + b.unavailable
}

/// What buying `p` costs, in 1/10 000 of its offer's currency: the pieces not taken from stock at the
/// offer's price break.
fn purchase_money(p: &zap_solvers::supply::Purchase) -> Option<(i128, String)> {
    let offer = p.offer.as_ref()?;
    let buy = p.needed.saturating_sub(p.from_stock);
    if buy == 0 {
        return Some((0, offer.currency.clone()));
    }
    let v = offer.extended_price(buy)?.to_scaled_i128(4)?;
    Some((v, offer.currency.clone()))
}

/// The share of `path` in the money of the purchase that builds it (an equal part per reference).
fn money_share(purchases: &[zap_solvers::supply::Purchase], path: &str) -> Option<(i128, String)> {
    let p = purchases
        .iter()
        .find(|p| p.references.iter().any(|r| r == path))?;
    let (v, currency) = purchase_money(p)?;
    let n = i128::try_from(p.references.len()).ok()?.max(1);
    Some((v / n, currency))
}

/// `v` in 1/10 000 as a decimal with four places.
fn fixed4(v: i128) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let a = v.unsigned_abs();
    format!("{sign}{}.{:04}", a / 10_000, a % 10_000)
}

/// Why `path` gets its part.
fn explain(locked: &Locked, path: &str) -> Option<String> {
    let resolved = &locked.resolved;
    let line = resolved.demand.line(path)?;
    let assigned = resolved.assignment.line(path)?;
    let mut out = format!("{path}: {}\n", line.def);
    let satisfy = line.candidates.len();
    if line.considered > 0 {
        out.push_str(&format!(
            "  {} family parts considered, {satisfy} satisfy the instance\n",
            line.considered
        ));
    }
    if !line.ruled_out.is_empty() {
        let ruled: Vec<String> = line.ruled_out.iter().map(|(f, n)| format!("{f} ({n})")).collect();
        out.push_str(&format!("  ruled out by: {}\n", ruled.join(", ")));
    }
    for (p, mpn, why) in &resolved.excluded {
        if p == path {
            out.push_str(&format!("  excluded {mpn}: {why}\n"));
        }
    }
    match &assigned.choice {
        Some(choice) => {
            let candidate = &line.candidates[choice.candidate];
            out.push_str(&format!("  chosen {} {}", choice.manufacturer, choice.mpn));
            if !candidate.family.is_empty() {
                out.push_str(&format!(" ({}, {})", candidate.family, candidate.package));
            }
            out.push('\n');
            out.push_str(&format!("  why: {}\n", assigned.reason));
            out.push_str(&format!(
                "  cost {:.4}: {}\n",
                assigned.breakdown.total(),
                assigned.breakdown.text()
            ));
            if !candidate.scores.is_empty() {
                let scores: Vec<String> = candidate.scores.iter().map(|(f, s)| format!("{f} {s}")).collect();
                out.push_str(&format!("  preference scores: {}\n", scores.join(", ")));
            }
        }
        None => out.push_str(&format!("  no part: {}\n", assigned.reason)),
    }
    if let Some(diags) = resolved.broken.get(path) {
        for d in diags {
            out.push_str(&format!("  breaks {}: {}\n", d.code.0, d.message));
        }
    }
    if !assigned.others.is_empty() {
        out.push_str("  other parts, by added cost if this instance alone took them:\n");
        for r in assigned.others.iter().take(10) {
            let c = &line.candidates[r.candidate];
            let offer = r.offer.as_ref().map_or_else(
                || "no offer".to_owned(),
                |o| format!("{} {}, stock {}", o.distributor, o.sku, o.stock),
            );
            out.push_str(&format!(
                "    +{:.4}  {} {} ({}; {offer})\n",
                r.delta, r.manufacturer, r.mpn, c.package
            ));
        }
        if assigned.others.len() > 10 {
            out.push_str(&format!("    .. and {} more\n", assigned.others.len() - 10));
        }
    }
    let verified = resolved.verified.get(path).cloned().unwrap_or_default();
    for r in &verified {
        out.push_str(&format!(
            "  alternate (verified): {} {} +{:.4}\n",
            r.manufacturer, r.mpn, r.delta
        ));
    }
    for (r, why) in resolved.rejected.get(path).into_iter().flatten() {
        out.push_str(&format!(
            "  alternate rejected: {} {}: {why}\n",
            r.manufacturer, r.mpn
        ));
    }
    if verified.is_empty() && assigned.choice.is_some() {
        out.push_str("  no verified drop-in alternate\n");
    }
    Some(out)
}
pub fn supply_price(
    args: &SupplyPriceArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let project = project::open(env, args.path.as_deref())?;
    let dir = project.dir.display().to_string();
    let run = open(project, env, args.context.as_deref(), Runtime::default())?;
    let LockSupplier { lock, supply, .. } = match run.build.supplier() {
        Ok(Some(supplier)) => supplier.clone(),
        Ok(None) => return Err(CliError::no_lock(dir)),
        Err(problem) => {
            let common = Common {
                path: args.path.clone(),
                context: args.context.clone(),
                message_format: MessageFormat::Human,
                deny_warnings: false,
                trust: Vec::new(),
            };
            return refused(&run, problem, &common, out, err);
        }
    };
    let boards = args.boards.unwrap_or(lock.boards);
    let lines = priced(&lock, &supply, boards);
    let csv = priced_csv(&lines);
    match &args.csv {
        Some(path) if path.as_os_str() == "-" => write_all(out, &csv)?,
        Some(path) => {
            let target = env.cwd.join(path);
            write_file(&target, &csv)?;
            write_all(err, &format!("wrote {}\n", target.display()))?;
        }
        None => {
            for line in &lines {
                let price = match (line.unit_price, line.extended_price) {
                    (Some(unit), Some(ext)) => format!("{ext} {} ({unit} each)", line.currency),
                    _ if line.on_hand == line.needed => "on hand".to_owned(),
                    _ => "no price".to_owned(),
                };
                let price = match line.on_hand {
                    n if n > 0 && n < line.needed => format!("{price}, {n} more on hand"),
                    _ => price,
                };
                let sku = if line.on_hand == line.needed {
                    String::new()
                } else if line.sku.is_empty() {
                    "(no offer)".to_owned()
                } else {
                    format!("{} {}", line.distributor, line.sku)
                };
                write_all(
                    out,
                    &format!(
                        "{:<20} {:<22} {:>6} x  {price}  {}\n",
                        line.mpn,
                        sku,
                        line.ordered,
                        line.references.join(" ")
                    ),
                )?;
            }
            for (currency, total) in totals(&lines) {
                write_all(out, &format!("total {total} {currency} for {boards} boards\n"))?;
            }
        }
    }
    Ok(0)
}
