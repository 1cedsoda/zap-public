//! The checks of an elaborated design, which [`crate::Build`] puts together: `zap check`, the editor, the language server
//! and MCP report the same findings.
//!
//! - [`project_footprints`]: the target's options for land patterns with the footprints of the project
//!   (`footprints/<name>.kicad_mod`) that the design names.
//! - [`lock_findings`]: `lock.unreadable` of `zap.lock/parts.toml` and `moved.stale`.
//! - [`drawing_findings`]: `sch.invalid` on stated wires that no bus can be drawn for.
//! - [`drc_findings`]: the design rule findings (`drc.*`) with the manifest's `[lints]` levels.
//!
//! Pure: everything comes through the [`zap_base::world::World`] port.

use std::collections::{BTreeMap, BTreeSet};
use zap_base::diag::{Code, Diagnostic, FileId, Span};
use zap_base::files::LOCK_PARTS;
use zap_base::world::{Root, VPath, World};
use zap_geom::board::{Board, Footprint, Footprints};
use zap_geom::layers::FabProfile;
use zap_lang::facts::BoardFinding;
use zap_lang::outcome::Elaborated;
use zap_lang::project::Manifest;
use zap_model::{Design, Path, Value};
use zap_rules::drc::{Drc, Violation};
use zap_solvers::supply::{Lock, Snapshot, Supply};

mod schema;

pub use schema::manifest_schema;
#[cfg(test)]
mod tests;

/// A `[lints]` key `drc.<name>` or `assembly.<name>` that is no design rule (warning, at the key).
pub const UNKNOWN_RULE: Code = Code("project.unknown_rule");
/// `--context` or `default_context` names no context (error, at the name in `zap.toml`).
pub const UNKNOWN_CONTEXT: Code = Code("project.unknown_context");
/// A file of `zap.lock` or a snapshot it records cannot be read (error, at the file).
pub const LOCK_UNREADABLE: Code = Code("lock.unreadable");
/// A supply layer of the context has no snapshot (error, at `supply`).
pub const SUPPLY_MISSING: Code = Code("supply.missing");

/// The error for a context nobody declares.
pub(crate) fn unknown_context(name: &str, span: Span, known: &[String]) -> Diagnostic {
    let hint = match known {
        [] => "the project declares no context; write one in `contexts.zap` beside its main file".to_owned(),
        known => format!("known: {}", known.join(", ")),
    };
    Diagnostic::error(UNKNOWN_CONTEXT, span, format!("there is no context `{name}`")).with_hint(hint)
}

/// The options of land patterns for `target`: its mask expansion, and silkscreen at least as wide as
/// it prints and as far from the mask openings as it keeps ([`zap_solvers::board::BoardSetup::of`]).
pub fn footprints(target: Option<&FabProfile>) -> Footprints {
    zap_solvers::board::BoardSetup::of(target).footprints
}

pub use zap_lang::project::discover::FOOTPRINT_DIR;

/// The footprints of the project that the design names (`package: Fixed("<name>")`), read from
/// `footprints/<name>.kicad_mod` through the world (`zap_io::kicad`), each with why it cannot be read. A missing file is
/// left out. For both the part reports `footprint.unknown_package`.
fn named_footprints(world: &dyn World, design: &Design) -> BTreeMap<String, Result<Footprint, String>> {
    let mut names = BTreeSet::new();
    for instance in design.instances().values() {
        if let Some(Value::Variant { variant, fields, .. }) =
            instance.params.get(zap_geom::board::PACKAGE_PARAM)
            && variant.as_str() == "Fixed"
            && let Some(Value::Str(name)) = fields.values().next()
        {
            names.insert(name.clone());
        }
    }
    names
        .into_iter()
        .filter_map(|name| {
            let (_, text) = read(world, &format!("{FOOTPRINT_DIR}/{name}.kicad_mod"))?;
            let footprint = text.and_then(|t| {
                let (mut footprint, _) = zap_io::kicad::read_footprint(&t).map_err(|e| e.to_string())?;
                footprint.name.clone_from(&name);
                Ok(footprint)
            });
            Some((name, footprint))
        })
        .collect()
}

/// [`footprints`] for `target` with those of the project that the design names.
pub fn project_footprints(world: &dyn World, design: &Design, target: Option<&FabProfile>) -> Footprints {
    Footprints {
        named: named_footprints(world, design),
        ..footprints(target)
    }
}
/// What the rules written in Zap found on `board`, as every front end reads it: in the order of the code, then the place.
pub(crate) fn found_on_board(board: &Board, target: &FabProfile, found: Vec<BoardFinding>) -> Drc {
    let mut violations: Vec<Violation> = found
        .into_iter()
        .map(|f| Violation {
            code: f.code,
            severity: f.severity,
            message: f.message,
            at: f.at,
            layer: f
                .layer
                .and_then(|l| board.stackup.layer(l))
                .map(|l| l.name.clone()),
            paths: f.paths,
            nets: f.nets,
            span: f.span,
            labels: f.labels,
            hint: f.hint,
            fix: f.fix,
            gap: f.gap,
        })
        .collect();
    let rank = |v: &Violation| zap_rules::drc::codes::ALL.iter().position(|c| *c == v.code);
    let place = |v: &Violation| v.at.map(|r| (r.min.x, r.min.y, r.max.x, r.max.y));
    // A code of a project comes after those of std.
    let key = |v: &Violation| (rank(v).is_none(), rank(v), place(v), v.span);
    violations.sort_by(|a, b| key(a).cmp(&key(b)).then_with(|| a.cmp(b)));
    violations.dedup();
    let is_note = |v: &Violation| zap_rules::drc::codes::NOTES.contains(&v.code);
    let (notes, violations) = violations.into_iter().partition(is_note);
    Drc {
        target: target.name.clone().into_owned(),
        violations,
        notes,
    }
}
/// The findings of `drc` with the manifest's `[lints]` levels applied, and its keys that are no rule.
/// Waivers are applied by the analysis.
pub fn drc_findings(manifest: &Manifest, drc: &Drc) -> Vec<Diagnostic> {
    let mut kept: Vec<Diagnostic> = drc.diagnostics();
    let mut problems = Vec::new();
    for (code, level) in &manifest.drc {
        if !zap_rules::drc::codes::ALL.iter().any(|c| c.as_str() == code) {
            problems.push(
                Diagnostic::warning(UNKNOWN_RULE, level.span, format!("`{code}` is no design rule"))
                    .with_hint(format!(
                        "known: {}",
                        zap_rules::drc::codes::ALL.map(|c| c.as_str()).join(", ")
                    )),
            );
        }
    }
    zap_lang::project::apply_levels(&manifest.drc, &mut kept, &mut problems);
    kept.extend(problems);
    kept
}

/// `lock.unreadable` of the project's `zap.lock/parts.toml`, and `moved.stale` for a `moved` that neither the sources nor
/// the pinned results need, which name the paths `pinned`.
pub fn lock_findings(world: &dyn World, design: &Design, pinned: &BTreeSet<Path>) -> Vec<Diagnostic> {
    let mut out = zap_solvers::supply::moved_stale(design, pinned);
    if let Some((file, text)) = read(world, LOCK_PARTS)
        && let Err(why) = text.and_then(|t| Lock::from_toml(&t).map_err(|e| e.to_string()))
    {
        out.push(unreadable(file, LOCK_PARTS, &why));
    }
    out
}
/// The snapshots `lock` names, without those the project does not have any more.
pub(crate) fn locked_supply(world: &dyn World, lock: &Lock) -> Result<Supply, Diagnostic> {
    Supply::of_lock(lock, |path| snapshot(world, path))
}

/// The snapshot at `path`; `None` where there is no such file.
pub(crate) fn snapshot(world: &dyn World, path: &str) -> Result<Option<Snapshot>, Diagnostic> {
    let Some((file, text)) = read(world, path) else {
        return Ok(None);
    };
    text.and_then(|t| Snapshot::from_json(&t).map_err(|e| e.to_string()))
        .map(Some)
        .map_err(|why| {
            let message = format!("`{path}` cannot be read: {why}");
            Diagnostic::error(LOCK_UNREADABLE, Span::new(file, 0, 0), message)
                .with_hint("fetch or import it again with `zap supply`")
        })
}
/// The name of the land pattern of each instance. The pinned parts keep it, so a footprint of the project counts as the
/// placeholder here, as it did when they were pinned.
pub fn footprint_names(e: &Elaborated) -> impl Fn(&Path) -> Option<String> + '_ {
    let none = Footprints::default();
    move |path: &Path| {
        Some(match e.parts.get(path) {
            Some(made) => made.footprint.name.clone(),
            None => zap_geom::board::resolve(&e.design, path, &none)
                .footprint
                .name
                .clone(),
        })
    }
}

/// The file at `path` of the project: its id and text, `None` when the project has no such file.
pub(crate) fn read(world: &dyn World, path: &str) -> Option<(FileId, Result<String, String>)> {
    let vpath = VPath::new(path).ok()?;
    let file = world.resolve(&Root::Project, &vpath).ok()?;
    let text = world
        .source(file)
        .map(|s| s.text().to_owned())
        .map_err(|e| e.to_string());
    Some((file, text))
}

pub(crate) fn unreadable(file: FileId, name: &str, why: &str) -> Diagnostic {
    Diagnostic::error(
        LOCK_UNREADABLE,
        Span::new(file, 0, 0),
        format!("`{name}` cannot be read: {why}"),
    )
    .with_hint("write it again with `zap lock`")
}

/// The `sch.invalid` errors on stated wires between interface values that no bus can be drawn for.
pub fn drawing_findings(e: &Elaborated) -> Vec<Diagnostic> {
    let node = |p: &Path| e.design.nodes().contains_key(p);
    // Wires of one net need no look at the symbols.
    if e.schematic.wires.iter().all(|w| node(&w.from) && node(&w.to)) {
        return Vec::new();
    }
    let options = zap_model::schematic::stated_options(&e.schematic, &e.purposes);
    let nets = zap_geom::schematic::DesignNets::new(&e.design).with_symbols(&e.symbols);
    let refused = zap_solvers::schematic::refused_buses(&nets, &options);
    let finding = |(k, port): (usize, Path)| {
        let wire = e.schematic.wires.get(k)?;
        let message = format!(
            "no bus can be drawn to `{port}`: it is no interface port with its members side by side on the symbol"
        );
        let found = Diagnostic::error(zap_lang::facts::codes::SCH_INVALID, wire.span, message);
        Some(found.with_hint("state a wire for each member instead"))
    };
    refused.into_iter().filter_map(finding).collect()
}
