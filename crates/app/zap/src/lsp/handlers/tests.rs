use lsp_types::{
    CodeActionOrCommand, DiagnosticSeverity, DiagnosticTag, DocumentChanges, HoverContents, OneOf, Position,
    Range, TextEdit,
};
use zap_base::diag::FileId;
use zap_syntax::spelling::Spelling;

use crate::lsp::handlers;
use crate::lsp::position::LineMap;
use crate::lsp::workspace::{Analysis, Workspace, uri};

const PARTS: &str = "\
use std::units::*
use std::electrical::Net

component R(value: Resistance) {
  port a: Net
  port b: Net
}
";

const MAIN: &str = "\
use std::units::*
use std::electrical::Net
use ./parts::R

/// The board.
module Main(scale: Int = 2) {
  port x: Net
  let used = scale * 2
  let unused = 3
  let v = 3V
  let r = R(value: 1kOhm) { a: x, b: x }
  assert used > 1
}
";

const MANIFEST: &str = "[package]\nname = \"p\"\n";
const ROOT: &str = "file:///proj";

fn workspace(main: &str) -> (Workspace, FileId) {
    let files = [("zap.toml", MANIFEST), ("main.zap", main), ("parts.zap", PARTS)]
        .map(|(p, t)| (p.to_owned(), t.as_bytes().to_vec()));
    let ws = Workspace::with_std(ROOT, files, zap_lang::project::stdlib::embedded(), None).unwrap();
    let file = ws.file_of(&uri("file:///proj/main.zap")).unwrap();
    (ws, file)
}

fn analysis(main: &str) -> (Workspace, Analysis) {
    let (ws, file) = workspace(main);
    let analysis = ws.analyze(file, true).unwrap();
    (ws, analysis)
}

/// The position `delta` bytes into the `nth` occurrence (0-based) of `needle` in `text`.
fn at(text: &str, needle: &str, nth: usize, delta: usize) -> Position {
    let offset = text.match_indices(needle).nth(nth).unwrap().0 + delta;
    LineMap::new(text).position(offset as u32)
}

fn apply(text: &str, edits: &[TextEdit]) -> String {
    let map = LineMap::new(text);
    let mut spans: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|e| {
            (
                map.offset(e.range.start) as usize,
                map.offset(e.range.end) as usize,
                e.new_text.as_str(),
            )
        })
        .collect();
    spans.sort_by_key(|a| core::cmp::Reverse(a.0));
    let mut out = text.to_owned();
    for (start, end, new) in spans {
        out.replace_range(start..end, new);
    }
    out
}

fn hover_text(analysis: &Analysis, position: Position) -> String {
    let hover = handlers::hover(analysis, position).unwrap();
    match hover.contents {
        HoverContents::Markup(m) => m.value,
        other => panic!("unexpected hover {other:?}"),
    }
}

#[test]
fn diagnostics_have_codes_severities_and_tags() {
    let found = |source: &str| {
        let (ws, analysis) = analysis(source);
        handlers::diagnostics(&ws, &analysis)
    };
    let code = |d: &lsp_types::Diagnostic| match &d.code {
        Some(lsp_types::NumberOrString::String(s)) => s.clone(),
        _ => String::new(),
    };
    let diagnostics = found(&MAIN.replace("  let v = 3V\n", "  let v = 3V + 1A\n"));
    let mismatch = diagnostics.iter().find(|d| code(d) == "units.mismatch").unwrap();
    assert_eq!(mismatch.severity, Some(DiagnosticSeverity::ERROR));
    let diagnostics = found(MAIN);
    let unused = diagnostics.iter().find(|d| code(d) == "lint.unused_let").unwrap();
    assert_eq!(unused.severity, Some(DiagnosticSeverity::WARNING));
    assert_eq!(unused.tags, Some(vec![DiagnosticTag::UNNECESSARY]));
    assert_eq!(unused.range.start, at(MAIN, "unused", 0, 0));
    assert_eq!(unused.source.as_deref(), Some("zap"));
}

#[test]
fn quick_fix_removes_the_unused_let() {
    let (ws, analysis) = analysis(MAIN);
    let position = at(MAIN, "unused", 0, 1);
    let actions = handlers::code_actions(&ws, &analysis, Range::new(position, position));
    let action = actions
        .iter()
        .find_map(|a| match a {
            CodeActionOrCommand::CodeAction(a) if a.title.contains("unused") => Some(a.clone()),
            _ => None,
        })
        .unwrap();
    let Some(DocumentChanges::Edits(changes)) = action.edit.unwrap().document_changes else {
        panic!("expected document edits");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].text_document.uri.as_str(), "file:///proj/main.zap");
    let edits: Vec<TextEdit> = changes[0]
        .edits
        .iter()
        .map(|e| match e {
            OneOf::Left(e) => e.clone(),
            OneOf::Right(a) => a.text_edit.clone(),
        })
        .collect();
    assert_eq!(apply(MAIN, &edits), MAIN.replace("  let unused = 3\n", ""));
}

#[test]
fn hover_shows_the_declaration() {
    let (_, analysis) = analysis(MAIN);
    let reference = hover_text(&analysis, at(MAIN, "scale", 1, 1));
    assert!(reference.contains("scale: Int = 2"), "{reference}");
    let declared = hover_text(&analysis, at(MAIN, "v = 3V", 0, 0));
    assert!(declared.contains("let v: Voltage"), "{declared}");
    let component = hover_text(&analysis, at(MAIN, "R(value", 0, 0));
    assert!(component.contains("component R"), "{component}");
    let main = hover_text(&analysis, at(MAIN, "Main", 0, 1));
    assert!(main.contains("module Main(scale: Int = 2)"), "{main}");
    assert!(main.contains("The board."), "{main}");
}

#[test]
fn definition_of_local_and_imported_names() {
    let (ws, analysis) = analysis(MAIN);
    let local = handlers::definition(&ws, &analysis, at(MAIN, "scale", 1, 0)).unwrap();
    assert_eq!(local.uri.as_str(), "file:///proj/main.zap");
    assert_eq!(local.range.start, at(MAIN, "scale", 0, 0));
    let imported = handlers::definition(&ws, &analysis, at(MAIN, "R(value", 0, 0)).unwrap();
    assert_eq!(imported.uri.as_str(), "file:///proj/parts.zap");
    assert_eq!(imported.range.start.line, 3);
    // The embedded std has no file a client could open.
    assert!(handlers::definition(&ws, &analysis, at(MAIN, "Net\n", 0, 0)).is_none());
}

#[test]
fn references_of_a_local() {
    let (ws, analysis) = analysis(MAIN);
    let uses = handlers::references(&ws, &analysis, at(MAIN, "scale", 0, 0), true);
    let starts: Vec<Position> = uses.iter().map(|l| l.range.start).collect();
    assert_eq!(starts, [at(MAIN, "scale", 0, 0), at(MAIN, "scale", 1, 0)]);
}

#[test]
fn std_is_mounted_and_elaboration_runs() {
    let (_, analysis) = analysis(MAIN);
    assert!(
        analysis.project.elaborated.elaborated,
        "{:?}",
        analysis.project.diagnostics
    );
    assert!(
        !analysis.project.has_errors(),
        "{:?}",
        analysis.project.diagnostics
    );
}

#[test]
fn formatting_respects_the_spelling() {
    let messy = "use std::units::*\nlet a =   10kΩ ± 1%   \n";
    let edits = handlers::formatting(messy, Spelling::Keep).unwrap();
    let kept = apply(messy, &edits);
    assert_eq!(kept, zap_syntax::format::format(messy).unwrap());
    assert!(kept.contains("10kΩ ± 1%"), "{kept}");
    assert_eq!(handlers::formatting(&kept, Spelling::Keep), Some(Vec::new()));
    let ascii = apply(messy, &handlers::formatting(messy, Spelling::Ascii).unwrap());
    assert!(ascii.contains("10kOhm +- 1%"), "{ascii}");
    assert_eq!(handlers::formatting("component {\n", Spelling::Keep), None);
}

#[test]
fn document_symbols_list_declarations_and_members() {
    let (_, analysis) = analysis(MAIN);
    let symbols = handlers::document_symbols(&analysis);
    let names: Vec<&str> = symbols.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Main"]);
    let children: Vec<&str> = symbols[0]
        .children
        .as_ref()
        .unwrap()
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    for name in ["x", "scale", "used", "v", "r"] {
        assert!(children.contains(&name), "{name} in {children:?}");
    }
    assert_eq!(symbols[0].selection_range.start, at(MAIN, "Main", 0, 0));
}

#[test]
fn completion_of_names_and_units() {
    let (_, analysis) = analysis(MAIN);
    let names = handlers::completion(&analysis, at(MAIN, "scale", 1, 2), true);
    let labels: Vec<&str> = names.iter().map(|c| c.label.as_str()).collect();
    for expected in ["scale", "used", "x", "R", "Net", "let"] {
        assert!(labels.contains(&expected), "{expected} in {labels:?}");
    }
    let units = handlers::completion(&analysis, at(MAIN, "3V", 0, 1), true);
    let labels: Vec<&str> = units.iter().map(|c| c.label.as_str()).collect();
    for expected in ["V", "Ohm"] {
        assert!(labels.contains(&expected), "{expected} in {labels:?}");
    }
    assert!(!labels.contains(&"scale"));
    let typed = handlers::completion(&analysis, at(MAIN, "1kOhm", 0, 2), true);
    assert!(typed.iter().any(|c| c.label == "kOhm"), "{typed:?}");
}

/// The language server reports the design checks `zap check` and the editor run (`zap_build::target`'s lock,
/// placement and design-rule checks), from the supply data it loads with the sources.
#[test]
fn a_stale_lock_entry_is_reported_on_the_root_file() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let mut files = crate::lsp::project::load(&dir).unwrap();
    const LOCK: &str = "zap.lock/select/Main.toml";
    assert!(
        files.iter().any(|(p, _)| p == LOCK),
        "the lock belongs to the project's files"
    );
    assert!(
        files.iter().any(|(p, _)| p.starts_with("supply/")),
        "so are the snapshots"
    );
    let lock = files.iter_mut().find(|(p, _)| p == LOCK).unwrap();
    let text = String::from_utf8(lock.1.clone()).unwrap();
    let asked = "\"r_cc1\" = { asked = \"fnv1a64:";
    let start = text.find(asked).unwrap() + asked.len();
    let changed = text.replace(
        &format!("{asked}{}", &text[start..start + 16]),
        &format!("{asked}0000000000000000"),
    );
    lock.1 = changed.into_bytes();

    let std = zap_lang::project::stdlib::embedded();
    let ws = Workspace::with_std(ROOT, files, std, None).unwrap();
    // The base of the contexts buys nothing.
    let ws = ws.with_context(Some("Proto".to_owned()));
    let main = ws.file_of(&uri("file:///proj/src/main.zap")).unwrap();
    let analysis = ws.analyze(main, true).unwrap();
    let stale: Vec<_> = analysis
        .project
        .design_findings
        .iter()
        .filter(|d| d.code.as_str().starts_with("lock."))
        .map(|d| (d.code.as_str(), d.path.clone()))
        .collect();
    assert_eq!(stale, vec![("lock.stale", Some("r_cc1".to_owned()))]);
}

#[test]
fn a_project_answers_every_request_of_an_editor() {
    let main = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\nuse ./bar::Bar\n\n\
                /// The board.\nmodule Main {\n  net µa\n  net b\n  let r = Resistor(value: 1kΩ ± 1%) { a: µa, b: b }\n  \
                let x = Bar() { p: b }\n}\n";
    let bar = "use std::electrical::Net\n\n/// A bar.\nmodule Bar() {\n  port p: Net\n}\n";
    let files = [
        ("zap.toml", "[package]\nname = \"p\"\n"),
        ("src/main.zap", main),
        ("src/bar.zap", bar),
    ];
    let files = files.map(|(p, t)| (p.to_owned(), t.as_bytes().to_vec()));
    let ws = Workspace::with_std(ROOT, files, zap_lang::project::stdlib::embedded(), None).unwrap();
    let file = ws.file_of(&uri("file:///proj/src/main.zap")).unwrap();
    let analysis = ws.analyze(file, true).unwrap();

    assert_eq!(analysis.build.checked().checked.diagnostics, []);
    let hover = hover_text(&analysis, at(main, "Bar()", 0, 1));
    assert_eq!(hover, "```zap\nmodule Bar()\n```\n\nA bar.");
    let net = hover_text(&analysis, at(main, "µa", 1, 0));
    assert!(net.starts_with("```zap\nnet µa: Net\n```"), "{net}");

    let bar_uri = uri("file:///proj/src/bar.zap");
    let port = handlers::definition(&ws, &analysis, at(main, "p: b", 0, 0)).unwrap();
    assert_eq!(port.uri, bar_uri);
    assert_eq!(port.range.start, at(bar, "p: Net", 0, 0));
    // In UTF-16 the name behind `µa` starts one column earlier than in bytes.
    let uses = handlers::references(&ws, &analysis, at(main, "µa", 0, 0), true);
    let starts: Vec<Position> = uses.iter().map(|l| l.range.start).collect();
    assert_eq!(starts, [at(main, "µa", 0, 0), at(main, "µa", 1, 0)]);

    let symbols = handlers::document_symbols(&analysis);
    assert_eq!(symbols.len(), 1);
    let members = symbols[0].children.as_ref().unwrap();
    let members: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(members, ["µa", "b", "r", "x"]);
    assert!(
        handlers::completion(&analysis, at(main, "Resistor(", 0, 3), true)
            .iter()
            .any(|c| c.label == "Resistor")
    );

    // Only a client that says so gets snippets.
    let board = |snippets| {
        let mut all = handlers::completion(&analysis, at(main, "module Main", 0, 0), snippets).into_iter();
        all.find(|c| c.label == "board Main() { }")
    };
    let form = board(true).unwrap();
    assert_eq!(
        form.insert_text_format,
        Some(lsp_types::InsertTextFormat::SNIPPET)
    );
    assert_eq!(form.insert_text.as_deref(), Some("board ${1:Main}() {\n  $0\n}"));
    assert_eq!(board(false), None);

    let edits = handlers::formatting("module  Main {\nnet a\n}\n", Spelling::Keep).unwrap();
    assert_eq!(edits[0].new_text, "module Main {\n  net a\n}\n");
}
