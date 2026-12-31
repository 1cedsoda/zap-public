//! What a design brings to generated documents (spec section 14.5): drawings and sections of text.

use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_base::num::Point2;

use crate::Path;

/// A text by language.
pub type Translated = BTreeMap<String, String>;

/// `drawing(..)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocDrawing {
    pub name: String,
    /// The instance that states it.
    pub instance: Path,
    /// Chains of points; a closed one ends where it starts.
    pub lines: Vec<Vec<Point2>>,
    pub span: Span,
}

/// `section(..)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocSection {
    pub instance: Path,
    pub heading: Translated,
    pub body: Translated,
    pub span: Span,
}

/// Each in the order of the instances and, within one, of the source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Documents {
    pub drawings: Vec<DocDrawing>,
    pub sections: Vec<DocSection>,
}
