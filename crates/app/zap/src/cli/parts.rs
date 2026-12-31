//! `zap parts <instance>`: the part an instance is. A curated part (`part: PartId`, std::parts)
//! shows its manufacturer part, datasheet, the source of its data and which pin goes onto which pad of its
//! footprint; a resistor or capacitor shows what it requires and the family parts that satisfy it
//! ([`zap_solvers::parts::select`]), cheapest first, with the fields that ruled the others out.

use std::fmt::Write as _;
use std::io::Write;

use zap_build::Build;
use zap_geom::board::{Footprints, resolve};
use zap_lang::facts::release::{Definition, Verification};
use zap_model::{Design, Path};
use zap_solvers::parts::{Catalog, PartId, Requirement, Source, package_key, select};

use crate::cli::Env;
use crate::cli::args::PartsArgs;
use crate::cli::commands::{open, report};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{Tally, write_all};

pub fn parts(args: &PartsArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    let run = open(project, env, args.common.context.as_deref(), args.common.code())?;
    let a = run.analysis();
    // Warnings are `zap check`'s business; only a design that fails is reported here.
    if Tally::of(&a.diagnostics).fails(args.common.deny_warnings) {
        report(&a.sources, &a.diagnostics, &args.common, out, err)?;
        return Ok(1);
    }
    let design = &a.elaborated.design;
    let path = Path::parse(&args.instance)
        .filter(|p| design.instance(p).is_some())
        .ok_or_else(|| CliError::instance(args.instance.clone()))?;
    write_all(
        out,
        &describe(
            design,
            run.build.catalog(),
            &run.build.setup().footprints,
            &path,
            args.limit,
        ),
    )?;
    write_all(out, &origins(&run.build, &path))?;
    write_all(out, &second_sources(&run.build, &path))?;
    if let Some(bought) = run.build.bought(&path) {
        write_all(out, &format!("  bought as  {bought}\n"))?;
    }
    Ok(0)
}

/// Where the part and its land pattern come from, how far they were checked, and whether anything says what the part bears.
fn origins(build: &Build, path: &Path) -> String {
    let origins = build.origins(path);
    let mut text = String::new();
    for origin in &origins {
        let what = match origin.of {
            Definition::Part => "from",
            Definition::Package => "package from",
        };
        let status = match &origin.status {
            Verification::Imported => "imported, nobody has checked it".to_owned(),
            Verification::Checked => "pins and pads compared, not checked against the datasheet".to_owned(),
            Verification::Verified { by, on } => format!("verified by {by} on {on}"),
        };
        let _ = write!(
            text,
            "  {what} {} {}, fetched {}\n    status   {status}\n    licence  {}\n    address  {}\n    hash     {}\n",
            origin.source, origin.id, origin.fetched, origin.licence, origin.url, origin.hash
        );
    }
    if let Some(limits) = build.part_limits(path) {
        let _ = write!(text, "  limits     {}", limits.text());
        if !limits.open.is_empty() {
            let open: Vec<String> = limits.open.iter().map(Path::to_string).collect();
            let _ = write!(text, "; nothing says what it bears at {}", open.join(", "));
        }
        text.push('\n');
    }
    text
}
/// What can be bought for the part that the source names at `path`; the one the design is built with is marked.
fn second_sources(build: &Build, path: &Path) -> String {
    let substitutes = build.substitutes(path);
    let named = &build.as_written().elaborated().design;
    let (Some(part), Some(instance)) = (PartId::of(named, path), named.instance(path)) else {
        return String::new();
    };
    if substitutes.is_empty() {
        return String::new();
    }
    let short = |name: &str| name.rsplit("::").next().unwrap_or(name).to_owned();
    let stands = build
        .elaborated()
        .design
        .instance(path)
        .map(|i| short(i.type_name()));
    let mark = |name: &str| match stands.as_deref() == Some(name) {
        true => '*',
        false => ' ',
    };
    let own = short(instance.type_name());
    let mut text = format!(
        "  sources (* the design is built with)\n  {} {own}: {part}, named in the source\n",
        mark(&own)
    );
    for s in &substitutes {
        let _ = write!(text, "  {} {}: {}", mark(&s.component), s.component, s.part);
        if !s.lacks.is_empty() {
            let _ = write!(text, ", does not state {}", s.lacks.join(", "));
            if !s.allowed {
                text.push_str(" and is not chosen (`unrated`)");
            }
        }
        text.push('\n');
    }
    text
}

/// The report for the instance at `path`.
pub fn describe(
    design: &Design,
    catalog: &Catalog,
    footprints: &Footprints,
    path: &Path,
    limit: usize,
) -> String {
    let mut text = String::new();
    let def = design.instance(path).map_or("", |i| i.type_name());
    let _ = writeln!(text, "{path}: {def}");
    if let Some(part) = PartId::of(design, path) {
        curated(&mut text, design, footprints, path, &part);
    } else if let Some(req) = Requirement::of(design, path) {
        candidates(&mut text, catalog, &req, limit);
    } else {
        let _ = writeln!(
            text,
            "  no manufacturer part: it states no `part` and no family covers `{def}`"
        );
    }
    text
}

fn curated(text: &mut String, design: &Design, footprints: &Footprints, path: &Path, part: &PartId) {
    let _ = writeln!(text, "  part       {part}");
    if !part.datasheet.is_empty() {
        let _ = writeln!(text, "  datasheet  {}", part.datasheet);
    }
    let source = match part.source {
        Source::Datasheet => "checked against the datasheet",
        Source::Unverified => "unverified: check every value against the datasheet before ordering",
    };
    let _ = writeln!(text, "  data       {source}");
    let package = design
        .instance(path)
        .and_then(|i| i.params.get(zap_geom::board::PACKAGE_PARAM))
        .and_then(package_key);
    let footprint = resolve(design, path, footprints);
    let _ = writeln!(
        text,
        "  package    {} (footprint {})",
        package.as_deref().unwrap_or("unspecified"),
        footprint.footprint.name
    );
    let _ = writeln!(text, "  pads");
    for (pad, pin) in footprint.footprint.pads.iter().zip(&footprint.pins) {
        let pin = pin
            .as_ref()
            .map_or_else(|| "(not connected)".to_owned(), |p| relative(path, p));
        let _ = writeln!(text, "    {:>4}  {pin}", pad.number);
    }
    for d in &footprint.diagnostics {
        let _ = writeln!(text, "  {}: {}", d.code.as_str(), d.message);
    }
}

fn candidates(text: &mut String, catalog: &Catalog, req: &Requirement, limit: usize) {
    let wants = req.wants();
    let _ = writeln!(
        text,
        "  requires   {}",
        if wants.is_empty() {
            "anything".to_owned()
        } else {
            wants.join(", ")
        }
    );
    let selection = select(catalog, req);
    let families: Vec<String> = catalog
        .families
        .iter()
        .filter(|f| f.kind() == req.kind)
        .map(zap_solvers::parts::Family::name)
        .collect();
    let _ = writeln!(
        text,
        "  {} of {} candidates satisfy it ({})",
        selection.matches.len(),
        selection.considered,
        families.join(", ")
    );
    for candidate in selection.matches.iter().take(limit) {
        let fields: Vec<String> = candidate
            .fields
            .iter()
            .map(|(name, set)| format!("{name} {set}"))
            .chain(
                candidate
                    .choices
                    .iter()
                    .map(|(name, value)| format!("{name} {value}")),
            )
            .collect();
        let _ = writeln!(
            text,
            "    {:<22} {:<15} {}",
            candidate.part.mpn,
            candidate.package,
            fields.join(", ")
        );
    }
    if selection.matches.len() > limit {
        let _ = writeln!(text, "    .. {} more (--limit)", selection.matches.len() - limit);
    }
    if selection.matches.iter().any(|c| !c.part.orderable()) {
        let _ = writeln!(
            text,
            "  `?` and `*` in a number are codes the family leaves open (thickness, packaging): see the datasheet"
        );
    }
    if !selection.ruled_out.is_empty() {
        let ruled: Vec<String> = selection
            .ruled_out
            .iter()
            .map(|(name, n)| format!("{name} ({n})"))
            .collect();
        let _ = writeln!(text, "  ruled out by {}", ruled.join(", "));
    }
    if selection.matches.is_empty() {
        for way in req.ways_out(catalog) {
            let _ = writeln!(text, "  there is   {way}");
        }
    }
    if !selection.unchecked.is_empty() {
        let names: Vec<&str> = selection.unchecked.iter().map(String::as_str).collect();
        let _ = writeln!(text, "  not checked (no family data): {}", names.join(", "));
    }
    let _ = writeln!(
        text,
        "  family data is unverified: check the chosen part's datasheet before ordering"
    );
}

fn relative(scope: &Path, pin: &Path) -> String {
    match pin.segments().get(scope.segments().len()..) {
        Some(rest) if pin.starts_with(scope) => Path::from_segments(rest.to_vec()).to_string(),
        _ => pin.to_string(),
    }
}
