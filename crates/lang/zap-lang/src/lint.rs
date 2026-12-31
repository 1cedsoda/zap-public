//! Lints on Zap source in the spirit of Clippy: what is legal but suspicious, in named groups that a
//! project can allow, warn or deny, with fixes where the fix is unambiguous.
//!
//! [`lint`] reads a checked program ([`Linted`]) and returns findings as
//! [`zap_base::diag::Diagnostic`]s with code `lint.<name>` (`style.non_ascii` for [`registry::NON_ASCII`], whose code
//! is older than the framework). Each lint is described by a [`Lint`] in [`registry::ALL`]; which run and how
//! loud is a [`LintConfig`], which [`crate::project::Manifest`] reads from `zap.toml`. Lints are about the source;
//! findings about the elaborated design stay in the checks.

mod config;
pub mod registry;

pub use config::{CONFIG, LintConfig, Scope, parse_spelling};
pub use registry::{Group, Level, Lint};

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::unused::Names;
use crate::{Checked, FileIx};
use zap_base::diag::{Applied, Diagnostic, FileId};
use zap_base::world::{Root, RootedPath};
use zap_syntax::spelling::Spelling;

/// A checked program for the lints.
#[derive(Clone, Copy)]
pub struct Linted<'a> {
    pub checked: &'a Checked,
    /// [`crate::unused::names`], or what a front end kept of it.
    pub names: &'a dyn Fn(FileIx) -> Arc<Names>,
}

impl std::fmt::Debug for Linted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Linted").finish_non_exhaustive()
    }
}

/// The lints of a program: the spelling the project asks for, imports and `let`s that nothing reads. A
/// file with an error has none of the latter, since what the error hides looks unused.
pub fn lint(linted: Linted<'_>, root: FileId, config: &LintConfig) -> Vec<Diagnostic> {
    let program = &linted.checked.program;
    let selected: Vec<FileIx> = program
        .file_ixs()
        .filter(|ix| {
            let file = program.file(*ix);
            match &config.scope {
                Scope::Root => file.id == root,
                Scope::Project { exclude } => is_project_path(&file.path, exclude),
            }
        })
        .collect();
    let mut out: Vec<Diagnostic> = Vec::new();
    if let (Some(severity), Spelling::Ascii) =
        (config.level(&registry::NON_ASCII).severity(), config.spelling)
    {
        let files = selected.iter().map(|ix| program.file(*ix));
        out.extend(
            files
                .flat_map(|f| zap_syntax::non_ascii(f.id, &zap_syntax::parse(f.id, &f.text).syntax()))
                .map(|d| Diagnostic { severity, ..d }),
        );
    }
    let imports = config.level(&registry::UNUSED_IMPORT).severity();
    let lets = config.level(&registry::UNUSED_LET).severity();
    if imports.is_some() || lets.is_some() {
        let errors = linted.checked.diagnostics.iter().filter(|d| d.is_error());
        let wrong: BTreeSet<FileId> = errors.map(|d| d.span.file).collect();
        let owner = |ix: FileIx| program.file(ix).facet.map_or(ix, |(_, owner)| owner);
        let is_wrong = |ix: FileIx| wrong.contains(&program.file(ix).id);
        for ix in selected {
            let owner = owner(ix);
            if is_wrong(owner) || program.facet_files(owner).any(|(_, facet)| is_wrong(facet)) {
                continue;
            }
            let names = (linted.names)(ix);
            let with = |d: &Diagnostic, severity| Diagnostic {
                severity,
                ..d.clone()
            };
            if let Some(severity) = imports {
                out.extend(names.imports.iter().map(|d| with(d, severity)));
            }
            let Some(severity) = lets.filter(|_| !names.lets.is_empty()) else {
                continue;
            };
            // `u1.gain` reads a `let` of another file.
            let others = program.file_ixs().filter(|f| *f != ix && !program.is_std(*f));
            let others: Vec<Arc<Names>> = others.map(linted.names).collect();
            let named = |name: &String| others.iter().any(|o| o.words.contains(name));
            let unused = names.lets.iter().filter(|(name, _)| !named(name));
            out.extend(unused.map(|(_, d)| with(d, severity)));
        }
    }
    zap_base::diag::normalize(&mut out);
    out
}

fn is_project_path(path: &RootedPath, exclude: &[String]) -> bool {
    let first = path.path.components().next().unwrap_or("");
    path.root == Root::Project && !exclude.iter().any(|dir| dir == first)
}
/// Applies the fixes of `findings` to `text`, the content of `file`: the shared atomic applier
/// ([`zap_base::diag::apply_findings`]) restricted to one file. A fix is applied whole or not at all; a finding
/// with several fixes, or a fix that touches another file, overlaps an applied fix or does not fit the text
/// is skipped and listed in [`zap_base::diag::Applied::skipped`]. Callers that write several files (`zap lint
/// --fix`) call [`zap_base::diag::apply_findings`] with all project files directly.
pub fn apply_fixes(text: &str, file: FileId, findings: &[Diagnostic]) -> Applied {
    zap_base::diag::apply_findings(findings, &|f| (f == file).then_some(text))
}

/// [`apply_fixes`] reduced to the resulting text (unchanged when nothing applied).
pub fn fixed_text(text: &str, file: FileId, findings: &[Diagnostic]) -> String {
    let mut applied = apply_fixes(text, file, findings);
    applied.files.remove(&file).unwrap_or_else(|| text.to_owned())
}
