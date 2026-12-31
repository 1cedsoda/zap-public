//! The package `@zap/doc` and its templates, embedded from `typst/zap-doc`.

/// What a document imports.
pub const PACKAGE: &str = "@zap/doc:0.1.0";

macro_rules! files {
    ($($path:literal),+ $(,)?) => {
        &[$(($path, include_str!(concat!("../../../../typst/zap-doc/", $path)))),+]
    };
}

const FILES: &[(&str, &str)] = files!["typst.toml", "lib.typ", "data.typ", "sheets.typ", "words.typ"];

/// The files of [`PACKAGE`], for the `typst` program: they belong below `zap/doc/0.1.0` of its package path.
pub fn package_files() -> &'static [(&'static str, &'static str)] {
    FILES
}

/// A document to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template {
    /// `review`; on the command line also `zap-doc:review`.
    pub name: &'static str,
    /// For people.
    pub about: &'static str,
    text: &'static str,
}

macro_rules! template {
    ($name:literal, $about:literal) => {
        Template {
            name: $name,
            about: $about,
            text: include_str!(concat!("../../../../typst/zap-doc/templates/", $name, ".typ")),
        }
    };
}

pub const TEMPLATES: &[Template] = &[
    template!(
        "review",
        "Design review: findings, schematics, board, parts and nets"
    ),
    template!(
        "schematic",
        "Schematic: framed sheets with title blocks and links between them"
    ),
    template!(
        "fab",
        "Fabrication drawing: outline with dimensions, holes, stackup, every layer"
    ),
    template!(
        "assembly",
        "Assembly drawing: where which part goes, and what is not fitted"
    ),
];

impl Template {
    pub fn find(name: &str) -> Option<&'static Template> {
        let name = name.strip_prefix("zap-doc:").unwrap_or(name);
        TEMPLATES.iter().find(|t| t.name == name)
    }

    /// The document for the context `context` of `project`.
    pub fn document(&self, project: &str, context: &str) -> String {
        let line = |text: &str| text.replace(['\n', '\r'], " ");
        let quoted = context.replace('\\', "\\\\").replace('"', "\\\"");
        self.text
            .replace("{{project}}", &line(project))
            .replace("{{context}}", &quoted)
    }
}
