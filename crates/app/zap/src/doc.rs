//! What documents show of a design (docs/19, "Typst integration"): one data set per context, the same whether `zap export
//! --typst` writes it to disk or Typst inside this program reads it as virtual files. Every file is made when somebody
//! asks for it and kept.

mod anchors;
pub mod data;
mod desk;
mod draw;
mod files;
pub mod picture;

pub use anchors::Anchors;
pub use data::{DataSet, Sets, UNNAMED};
pub use desk::Desk;
pub(crate) use draw::sources;
pub use draw::{Drawing, Mark};
pub use files::ProjectFiles;

/// Why a file of the data set could not be made.
#[inception::error]
pub enum DocError {
    #[code("doc.query")]
    #[description("A query of the data set has no answer.")]
    Query { code: String, message: String },
    #[code("doc.json")]
    #[description("A file of the data set could not be written as JSON.")]
    Json {
        #[caused_by]
        source: serde_json::Error,
    },
    #[code("doc.render")]
    #[description("Drawing the board in 3D failed (no graphics adapter, or the device was lost).")]
    Render {
        #[caused_by(inception)]
        source: zap_scene::render::RenderError,
    },
    #[code("doc.png")]
    #[description("The picture of the board could not be encoded as PNG.")]
    Png {
        #[caused_by]
        source: png::EncodingError,
    },
}
