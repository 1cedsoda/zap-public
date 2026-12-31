//! `zap drc`: the board as `zap view --board` and `zap export` lay it out ([`zap_build::Build::layout`]), checked
//! by the rules written in Zap ([`zap_build::Build::drc`]) against the fab target of the context or `--target`.
//! Without either it checks against `JlcpcbStandard2L`.
//!
//! The findings come out of the analysis ([`zap_build::Checks::Rules`]), as in `zap check`, the editor and
//! MCP: diagnostics by instance path that a `waive drc.<rule> at <path>` suppresses and `[lints]` levels
//! (`"drc.unrouted" = "deny"`).

use std::io::Write;

use zap_base::diag::{Diagnostic, Severity};
use zap_build::Checks;
use zap_geom::layers::FabProfile;
use zap_geom::layers::fab::{JLCPCB_STANDARD_2L, profile};

use crate::cli::Env;
use crate::cli::args::DrcArgs;
use crate::cli::commands::{open, report_beside, write_file};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{MessageFormat, write_all};

#[cfg(test)]
mod tests;

/// `zap drc`: the design rule findings with the program's diagnostics, a
/// summary by rule on standard output, optionally the board with the violations marked as SVG.
pub fn drc(args: &DrcArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    let chosen = match &args.target {
        Some(name) => match profile(name) {
            Some(p) => Some(p),
            None => {
                write_all(
                    err,
                    &format!(
                        "error: `{name}` is no fab target (known: {})\n",
                        zap_geom::layers::fab::names().join(", ")
                    ),
                )?;
                return Ok(2);
            }
        },
        None => None,
    };
    let run = open(project, env, args.common.context.as_deref(), args.common.code())?;
    let build = run.rebuilt(|options| {
        options.target = chosen;
        options.fallback_target = Some(&JLCPCB_STANDARD_2L);
    });
    let a = &**build.analysis(Checks::Rules);
    let Some(target) = build.target() else {
        report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
        return Ok(1);
    };
    let defaulted = chosen.is_none() && run.build.target().is_none();
    if !a.elaborated.elaborated || build.unmade().is_some() {
        report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
        return Ok(1);
    }
    let summary = summary(&a.design_findings, target, defaulted);
    if let Some(svg) = &args.svg {
        let e = &a.elaborated;
        let colors =
            zap_session::editor::views::net_colors(e, &zap_geom::schematic::DesignNets::new(&e.design));
        let mut view = zap_scene::board::build_scene_cached(
            &e.design,
            &build.layout().board,
            &build.setup().footprints,
            &colors,
            &mut zap_scene::board::SceneCache::default(),
        );
        crate::cli::view::mark_findings(&build, &mut view);
        let path = env.cwd.join(svg);
        let root = zap_model::Path::root();
        write_file(
            &path,
            &crate::cli::view::svg(&build, &view.scene, &view.sources, &root),
        )?;
        if args.common.message_format == MessageFormat::Human {
            write_all(err, &format!("wrote {}\n", path.display()))?;
        }
    }
    let failed = report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
    if args.common.message_format == MessageFormat::Human {
        write_all(out, &summary)?;
    }
    Ok(u8::from(failed))
}

/// `design rules of <target>: N errors, M warnings`, one line per rule with findings, and the target's
/// values that are not checked against the fab's table.
fn summary(findings: &[Diagnostic], target: &FabProfile, defaulted: bool) -> String {
    let mut by_code: std::collections::BTreeMap<&str, (usize, usize)> = std::collections::BTreeMap::new();
    for d in findings.iter().filter(|d| d.code.as_str().starts_with("drc.")) {
        let (error, warning) = match d.severity {
            Severity::Error => (1, 0),
            Severity::Warning => (0, 1),
            // Said above, and nothing to repair.
            Severity::Info | Severity::Hint => continue,
        };
        let entry = by_code.entry(d.code.as_str()).or_default();
        *entry = (entry.0 + error, entry.1 + warning);
    }
    let (errors, warnings) = by_code.values().fold((0, 0), |(e, w), (de, dw)| (e + de, w + dw));
    let mut text = format!(
        "design rules of {}{}: {errors} error{}, {warnings} warning{}\n",
        target.name,
        if defaulted {
            " (the project states no target)"
        } else {
            ""
        },
        if errors == 1 { "" } else { "s" },
        if warnings == 1 { "" } else { "s" },
    );
    for (code, (e, w)) in by_code {
        text.push_str(&format!("  {code:<24} {e:>4} errors {w:>4} warnings\n"));
    }
    let mut unverified = target.unverified();
    // They keep no board from being ordered, but are values of ours that people look for here.
    let ours = ["mask_expansion", "min_silk_gap"].into_iter();
    unverified.extend(ours.filter(|f| !target.is_checked(f)).map(str::to_owned));
    if !unverified.is_empty() {
        text.push_str(&format!("  unverified limits: {}\n", unverified.join(", ")));
    }
    text
}
