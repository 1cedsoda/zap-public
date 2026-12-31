//! The one pipeline every front end runs over an elaborated program: read the manifest, lint with its levels and
//! spelling policy, and order everything by path.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::facts::Judged;
use crate::facts::codes::WAIVE_UNUSED;
use crate::lint::registry::ALLOW_UNUSED;
use crate::lint::{Level, Linted, Scope};
use crate::outcome::{Elaborated, Waiver};
use crate::project::ProjectLinks;
use zap_base::diag::{Diagnostic, FileId, Report, Severity, SourceLookup, Span};
use zap_base::world::{Source, World};
use zap_geom::board::Placements;

use crate::project::manifest::{CodeLevel, Manifest};

#[cfg(test)]
mod tests;

/// Which files the lints report on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LintScope {
    /// Every project file except the standard library (`zap check`, `zap lint`).
    #[default]
    Project,
    /// The root file only (an editor analyzing one open file).
    Root,
}

#[derive(Clone, Debug, Default)]
pub struct AnalyzeOptions {
    /// The projects around the project.
    pub links: ProjectLinks,
    pub lint_scope: LintScope,
}

/// A program read, checked, elaborated and linted.
#[derive(Clone, Debug)]
pub struct Analysis {
    pub root: FileId,
    pub manifest: Manifest,
    /// The manifest's problems.
    pub manifest_problems: Vec<Diagnostic>,
    /// The checker's and elaboration's diagnostics.
    pub program_diagnostics: Vec<Diagnostic>,
    /// The lint findings.
    pub findings: Vec<Diagnostic>,
    /// The findings of the design checks ([`Analysis::judged`]) the waivers left.
    pub design_findings: Vec<Diagnostic>,
    /// The design, when the program has a module that can be the root.
    pub elaborated: Arc<Elaborated>,
    /// All of the above, deduplicated, in path order (`zap_base::diag::normalize_by_path`).
    pub diagnostics: Vec<Diagnostic>,
    /// `diagnostics` resolved: the form CLI JSON, LSP and MCP emit.
    pub reports: Vec<Report>,
    /// Names and texts of the manifest and every file a diagnostic points into.
    pub sources: Sources,
}

impl Analysis {
    /// The text of a file of the analysis.
    pub fn text(&self, file: FileId) -> Option<&str> {
        self.sources.text(file)
    }

    /// Whether any diagnostic is an error.
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }

    /// The diagnostics of `zap lint`: the manifest's problems, the program's errors (without which the
    /// findings may mean little) and the findings, in path order.
    pub fn lint_diagnostics(&self) -> Vec<Diagnostic> {
        let mut out = self.manifest_problems.clone();
        out.extend(
            self.program_diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .cloned(),
        );
        out.extend(self.findings.iter().cloned());
        zap_base::diag::normalize_by_path(&mut out, &self.sources);
        out
    }

    /// `diagnostics` with `more` (a view's own diagnostics), in path order; the files of `more` are looked
    /// up in `world`.
    pub fn with(&mut self, world: &dyn World, more: Vec<Diagnostic>) {
        self.sources.add(world, &more);
        self.diagnostics.extend(more);
        zap_base::diag::normalize_by_path(&mut self.diagnostics, &self.sources);
        self.reports = zap_base::diag::report_all(&self.diagnostics, &self.sources);
    }

    /// The analysis with the findings of a check of the design: those a waiver of the design covers are left out,
    /// and a waiver that covers one is no `waive.unused`. Levels from `[lints]` are the check's own business.
    pub fn judged(&self, world: &dyn World, mut found: Vec<Diagnostic>, placements: &Placements) -> Analysis {
        let used = waive(&self.elaborated.waivers, &mut found, placements);
        once(&mut found);
        let unused = |d: &Diagnostic| d.code == WAIVE_UNUSED && used.contains(&d.span);
        let mut next = self.clone();
        next.program_diagnostics.retain(|d| !unused(d));
        next.diagnostics.retain(|d| !unused(d));
        next.design_findings.extend(found.iter().cloned());
        next.with(world, found);
        next
    }
}

/// Where the findings of the rules over the whole design are.
#[derive(Clone, Copy, Debug)]
pub enum DesignRules<'j> {
    /// Here, or there is no design to judge.
    Judged(Option<&'j Judged>),
    /// They come later, from [`judged_levels`].
    Pending,
}

/// Applies the manifest of `world`, its levels and the lints to a program elaborated elsewhere: `elaborated` and `program`
/// must come from the files of `world` with the same file ids and `options.links`.
pub fn analyze_with(
    world: &dyn World,
    root: FileId,
    elaborated: Arc<Elaborated>,
    program: Linted<'_>,
    rules: DesignRules<'_>,
    options: &AnalyzeOptions,
) -> Analysis {
    let (manifest, mut manifest_problems) = Manifest::of(world);
    manifest_problems.extend(options.links.diagnostics(world, &manifest));
    let mut program_diagnostics: Vec<Diagnostic> = elaborated.diagnostics.iter().cloned().collect();
    if let DesignRules::Judged(Some(judged)) = rules {
        let unused = |d: &Diagnostic| d.code == WAIVE_UNUSED && judged.used.contains(&d.span);
        program_diagnostics.retain(|d| !unused(d));
        program_diagnostics.extend(judged.found.iter().cloned());
    }
    let mut levels = manifest.codes.clone();
    if matches!(rules, DesignRules::Pending) {
        levels.retain(|code, _| !is_rule(code));
    }
    apply_levels(&levels, &mut program_diagnostics, &mut manifest_problems);
    let scope = match options.lint_scope {
        LintScope::Root => Scope::Root,
        LintScope::Project => Scope::project(),
    };
    let config = manifest.lints.clone().with_scope(scope);
    let findings = crate::lint::lint(program, root, &config);

    let mut sources = Sources::new();
    if let Some(id) = world.manifest() {
        sources.add_file(world, id);
    }
    let mut diagnostics = manifest_problems.clone();
    diagnostics.extend(program_diagnostics.iter().cloned());
    diagnostics.extend(findings.iter().cloned());
    sources.add(world, &diagnostics);
    zap_base::diag::normalize_by_path(&mut diagnostics, &sources);
    let reports = zap_base::diag::report_all(&diagnostics, &sources);
    Analysis {
        root,
        manifest,
        manifest_problems,
        program_diagnostics,
        findings,
        design_findings: Vec::new(),
        elaborated,
        diagnostics,
        reports,
        sources,
    }
}

/// Drops the findings of `findings` a live waiver of the design covers ([`Waiver::covers`]), with the parts where
/// `placements` has them; returns the spans of the waivers that suppressed something
/// (their `waive.unused` no longer holds). [`Analysis::judged`] applies it to the design checks' findings; a front
/// end that runs a check later (the editor's board job) applies it the same way.
pub fn waive(waivers: &[Waiver], findings: &mut Vec<Diagnostic>, placements: &Placements) -> Vec<Span> {
    let mut used = Vec::new();
    findings.retain(|d| match waivers.iter().find(|w| w.covers(d, placements)) {
        Some(w) => {
            used.push(w.span);
            false
        }
        None => true,
    });
    used
}

/// Findings of one code at one statement as one, the first, which names the others (spec section 17). Those without
/// a statement stay apart.
pub fn once(findings: &mut Vec<Diagnostic>) {
    let mut kept: Vec<Diagnostic> = Vec::new();
    for d in findings.drain(..) {
        let same = |k: &&mut Diagnostic| k.code == d.code && k.span == d.span && !d.span.is_detached();
        let Some(first) = kept.iter_mut().find(same) else {
            kept.push(d);
            continue;
        };
        if first.message != d.message {
            first.hints.push(format!("also here: {}", d.message));
        }
        for label in d.labels {
            if !first.labels.contains(&label) {
                first.labels.push(label);
            }
        }
    }
    *findings = kept;
}
/// Whether `[lints]` sets the level of a rule over the whole design with this code.
fn is_rule(code: &str) -> bool {
    code.starts_with("erc.")
}

/// What `judged` has to say beside an analysis with [`DesignRules::Pending`]: its findings with the levels of
/// `[lints]`, and the settings that allow what there is not.
pub fn judged_levels(manifest: &Manifest, judged: &Judged) -> Vec<Diagnostic> {
    let mut levels = manifest.codes.clone();
    levels.retain(|code, _| is_rule(code));
    let (mut found, mut problems) = (judged.found.clone(), Vec::new());
    apply_levels(&levels, &mut found, &mut problems);
    found.extend(problems);
    found
}

/// Applies `[lints]` code levels (`Manifest::codes`, or `Manifest::drc` for design rule findings) to `diagnostics` after
/// the waivers of the design, as [`analyze_with`] does: `allow` drops, `deny` makes errors, an `allow` that dropped nothing is
/// `allow.unused` in `problems`.
pub fn apply_levels(
    levels: &BTreeMap<String, CodeLevel>,
    diagnostics: &mut Vec<Diagnostic>,
    problems: &mut Vec<Diagnostic>,
) {
    for (code, setting) in levels {
        match setting.level {
            Level::Allow => {
                let before = diagnostics.len();
                diagnostics.retain(|d| d.code.as_str() != code);
                if diagnostics.len() == before {
                    problems.push(
                        Diagnostic::warning(
                            ALLOW_UNUSED,
                            setting.span,
                            format!("`[lints]` allows `{code}`, but the design reports none"),
                        )
                        .with_hint("remove the setting, or check the code"),
                    );
                }
            }
            Level::Deny => {
                for d in diagnostics.iter_mut().filter(|d| d.code.as_str() == code) {
                    d.severity = Severity::Error;
                }
            }
            Level::Warn => {}
        }
    }
}

/// Names (project paths such as `src/main.zap`, `std/units.zap`) and texts of files, for rendering and
/// resolving diagnostics.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    files: BTreeMap<FileId, (String, Source)>,
}

impl Sources {
    pub fn new() -> Sources {
        Sources::default()
    }

    /// Adds a file by name and text (a file outside any world, such as one `zap fmt` reads).
    pub fn insert(&mut self, file: FileId, name: impl Into<String>, text: impl Into<std::sync::Arc<str>>) {
        self.files.insert(file, (name.into(), Source::new(file, text)));
    }

    /// The files of `world` that `diagnostics` point into (primary spans, labels, trace, fix edits).
    pub fn collect(world: &dyn World, diagnostics: &[Diagnostic]) -> Sources {
        let mut sources = Sources::new();
        sources.add(world, diagnostics);
        sources
    }

    /// Adds the files of `world` that `diagnostics` point into.
    pub fn add(&mut self, world: &dyn World, diagnostics: &[Diagnostic]) {
        for diagnostic in diagnostics {
            for span in spans(diagnostic) {
                if !span.is_detached() {
                    self.add_file(world, span.file);
                }
            }
        }
    }

    /// Adds one file of `world`; files without a path or text are left out.
    pub fn add_file(&mut self, world: &dyn World, file: FileId) {
        if self.files.contains_key(&file) {
            return;
        }
        if let (Some(path), Ok(source)) = (world.path(file), world.source(file)) {
            self.files.insert(file, (path.to_string(), source));
        }
    }

    pub fn source(&self, file: FileId) -> Option<&Source> {
        self.files.get(&file).map(|(_, source)| source)
    }
}

impl SourceLookup for Sources {
    fn name(&self, file: FileId) -> Option<&str> {
        self.files.get(&file).map(|(name, _)| name.as_str())
    }

    fn text(&self, file: FileId) -> Option<&str> {
        self.files.get(&file).map(|(_, source)| source.text())
    }
}

fn spans(diagnostic: &Diagnostic) -> impl Iterator<Item = Span> + '_ {
    std::iter::once(diagnostic.span)
        .chain(diagnostic.labels.iter().map(|l| l.span))
        .chain(diagnostic.trace.iter().map(|l| l.span))
        .chain(
            diagnostic
                .fixes
                .iter()
                .flat_map(|f| f.edits.iter().map(|e| e.span)),
        )
}
