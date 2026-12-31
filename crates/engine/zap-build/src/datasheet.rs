//! Parts drafted from a datasheet (docs/21): an agent of the user reads the PDF and writes a component, every fact
//! with its page ([`facts`]); [`check`](mod@check) compares it with the pages; a person confirms each fact beside its page
//! ([`confirm`]). Until then the part counts as one whose limits nobody knows ([`Build::part_limits`]).

use std::collections::BTreeMap;

use zap_base::diag::{Code, Diagnostic, FileId, Span};
use zap_base::world::VPath;
use zap_lang::facts::release::Definition;
use zap_model::Path;

use crate::Build;

pub mod check;
pub mod confirm;
pub mod facts;
pub mod page;
#[cfg(test)]
mod tests;

use confirm::{Confirmations, record};
use facts::{Draft, SOURCE, drafts};

/// A fitted part whose component was drafted from a datasheet and has facts that no person confirmed (warning, in a release
/// an error), once for each component.
pub const DATASHEET_UNCONFIRMED: Code = Code("datasheet.unconfirmed");

/// The draft behind a part.
#[derive(Clone, Debug, PartialEq)]
pub struct Drafted {
    /// `None` where the statement of its source is not in the component itself: then nobody can confirm it.
    pub draft: Option<Draft>,
    /// The texts of the facts nobody confirmed.
    pub open: Vec<String>,
    /// The `provenance(..)`.
    pub span: Span,
}

impl Drafted {
    pub fn is_confirmed(&self) -> bool {
        self.draft.is_some() && self.open.is_empty()
    }
}

impl Build {
    /// The parts whose component was drafted from a datasheet, by instance.
    pub(crate) fn drafted(&self) -> &BTreeMap<Path, Drafted> {
        self.drafted.get_or_init(|| {
            let design = &self.elaborated().design;
            let mut read: BTreeMap<FileId, Vec<Draft>> = BTreeMap::new();
            let mut out = BTreeMap::new();
            for origin in self.production().into_iter().flat_map(|p| &p.origins) {
                if origin.source != SOURCE || origin.of != Definition::Part {
                    continue;
                }
                let Some(instance) = design.instance(&origin.subject) else {
                    continue;
                };
                let name = instance.type_name().rsplit("::").next().unwrap_or_default();
                let file = origin.span.file;
                let all = read.entry(file).or_insert_with(|| {
                    let source = self.world().source(file);
                    source.map_or_else(|_| Vec::new(), |s| drafts(file, s.text()))
                });
                let draft = all.iter().find(|d| d.component == name).cloned();
                let confirmed = self.confirmations(file, name);
                let open = draft.iter().flat_map(|d| confirmed.open(d));
                let drafted = Drafted {
                    open: open.map(|f| f.text.clone()).collect(),
                    draft,
                    span: origin.span,
                };
                out.insert(origin.subject.clone(), drafted);
            }
            out
        })
    }

    pub(crate) fn is_unconfirmed(&self, path: &Path) -> bool {
        self.drafted().get(path).is_some_and(|d| !d.is_confirmed())
    }

    /// What people confirmed of the component `name` in `file`; nothing where the record is missing or cannot be read.
    fn confirmations(&self, file: FileId, name: &str) -> Confirmations {
        let read = || {
            let world = self.world();
            let at = world.path(file)?;
            let record = VPath::new(&record(at.path.as_str(), name)).ok()?;
            let source = world.source(world.resolve(&at.root, &record).ok()?).ok()?;
            Confirmations::from_toml(source.text()).ok()
        };
        read().unwrap_or_default()
    }

    /// `datasheet.unconfirmed`, once for each component.
    pub(crate) fn unconfirmed(&self) -> Vec<Diagnostic> {
        let design = &self.elaborated().design;
        let is_release = self.production().is_some_and(|p| p.release);
        let mut of: BTreeMap<&str, (&Drafted, Vec<&Path>)> = BTreeMap::new();
        for (path, drafted) in self.drafted() {
            if let Some(instance) = design.instance(path)
                && design.is_fitted(path)
                && !drafted.is_confirmed()
            {
                let entry = of.entry(instance.type_name());
                entry.or_insert((drafted, Vec::new())).1.push(path);
            }
        }
        let finding = |(component, (drafted, paths)): (&str, (&Drafted, Vec<&Path>))| {
            let first = paths.first()?;
            let names: Vec<String> = paths.iter().map(|p| format!("`{p}`")).collect();
            let component = component.rsplit("::").next().unwrap_or(component);
            let (what, hint) = match &drafted.draft {
                Some(draft) => (
                    format!(
                        "{} of {} facts of `{component}` were read from its datasheet and confirmed by nobody",
                        drafted.open.len(),
                        draft.facts.len()
                    ),
                    format!(
                        "`zap datasheet view {component}` shows each beside its page, `zap datasheet confirm {component}` asks \
                         a person"
                    ),
                ),
                None => (
                    format!("`{component}` says that it was read from a datasheet, and not in its own body"),
                    "state `provenance(source: \"datasheet\", ..)` in the component".to_owned(),
                ),
            };
            let message = format!("{what}: {}", names.join(", "));
            let at = design.instance(first).map_or(Span::DETACHED, |i| i.span);
            let found = match is_release {
                true => Diagnostic::error(DATASHEET_UNCONFIRMED, at, message),
                false => Diagnostic::warning(DATASHEET_UNCONFIRMED, at, message),
            };
            Some(
                found
                    .with_path(first.to_string())
                    .with_label(drafted.span, "read from a datasheet")
                    .with_hint(hint),
            )
        };
        of.into_iter().filter_map(finding).collect()
    }
}
