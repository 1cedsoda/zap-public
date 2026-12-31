//! The part families that parts are chosen from: those that ship with ZapDesigner, and after them those of the project, a
//! file each (`series/<name>.toml`, `zap_solvers::parts::series`). A new series needs no release.

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::world::Root;
use zap_solvers::parts::{Catalog, Family};

use crate::build::Build;

/// The directory of a project's series.
const SERIES_DIR: &str = "series/";

/// A file of `series/` is no series (error, at the file).
pub const PARTS_SERIES: Code = Code("parts.series");

/// The families, and what is wrong with the files of the project.
#[derive(Debug)]
pub(crate) struct Stocked {
    catalog: Catalog,
    findings: Vec<Diagnostic>,
}

impl Build {
    fn stocked(&self) -> &Stocked {
        let written = self.as_written();
        written.stocked.get_or_init(|| written.stock())
    }

    fn stock(&self) -> Stocked {
        let world = self.files();
        let mut catalog = Catalog::standard();
        let mut findings = Vec::new();
        let mut files: Vec<_> = world
            .files()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| Some((world.path(id)?, id)))
            .filter(|(at, _)| at.root == Root::Project)
            .map(|(at, id)| (at.path.as_str().to_owned(), id))
            .filter(|(path, _)| path.starts_with(SERIES_DIR) && path.ends_with(".toml"))
            .collect();
        files.sort();
        for (path, id) in files {
            let read = world.source(id).map_err(|e| e.to_string());
            let read = read.and_then(|text| Family::read(text.text()).map_err(|e| e.told()));
            match read {
                // One of a name that ships takes the place of that one, for it is the newer.
                Ok(family) => catalog.put(family),
                Err(why) => findings.push(
                    Diagnostic::error(
                        PARTS_SERIES,
                        Span::new(id, 0, 0),
                        format!("`{path}` is no series of parts: {why}"),
                    )
                    .with_hint("the manual shows a whole file under \"From requirement to reel\""),
                ),
            }
        }
        Stocked { catalog, findings }
    }

    /// The families that parts of this project are chosen from.
    pub fn catalog(&self) -> &Catalog {
        &self.stocked().catalog
    }

    /// `parts.series`.
    pub(crate) fn series_findings(&self) -> Vec<Diagnostic> {
        self.stocked().findings.clone()
    }
}
