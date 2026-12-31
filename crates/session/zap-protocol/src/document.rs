//! The Typst documents of a project as the editor server lays them out: the answers to [`crate::Query::Document`] and the
//! queries about its pages, and where a document made from a template goes ([`crate::Request::AddDocument`]).

use serde::{Deserialize, Serialize};
use zap_base::diag::Report;

use crate::drawing::FileData;

/// What a document can be made from. The texts are the server's.
pub const TEMPLATES: &[&str] = &["review", "schematic", "fab", "assembly"];

/// Where the document made from `template` for `context` goes; the unnamed context has no name in it.
pub fn path(template: &str, context: Option<&str>) -> String {
    let keep = |c: char| match c.is_alphanumeric() || matches!(c, '-' | '_') {
        true => c,
        false => '_',
    };
    match context {
        Some(context) => {
            let context: String = context.chars().map(keep).collect();
            format!("docs/{template}-{context}.typ")
        }
        None => format!("docs/{template}.typ"),
    }
}

/// A document laid out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DocumentPages {
    /// None while the document has errors.
    pub pages: Vec<PageInfo>,
    /// What Typst says of it, errors first. Places are in the project's Typst files.
    pub problems: Vec<Report>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PageInfo {
    /// In micrometers.
    pub width_um: i64,
    pub height_um: i64,
    /// Equal for pages that look the same.
    pub hash: String,
}

/// A page as a picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PageImage {
    /// [`PageInfo::hash`] of what it shows.
    pub hash: String,
    pub png: FileData,
}

/// What lies at a place of a page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DocumentPlace {
    /// The Typst that made it.
    pub document: Option<TextPlace>,
    /// In a drawing of the design: the design path or net of the item there.
    pub path: Option<String>,
    /// The Zap statement that made that item.
    pub statement: Option<TextPlace>,
}

/// A place in a file of the project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TextPlace {
    pub file: String,
    /// From zero, as in a [`zap_base::diag::Location`].
    pub line: u32,
    pub column: u32,
}

#[cfg(test)]
mod tests {
    use super::path;

    #[test]
    fn a_context_names_its_document() {
        assert_eq!(path("review", None), "docs/review.typ");
        assert_eq!(path("fab", Some("Proto")), "docs/fab-Proto.typ");
        assert_eq!(path("fab", Some("../a b")), "docs/fab-___a_b.typ");
    }
}
