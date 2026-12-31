//! The WebAssembly modules of a build: what runs them, whose word is enough for that, and what a build is worth that
//! ran one on the word of a single person (docs/19 @wasmtrust).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{Code, Diagnostic, FileId, Span};
use zap_base::files::LOCK_PARTS;
use zap_base::world::{ContentHash, World};
use zap_lang::code::CodeHost;
use zap_lang::project::Manifest;
use zap_lang::query::design::Design;
use zap_lang::query::external::Trust;

use zap_lang::incr::KeyedProgram;
pub use zap_lang::query::external::{Named, Standing};
use zap_solvers::supply::{Lock, STALE};

#[cfg(test)]
mod tests;

/// The build ran a module that only this person trusts (warning): nobody else gets the same result, so it is a preview
/// and nothing is exported from it.
pub const PERSONAL: Code = Code("wasm.personal");

/// What a front end brings for WebAssembly modules. Without a host a module that should run is an error.
#[derive(Clone, Debug, Default)]
pub struct Runtime {
    pub host: Option<Arc<dyn CodeHost>>,
    /// Accepted on the command line (`--trust`), as if `[trust]` had them.
    pub accepted: BTreeSet<ContentHash>,
    /// Accepted by this person for a preview (`trust.toml` in the project's state).
    pub personal: BTreeSet<ContentHash>,
}

impl Runtime {
    /// Which modules may run in the project of `manifest`.
    pub fn trust(&self, manifest: &Manifest) -> Trust {
        let project = manifest.trust.values().chain(&self.accepted).copied();
        Trust {
            project: project.collect(),
            personal: self.personal.clone(),
        }
    }
}

/// A module as a person who decides about it reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub named: Named,
    /// The declarations bound to it, up to their `from`: all that it may compute.
    pub declares: Vec<String>,
    /// `[trust]` has another checksum for its path: the file is another one than the project accepted.
    pub changed: bool,
}

impl Module {
    pub(crate) fn new(named: Named, program: &KeyedProgram, manifest: &Manifest) -> Module {
        let program = &program.checked.program;
        let declares = named.defs.iter().map(|def| {
            let file = program.file(program.def(*def).file);
            let span = program.stmt(*def).span;
            let text = file
                .text
                .get(span.start as usize..span.end as usize)
                .unwrap_or_default();
            let code = text.lines().filter(|line| !line.trim_start().starts_with("//"));
            let code = code.map(|line| line.split(" //").next().unwrap_or(line));
            let words = code.flat_map(str::split_whitespace).take_while(|w| *w != "from");
            let words: Vec<&str> = words.collect();
            words.join(" ").replace("( ", "(").replace(", )", ")")
        });
        let known = manifest.trust.get(&named.path);
        Module {
            declares: declares.collect(),
            changed: known.is_some_and(|known| named.hash != Some(*known)),
            named,
        }
    }
}

/// What `zap.lock` records: the modules that are there and as declared.
pub(crate) fn to_lock(modules: &[Module]) -> BTreeMap<String, String> {
    let there = modules.iter().filter(|m| m.named.standing != Standing::Missing);
    there
        .filter_map(|m| Some((m.named.path.clone(), m.named.hash?.to_string())))
        .collect()
}

/// `lock.stale` for every module that is not the one in the project's `zap.lock`. A lock that cannot be read is
/// [`crate::target::lock_findings`]' to report.
pub(crate) fn lock_findings(world: &dyn World, modules: &[Module]) -> Vec<Diagnostic> {
    let lock = crate::target::read(world, LOCK_PARTS)
        .and_then(|(_, text)| text.ok())
        .and_then(|text| Lock::from_toml(&text).ok());
    let Some(lock) = lock else {
        return Vec::new();
    };
    let now = to_lock(modules);
    let paths: BTreeSet<&String> = lock.modules.keys().chain(now.keys()).collect();
    let stale = |path: &String| {
        let message = match (lock.modules.get(path), now.get(path)) {
            (locked, found) if locked == found => return None,
            (None, _) => format!("the module `{path}` is not in zap.lock"),
            (Some(_), None) => format!("zap.lock has the module `{path}`, which the design no longer names"),
            (Some(_), Some(_)) => {
                format!("the module `{path}` is another one than zap.lock was written with")
            }
        };
        let finding = Diagnostic::warning(STALE, Span::DETACHED, message);
        Some(finding.with_hint("run `zap lock` to record it"))
    };
    paths.into_iter().filter_map(stale).collect()
}

/// The checksums in the `[trust]` table of `text`: that of a manifest, or of a person's own `trust.toml`.
pub fn accepted(text: &str) -> BTreeSet<ContentHash> {
    let (manifest, _) = Manifest::parse(FileId(0), text);
    manifest.trust.into_values().collect()
}

/// `text`, a manifest or the start of one, with `modules` (path and checksum) in its `[trust]`. `None` when it is no
/// TOML or its `trust` is no table.
pub fn trusting(text: &str, modules: &BTreeMap<String, ContentHash>) -> Option<String> {
    let mut document: toml_edit::DocumentMut = text.parse().ok()?;
    let table = document
        .entry("trust")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()?;
    for (path, hash) in modules {
        table.insert(path, toml_edit::value(hash.to_string()));
    }
    Some(document.to_string())
}

/// The files of the modules that `design` was made with on personal trust alone.
pub(crate) fn on_personal_trust(design: &Design, trust: &Trust) -> Vec<String> {
    let Some(root) = design.instances.first() else {
        return Vec::new();
    };
    let reads = root.fragment.reads.iter();
    reads
        .filter(|(_, hash)| hash.is_some_and(|h| trust.personal.contains(&h) && !trust.project.contains(&h)))
        .map(|(path, _)| path.to_string())
        .collect()
}

pub(crate) fn personal_warning(paths: &[String]) -> Diagnostic {
    let message = format!(
        "only you trust `{}`: this is a preview that nobody else can build",
        paths.join("`, `")
    );
    Diagnostic::warning(PERSONAL, Span::DETACHED, message).with_hint(
        "accept the module for the project, in `[trust]` of `zap.toml`, to build or export the design",
    )
}
