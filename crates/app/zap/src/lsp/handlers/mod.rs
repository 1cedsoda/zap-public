//! The request handlers: `zap_lang::project`'s analysis and plain-data queries mapped to LSP types. Pure functions
//! over a [`Workspace`] and the [`Analysis`] of one file.

use std::collections::BTreeMap;

use lsp_types::{
    AnnotatedTextEdit, CodeAction, CodeActionKind, CodeActionOrCommand, CompletionItem, CompletionItemKind,
    CompletionTextEdit, Diagnostic, DiagnosticRelatedInformation, DiagnosticSeverity, DiagnosticTag,
    DocumentChanges, DocumentSymbol, Hover, HoverContents, InsertTextFormat, Location, MarkupContent,
    MarkupKind, NumberOrString, OneOf, OptionalVersionedTextDocumentIdentifier, Position, Range, SymbolKind,
    TextDocumentEdit, TextEdit, WorkspaceEdit,
};
use zap_base::diag::{FileId, Severity, Span};
use zap_base::world::World;
use zap_lang::ide;
use zap_lang::ide::{Completion, ItemKind, Symbol};
use zap_syntax::format::FormatOptions;
use zap_syntax::spelling::Spelling;

use crate::lsp::position::LineMap;
use crate::lsp::workspace::{Analysis, Workspace};

pub mod registry;
mod tokens;

pub use tokens::{options as semantic_tokens_options, semantic_tokens};

#[cfg(test)]
mod tests;

// ---- diagnostics and quick fixes ------------------------------------------------------------------------------

/// Where `span` is, as a location in its file's URI; `None` for detached spans and files without a URI.
pub fn location(ws: &Workspace, span: Span) -> Option<Location> {
    if span.is_detached() {
        return None;
    }
    let uri = ws.uri_of(span.file)?;
    let text = ws.text(span.file)?;
    Some(Location::new(
        uri,
        LineMap::new(&text).range(span.start, span.end),
    ))
}

/// The diagnostics of the analyzed file, and those without a location (published at its start).
/// Diagnostics of imported files are published with those files.
pub fn diagnostics(ws: &Workspace, analysis: &Analysis) -> Vec<Diagnostic> {
    let map = LineMap::new(&analysis.text);
    let unchecked = analysis.build.models_unchecked();
    analysis
        .project
        .diagnostics
        .iter()
        .chain(&unchecked)
        .filter(|d| d.span.is_detached() || d.span.file == analysis.file)
        .map(|d| to_lsp(ws, &map, d))
        .collect()
}

/// The `zap.toml` problems, against the manifest's text.
pub fn manifest_diagnostics(ws: &Workspace) -> Vec<Diagnostic> {
    let Some(text) = ws.world().manifest().and_then(|id| ws.text(id)) else {
        return Vec::new();
    };
    let map = LineMap::new(&text);
    ws.manifest_problems()
        .iter()
        .map(|d| to_lsp(ws, &map, d))
        .collect()
}

fn to_lsp(ws: &Workspace, map: &LineMap<'_>, d: &zap_base::diag::Diagnostic) -> Diagnostic {
    let mut message = d.message.clone();
    for hint in &d.hints {
        message.push_str("\nhint: ");
        message.push_str(hint);
    }
    let related: Vec<DiagnosticRelatedInformation> = d
        .labels
        .iter()
        .filter_map(|label| {
            Some(DiagnosticRelatedInformation {
                location: location(ws, label.span)?,
                message: label.message.clone(),
            })
        })
        .collect();
    let unnecessary = matches!(d.code.as_str(), "lint.unused_import" | "lint.unused_let");
    let range = if d.span.is_detached() {
        Range::default()
    } else {
        map.range(d.span.start, d.span.end)
    };
    Diagnostic {
        range,
        severity: Some(match d.severity {
            Severity::Error => DiagnosticSeverity::ERROR,
            Severity::Warning => DiagnosticSeverity::WARNING,
            Severity::Info => DiagnosticSeverity::INFORMATION,
            Severity::Hint => DiagnosticSeverity::HINT,
        }),
        code: Some(NumberOrString::String(d.code.as_str().to_owned())),
        code_description: None,
        source: Some("zap".to_owned()),
        message,
        related_information: (!related.is_empty()).then_some(related),
        tags: unnecessary.then(|| vec![DiagnosticTag::UNNECESSARY]),
        data: None,
    }
}

/// Quick fixes from the fixes of the diagnostics that touch `range`.
pub fn code_actions(ws: &Workspace, analysis: &Analysis, range: Range) -> Vec<CodeActionOrCommand> {
    let map = LineMap::new(&analysis.text);
    let (start, end) = (map.offset(range.start), map.offset(range.end));
    let mut out = Vec::new();
    for d in &analysis.project.diagnostics {
        if d.span.file != analysis.file || d.span.start > end || d.span.end < start {
            continue;
        }
        for fix in &d.fixes {
            let Some(edit) = workspace_edit(ws, &fix.edits) else {
                continue;
            };
            out.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: fix.message.clone(),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![to_lsp(ws, &map, d)]),
                edit: Some(edit),
                is_preferred: Some(d.fixes.len() == 1),
                ..CodeAction::default()
            }));
        }
    }
    out
}

/// The edits as document changes, one per file in file order; `None` if a file has no URI.
fn workspace_edit(ws: &Workspace, edits: &[zap_base::diag::Edit]) -> Option<WorkspaceEdit> {
    let mut by_file: BTreeMap<FileId, Vec<&zap_base::diag::Edit>> = BTreeMap::new();
    for edit in edits {
        by_file.entry(edit.span.file).or_default().push(edit);
    }
    let mut changes = Vec::new();
    for (file, edits) in by_file {
        let uri = ws.uri_of(file)?;
        let text = ws.text(file)?;
        let map = LineMap::new(&text);
        let edits: Vec<OneOf<TextEdit, AnnotatedTextEdit>> = edits
            .iter()
            .map(|e| {
                OneOf::Left(TextEdit::new(
                    map.range(e.span.start, e.span.end),
                    e.replacement.clone(),
                ))
            })
            .collect();
        changes.push(TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier { uri, version: None },
            edits,
        });
    }
    Some(WorkspaceEdit {
        document_changes: Some(DocumentChanges::Edits(changes)),
        ..WorkspaceEdit::default()
    })
}

// ---- formatting -----------------------------------------------------------------------------------------------

/// The canonical format of `text` in `spelling` as one edit of the whole document; no edits when it is
/// already formatted; `None` when the text has syntax errors (it is not formatted then).
pub fn formatting(text: &str, spelling: Spelling) -> Option<Vec<TextEdit>> {
    let formatted = zap_syntax::format::format_with(text, &FormatOptions { spelling })?;
    if formatted == text {
        return Some(Vec::new());
    }
    Some(vec![TextEdit::new(LineMap::new(text).full_range(), formatted)])
}

// ---- queries --------------------------------------------------------------------------------------------------

fn offset(analysis: &Analysis, position: Position) -> u32 {
    LineMap::new(&analysis.text).offset(position)
}

/// What the cursor is on, as Markdown.
pub fn hover(analysis: &Analysis, position: Position) -> Option<Hover> {
    let (file, at) = (analysis.file, offset(analysis, position));
    let info = ide::hover(&analysis.build.checked().checked, file, at)?;
    let map = LineMap::new(&analysis.text);
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: info.markdown(),
        }),
        range: Some(map.range(info.span.start, info.span.end)),
    })
}

/// Where the name under the cursor is declared.
pub fn definition(ws: &Workspace, analysis: &Analysis, position: Position) -> Option<Location> {
    let (file, at) = (analysis.file, offset(analysis, position));
    let span = ide::definition(&analysis.build.checked().checked, file, at);
    location(ws, span?)
}

/// The uses of what the cursor is on, in files with a URI.
pub fn references(
    ws: &Workspace,
    analysis: &Analysis,
    position: Position,
    include_declaration: bool,
) -> Vec<Location> {
    let (file, at) = (analysis.file, offset(analysis, position));
    let uses = ide::references(&analysis.build.checked().checked, file, at, include_declaration);
    uses.into_iter().filter_map(|span| location(ws, span)).collect()
}

fn symbol_kind(kind: ItemKind) -> SymbolKind {
    match kind {
        ItemKind::Component => SymbolKind::CLASS,
        ItemKind::Interface | ItemKind::Meaning => SymbolKind::INTERFACE,
        ItemKind::Connection | ItemKind::Struct => SymbolKind::STRUCT,
        ItemKind::Enum => SymbolKind::ENUM,
        ItemKind::Variant => SymbolKind::ENUM_MEMBER,
        ItemKind::Dim => SymbolKind::TYPE_PARAMETER,
        ItemKind::Unit | ItemKind::Prefixes => SymbolKind::CONSTANT,
        ItemKind::Let | ItemKind::Variable => SymbolKind::VARIABLE,
        ItemKind::Other => SymbolKind::FUNCTION,
        ItemKind::Param => SymbolKind::PROPERTY,
        ItemKind::Port | ItemKind::Field => SymbolKind::FIELD,
        ItemKind::Keyword | ItemKind::Form => SymbolKind::KEY,
    }
}

/// The declarations of the analyzed file.
pub fn document_symbols(analysis: &Analysis) -> Vec<DocumentSymbol> {
    let map = LineMap::new(&analysis.text);
    let symbols = ide::document_symbols(&analysis.build.checked().checked, analysis.file);
    symbols.iter().map(|s| document_symbol(&map, s)).collect()
}

#[expect(
    deprecated,
    reason = "`DocumentSymbol::deprecated` must be written; `tags` replaces it"
)]
fn document_symbol(map: &LineMap<'_>, symbol: &Symbol) -> DocumentSymbol {
    let children: Vec<DocumentSymbol> = symbol.children.iter().map(|c| document_symbol(map, c)).collect();
    DocumentSymbol {
        name: symbol.name.clone(),
        detail: symbol.detail.clone(),
        kind: symbol_kind(symbol.kind),
        tags: None,
        deprecated: None,
        range: map.range(symbol.span.start, symbol.span.end),
        selection_range: map.range(symbol.selection.start, symbol.selection.end),
        children: (!children.is_empty()).then_some(children),
    }
}

fn completion_kind(kind: ItemKind) -> CompletionItemKind {
    match kind {
        ItemKind::Component => CompletionItemKind::CLASS,
        ItemKind::Interface | ItemKind::Meaning => CompletionItemKind::INTERFACE,
        ItemKind::Connection | ItemKind::Struct => CompletionItemKind::STRUCT,
        ItemKind::Enum => CompletionItemKind::ENUM,
        ItemKind::Variant => CompletionItemKind::ENUM_MEMBER,
        ItemKind::Dim => CompletionItemKind::TYPE_PARAMETER,
        ItemKind::Unit | ItemKind::Prefixes => CompletionItemKind::UNIT,
        ItemKind::Let | ItemKind::Variable => CompletionItemKind::VARIABLE,
        ItemKind::Other => CompletionItemKind::FUNCTION,
        ItemKind::Param => CompletionItemKind::PROPERTY,
        ItemKind::Port | ItemKind::Field => CompletionItemKind::FIELD,
        ItemKind::Keyword => CompletionItemKind::KEYWORD,
        ItemKind::Form => CompletionItemKind::SNIPPET,
    }
}

/// What may be typed at the cursor. `snippets`: the client can insert them.
pub fn completion(analysis: &Analysis, position: Position, snippets: bool) -> Vec<CompletionItem> {
    let map = LineMap::new(&analysis.text);
    let (file, at) = (analysis.file, offset(analysis, position));
    ide::completions(&analysis.build.checked().checked, file, at)
        .into_iter()
        .filter(|c| snippets || c.kind != ItemKind::Form)
        .map(|c: Completion| {
            let snippet = c.snippet.filter(|_| snippets);
            let text_edit = c.replace.map(|span| {
                CompletionTextEdit::Edit(TextEdit::new(map.range(span.start, span.end), c.label.clone()))
            });
            CompletionItem {
                filter_text: text_edit.as_ref().map(|_| c.label.clone()),
                label: c.label,
                kind: Some(completion_kind(c.kind)),
                detail: c.detail,
                text_edit,
                insert_text_format: snippet.as_ref().map(|_| InsertTextFormat::SNIPPET),
                insert_text: snippet,
                ..CompletionItem::default()
            }
        })
        .collect()
}
