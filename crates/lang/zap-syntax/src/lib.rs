//! Lexer, error-tolerant parser, lossless syntax tree, owned syntax tree ([`ast`]) and formatter of the Zap language
//! (`spec/spec.md`, sections 2 and 3).
//!
//! - [`parse`] never fails. Text it cannot place ends up in `ERROR` nodes, and every problem is a [`Diagnostic`] with
//!   a `syntax.*` code ([`codes`]).
//! - The tree is lossless: [`Parse::text`] is exactly the input. Tools (highlighting, write-back, the formatter) read
//!   it.
//! - [`ast::lower`] turns a tree into plain data with a dense [`ast::ExprId`] per expression. The compiler reads only
//!   this form.
//! - [`Parse::reparse`] parses only the top-level declaration an edit falls into where that is safe.
//! - [`spelling`]: the ASCII and Unicode spellings of the sugar and the `style.non_ascii` lint.

pub mod ast;
pub mod codes;
pub mod format;
pub mod highlight;
pub mod kind;
pub mod layout;
pub mod lexer;
mod lower;
mod parser;
mod reparse;
pub mod spelling;
#[cfg(test)]
mod tests;

use rowan::{GreenNode, TextRange};
use zap_base::diag::{Diagnostic, FileId, Severity, Span};

use crate::spelling::{Sugar, non_ascii_token};
pub use kind::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, Zap};
/// The tree library the syntax types are built on, re-exported so consumers use exactly this version
/// (`crate::rowan::TextRange`) instead of pinning their own.
pub use rowan;
/// Defined in `zap_base::diag` next to `Edit`, so every layer edits text with one type.
pub use zap_base::diag::TextEdit;

/// The result of parsing one file: the lossless tree and the syntax diagnostics in source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parse {
    file: FileId,
    green: GreenNode,
    diagnostics: Vec<Diagnostic>,
}

/// Parses the whole of `text` as the file `file`.
pub fn parse(file: FileId, text: &str) -> Parse {
    let (green, diagnostics) = parser::parse_text(file, text);
    Parse {
        file,
        green,
        diagnostics,
    }
}

impl Parse {
    pub fn file(&self) -> FileId {
        self.file
    }

    /// The immutable, shareable tree. Equal texts give equal green trees.
    pub fn green(&self) -> &GreenNode {
        &self.green
    }

    /// The root `SOURCE_FILE` node with parent pointers and offsets.
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }

    /// The owned tree the compiler reads.
    pub fn ast(&self) -> ast::File {
        ast::lower(self)
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.severity == Severity::Error)
    }

    /// The source text, reproduced from the tree.
    pub fn text(&self) -> String {
        self.syntax().text().to_string()
    }

    /// The parse of `old_text` (the text of `self`) after `edit`; always equal to `parse(file, new_text)`. The
    /// subtrees of the declarations the edit does not touch are shared where only one declaration changed.
    pub fn reparse(&self, old_text: &str, edit: &TextEdit) -> Parse {
        reparse::reparse(self, old_text, edit)
    }
}

/// `style.non_ascii` warnings for a project that requires ASCII: every non-ASCII token outside comments, string
/// literals and identifiers, each with a fix to its ASCII spelling. The suffix of a unit that is not in the standard
/// table has no known ASCII spelling and is reported without a fix.
pub fn non_ascii(file: FileId, root: &SyntaxNode) -> Vec<Diagnostic> {
    root.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter_map(|token| {
            let sugar = match token.kind() {
                SyntaxKind::WHITESPACE => Sugar::Space,
                SyntaxKind::PLUS_MINUS => Sugar::PlusMinus,
                SyntaxKind::QUANTITY => Sugar::Quantity,
                _ => return None,
            };
            non_ascii_token(file, sugar, token.text(), u32::from(token.text_range().start()))
        })
        .collect()
}

/// The span of a byte range in `file`.
pub fn span(file: FileId, range: TextRange) -> Span {
    Span::new(file, u32::from(range.start()), u32::from(range.end()))
}

/// A handle to a node: its kind and byte range. It stays valid as long as the text before and inside the node is
/// unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodePtr {
    pub kind: SyntaxKind,
    pub start: u32,
    pub end: u32,
}

impl NodePtr {
    pub fn new(node: &SyntaxNode) -> NodePtr {
        let range = node.text_range();
        NodePtr {
            kind: node.kind(),
            start: u32::from(range.start()),
            end: u32::from(range.end()),
        }
    }

    pub fn span(&self, file: FileId) -> Span {
        Span::new(file, self.start, self.end)
    }

    /// The node under `root` with this kind and range.
    pub fn to_node(&self, root: &SyntaxNode) -> Option<SyntaxNode> {
        if self.start > self.end || self.end > u32::from(root.text_range().end()) {
            return None;
        }
        let range = TextRange::new(self.start.into(), self.end.into());
        let mut node = root.clone();
        loop {
            if node.kind() == self.kind && node.text_range() == range {
                return Some(node);
            }
            node = node.children().find(|c| c.text_range().contains_range(range))?;
        }
    }
}
