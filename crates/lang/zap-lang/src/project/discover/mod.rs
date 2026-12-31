//! Where a project is and what belongs to it, as rules over names; the adapters walk the disk with them so
//! that `zap`, the language server and later front ends agree (`docs/11-architecture.typ`, "A project on
//! disk").

use zap_base::world::MANIFEST;

use crate::project::manifest::Manifest;

#[cfg(test)]
mod tests;

pub use zap_base::files::{OUTPUT_DIR, SKIPPED_DIRS, is_generated, skips_dir};

/// Whether a walk over a project goes into its directory `name`; `has_manifest` tells whether that directory
/// has a `zap.toml`, which makes it a project of its own.
pub fn enters_dir(name: &str, has_manifest: impl FnOnce() -> bool) -> bool {
    !skips_dir(name) && !has_manifest()
}

/// Whether a file `name` is a Zap source.
pub fn is_source(name: &str) -> bool {
    name.ends_with(".zap") && !name.starts_with('.')
}

/// Whether the file at `relative` (to the project directory, `/` separators) is a project file a session
/// edits: the sources and the manifest.
pub fn is_project_file(relative: &str) -> bool {
    relative == MANIFEST || relative.rsplit('/').next().is_some_and(is_source)
}

/// The directory of a project's fixed footprints: `package: Fixed("<name>")` names `<name>.kicad_mod` in it.
pub const FOOTPRINT_DIR: &str = "footprints";

/// Whether the file at `relative` is project data the board and the design checks read but no session edits: the
/// lock (`zap.lock`, the directory with `parts.toml` and `<solver>/<subject>.toml`), the supply snapshots
/// (`supply/*.json`, those of a layer in `supply/<layer>/`), the fixed footprints (`footprints/*.kicad_mod`) and what
/// people confirmed of a datasheet (`datasheets/<module>/<Component>.toml`), and the series of parts (`series/*.toml`).
/// Every file a build reads has to be here or a project file: a snapshot of the project holds no others.
pub fn is_project_data(relative: &str) -> bool {
    match relative.split_once('/') {
        None => relative == LOCK,
        Some((LOCK, name)) => name.matches('/').count() <= 1 && name.ends_with(".toml"),
        Some(("supply", name)) => name.matches('/').count() <= 2 && name.ends_with(".json"),
        Some((FOOTPRINT_DIR, name)) => !name.contains('/') && name.ends_with(".kicad_mod"),
        Some(("datasheets", name)) => name.ends_with(".toml"),
        Some(("series", name)) => !name.contains('/') && name.ends_with(".toml"),
        Some(_) => false,
    }
}

/// Whether the file at `relative` is a WebAssembly module, which a declaration may name (`extern .. from wasm(..)`).
/// It is part of a project's world like project data, but no text.
pub fn is_module(relative: &str) -> bool {
    relative
        .rsplit('/')
        .next()
        .is_some_and(|name| name.ends_with(".wasm") && !name.starts_with('.'))
}

/// Whether the file at `relative` is a drawing, a picture or a model, which a design may name (`import_shape(..)`,
/// `import_raster(..)`, `step(..)`). Like a module it is part of a project's world, but no text for a session to edit.
pub fn is_shape(relative: &str) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    let ending = name
        .rsplit_once('.')
        .map(|(_, ending)| ending.to_ascii_lowercase());
    let known = ["dxf", "svg", "idx", "png", "jpg", "jpeg", "step", "stp"];
    !name.starts_with('.') && ending.is_some_and(|ending| known.contains(&ending.as_str()))
}

/// Whether a walk over the project loads the file at `relative` into a project's world: a project file or
/// project data.
pub fn is_loaded(relative: &str) -> bool {
    is_project_file(relative) || is_project_data(relative)
}

/// Whether a listing of the project's documents goes into its directory `name`: also into the output of
/// `zap export`, which people look at, but not into what tools keep for themselves.
pub fn lists_dir(name: &str, has_manifest: impl FnOnce() -> bool) -> bool {
    (name == OUTPUT_DIR || !skips_dir(name)) && !has_manifest()
}

/// Whether the file at `relative` is a document: a file of the project that is no source, listed for people
/// and read when someone opens it.
pub fn is_document(relative: &str) -> bool {
    let mut parts = relative.split('/').rev();
    let visible = parts
        .next()
        .is_some_and(|name| !name.is_empty() && !name.starts_with('.'));
    visible
        && parts.all(|dir| dir == OUTPUT_DIR || !skips_dir(dir))
        && (is_generated(relative) || !is_project_file(relative))
}

pub use zap_base::files::LOCK;

/// The root file of a project, relative to its directory: the file the user named (`file`, relative to
/// the project directory), else the manifest's `[package] main`.
pub fn root_file(manifest: &Manifest, file: Option<&str>) -> String {
    file.unwrap_or(manifest.main()).to_owned()
}

/// Where the standard library comes from, first match wins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StdSource {
    /// `[std] path`: a directory relative to the project directory.
    Manifest(String),
    /// A directory the environment names (`ZAP_STD` for the command line).
    Environment(String),
    /// The files compiled in ([`crate::project::stdlib::EMBEDDED`]).
    Embedded,
}

impl StdSource {
    pub fn choose(manifest: &Manifest, environment: Option<&str>) -> StdSource {
        if let Some(path) = &manifest.std_path {
            return StdSource::Manifest(path.clone());
        }
        match environment {
            Some(dir) if !dir.is_empty() => StdSource::Environment(dir.to_owned()),
            _ => StdSource::Embedded,
        }
    }
}

/// The std files of a directory listing ((file name, text)): the Zap sources, in name order.
pub fn std_files(listing: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = listing.into_iter().filter(|(name, _)| is_source(name)).collect();
    files.sort();
    files
}
