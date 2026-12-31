//! The models of the STEP files a design names. Reading one takes a CAD kernel and seconds, so a build asks for them only
//! when something shows or exports bodies ([`crate::Build::with_models`]).

use std::fmt::Debug;
use std::sync::Arc;

use zap_base::diag::{Code, Diagnostic};
use zap_base::world::ContentHash;
use zap_geom::board::Footprints;
use zap_geom::cad::{CadError, Model};
use zap_geom::mech::Models;

use crate::Build;

/// An imported file with the key it is cached by, or why there is none.
pub type ImportedModel = Result<(ContentHash, Arc<Model>), Arc<CadError>>;

/// Who imports STEP files. Equal contents give equal answers for as long as the source lives.
pub trait ModelSource: Debug + Send + Sync {
    /// Imports `step`, whose hash is `content`; slow the first time.
    fn import(&self, content: ContentHash, step: &[u8]) -> ImportedModel;

    /// The answer of [`ModelSource::import`] if it is there already.
    fn ready(&self, content: ContentHash) -> Option<ImportedModel>;
}

/// The footprints of a design with the imported bodies, and what could not be imported.
#[derive(Clone, Debug, Default)]
pub struct Dressed {
    pub footprints: Footprints,
    /// The imported files.
    pub models: Models,
    pub found: Vec<Diagnostic>,
}

/// Nobody can import files here.
const NO_SOURCE: Code = Code("cad.no_source");

impl Build {
    /// Whether [`Build::with_models`] has nothing to wait for.
    pub fn has_models(&self) -> bool {
        let Some(source) = &self.options().models else {
            return true;
        };
        self.model_files()
            .keys()
            .all(|f| source.ready(f.content).is_some())
    }

    /// The footprints a view can show without waiting: those of [`Build::with_models`] once every file is imported,
    /// before that those of [`Build::setup`], with generated bodies.
    pub fn ready_footprints(&self) -> &Footprints {
        if self.model_files().is_empty() || !self.has_models() {
            &self.setup().footprints
        } else {
            &self.with_models().footprints
        }
    }

    /// Says once, at the first body from a file, that nobody here can import them and so what is wrong with them
    /// (`cad.*`) is not found.
    pub fn models_unchecked(&self) -> Option<Diagnostic> {
        if self.options().models.is_some() {
            return None;
        }
        let files = self.model_files();
        let (instance, span) = files.values().min_by_key(|(_, span)| *span)?;
        let message = format!(
            "the STEP files of this design ({}) are not checked here, where there is no CAD kernel",
            files.len()
        );
        let hint = "the editor and `zap export --step` import them";
        Some(
            Diagnostic::hint(NO_SOURCE, *span, message)
                .with_hint(hint)
                .with_path(instance.to_string()),
        )
    }
    /// What is wrong with the imported files, as far as they were tried.
    pub fn model_findings(&self) -> &[Diagnostic] {
        if self.model_files().is_empty() || !self.has_models() {
            &[]
        } else {
            &self.with_models().found
        }
    }

    /// The footprints for a view or a file with bodies: those of [`Build::setup`] with the models of the design's STEP
    /// files. Imports what is not there yet. A file that cannot be imported is a warning at the first body that shows
    /// it; its part keeps the generated body.
    pub fn with_models(&self) -> &Dressed {
        self.dressed.get_or_init(|| {
            let mut models = Models::new();
            let mut found = Vec::new();
            for (file, (instance, span)) in self.model_files() {
                let failed = |code: Code, why: String| {
                    let message = format!("the 3D model `{}` is not shown: {why}", file.path.path);
                    Diagnostic::warning(code, span, message).with_path(instance.to_string())
                };
                let Some(source) = &self.options().models else {
                    found.push(failed(NO_SOURCE, "no CAD kernel is set up here".to_owned()));
                    continue;
                };
                let world = self.world();
                let id = world.resolve(&file.path.root, &file.path.path);
                match id.and_then(|id| world.bytes(id)) {
                    Ok(bytes) => match source.import(file.content, bytes.as_slice()) {
                        Ok(model) => drop(models.insert(file.clone(), model)),
                        Err(e) => found.push(failed(Code(e.code()), format!("{e} {}", e.detail()))),
                    },
                    Err(e) => found.push(failed(Code(e.code()), e.to_string())),
                }
            }
            Dressed {
                footprints: self.footprints(&models),
                models,
                found,
            }
        })
    }
}
