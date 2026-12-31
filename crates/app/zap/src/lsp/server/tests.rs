use lsp_server::{Notification, Request, RequestId};
use lsp_types::notification::{
    DidChangeConfiguration, DidChangeTextDocument, DidOpenTextDocument, Notification as _, PublishDiagnostics,
};
use lsp_types::request::{HoverRequest, Request as _, SemanticTokensFullRequest};
use lsp_types::{
    DidChangeConfigurationParams, DidChangeTextDocumentParams, DidOpenTextDocumentParams, HoverParams,
    Position, PublishDiagnosticsParams, SemanticTokensParams, TextDocumentContentChangeEvent,
    TextDocumentIdentifier, TextDocumentItem, TextDocumentPositionParams, VersionedTextDocumentIdentifier,
    WorkDoneProgressParams,
};

use crate::lsp::server::Server;
use crate::lsp::workspace::{Workspace, uri};
use zap_lang::project::stdlib::embedded;
use zap_protocol::{ModuleName, Shown};

const MANIFEST: &str = "[package]\nname = \"p\"\n";
fn server() -> Server {
    let files = [("zap.toml", MANIFEST), ("main.zap", "let a = 1\n")];
    let files = files.map(|(p, t)| (p.to_owned(), t.as_bytes().to_vec()));
    Server::new(Workspace::with_std("file:///proj", files, embedded(), None).unwrap())
}

fn diagnostics(out: &[Notification]) -> Vec<PublishDiagnosticsParams> {
    out.iter()
        .filter(|n| n.method == PublishDiagnostics::METHOD)
        .map(|n| serde_json::from_value(n.params.clone()).unwrap())
        .collect()
}

#[test]
fn open_and_change_publish_diagnostics() {
    let mut server = server();
    let main = uri("file:///proj/main.zap");
    let open = DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(main.clone(), "zap".to_owned(), 1, "let a = 1\n".to_owned()),
    };
    let out = server.handle_notification(Notification::new(DidOpenTextDocument::METHOD.to_owned(), open));
    let published = diagnostics(&out);
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].uri, main);
    assert!(
        published[0].diagnostics.is_empty(),
        "{:#?}",
        published[0].diagnostics
    );

    let change = DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier::new(main.clone(), 2),
        content_changes: vec![TextDocumentContentChangeEvent {
            range: None,
            range_length: None,
            text: "let a = zz\n".to_owned(),
        }],
    };
    let out = server.handle_notification(Notification::new(
        DidChangeTextDocument::METHOD.to_owned(),
        change,
    ));
    let published = diagnostics(&out);
    assert_eq!(published.len(), 1);
    assert!(!published[0].diagnostics.is_empty());
    assert_eq!(
        server
            .workspace()
            .text(server.workspace().file_of(&main).unwrap())
            .as_deref(),
        Some("let a = zz\n")
    );
}

#[test]
fn a_design_with_step_files_says_once_that_they_are_not_checked() {
    let main = r#"use std::units::*
use std::electrical::Net
use std::package::Package

package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1mm, 0mm))
  let a = body(step("../a.step"))
  let b = body(step("../b.step"), at: (9mm, 0mm, 0mm))
}
component Header(package: Package = Custom(Land())) {
  port a: Net
  port b: Net
}
board Main() {
  net x
  net y
  let j = Header() { a: x, b: y }
  let k = Header() { a: x, b: y }
}
"#;
    let files = [
        ("zap.toml", "[package]\nname = \"p\"\n"),
        ("src/main.zap", main),
        ("a.step", "a"),
        ("b.step", "b"),
    ];
    let files = files.map(|(p, t)| (p.to_owned(), t.as_bytes().to_vec()));
    let std = zap_lang::project::stdlib::embedded();
    let mut server = Server::new(Workspace::with_std("file:///proj", files, std, None).unwrap());
    let open = DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(
            uri("file:///proj/src/main.zap"),
            "zap".to_owned(),
            1,
            main.to_owned(),
        ),
    };
    let out = server.handle_notification(Notification::new(DidOpenTextDocument::METHOD.to_owned(), open));
    let found: Vec<_> = diagnostics(&out)
        .into_iter()
        .flat_map(|p| p.diagnostics)
        .collect();
    let of_models = |d: &&lsp_types::Diagnostic| matches!(&d.code, Some(lsp_types::NumberOrString::String(c)) if c.starts_with("cad."));
    let hints: Vec<_> = found.iter().filter(of_models).collect();
    let [hint] = hints.as_slice() else {
        panic!("{found:#?}");
    };
    assert_eq!(hint.severity, Some(lsp_types::DiagnosticSeverity::HINT));
    assert_eq!(hint.range.start.line, 7);
    assert!(hint.message.contains("not checked here"), "{}", hint.message);
    assert!(
        found
            .iter()
            .all(|d| d.severity != Some(lsp_types::DiagnosticSeverity::ERROR)),
        "{found:#?}"
    );
}

#[test]
fn hover_request_round_trip() {
    let mut server = server();
    let params = HoverParams {
        text_document_position_params: TextDocumentPositionParams::new(
            TextDocumentIdentifier::new(uri("file:///proj/main.zap")),
            Position::new(0, 4),
        ),
        work_done_progress_params: WorkDoneProgressParams::default(),
    };
    let request = Request::new(RequestId::from(1), HoverRequest::METHOD.to_owned(), params);
    let response = server.handle_request(request);
    let value = response.response_result.unwrap();
    let hover: lsp_types::Hover = serde_json::from_value(value).unwrap();
    let lsp_types::HoverContents::Markup(markup) = hover.contents else {
        panic!("markup expected");
    };
    assert!(markup.value.contains("let a: Int"), "{}", markup.value);
}

#[test]
fn unknown_methods_are_errors() {
    let mut server = server();
    let request = Request::new(
        RequestId::from(7),
        "zap/unknown".to_owned(),
        serde_json::Value::Null,
    );
    let response = server.handle_request(request);
    assert!(response.response_result.is_err());
}

fn rule_codes(published: &[PublishDiagnosticsParams]) -> usize {
    published
        .iter()
        .flat_map(|p| &p.diagnostics)
        .filter(|d| matches!(&d.code, Some(lsp_types::NumberOrString::String(c)) if c.starts_with("drc.")))
        .count()
}

/// With a fab target, a change publishes the diagnostics without the design rules (they lay out the
/// board); once the client is quiet, [`Server::idle`] publishes them with the rules.
#[test]
fn design_rules_come_when_the_client_is_quiet() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let mut files = crate::lsp::project::load(&dir).unwrap();
    // The routed example is clean: the TVS diode put onto the ferrite breaks the rules.
    let main = files.iter_mut().find(|(p, _)| p == "src/main.pcb.zap").unwrap();
    let text = String::from_utf8(main.1.clone()).unwrap();
    main.1 = text
        .replace("place(tvs, at: (16mm, 20.5mm))", "place(tvs, at: (15.5mm, 25mm))")
        .into_bytes();
    let mut server = Server::new(Workspace::with_std("file:///proj", files, embedded(), None).unwrap());
    let main = uri("file:///proj/src/main.zap");
    let source = server
        .workspace()
        .text(server.workspace().file_of(&main).unwrap())
        .unwrap();
    let open = DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(main, "zap".to_owned(), 1, source),
    };
    let out = server.handle_notification(Notification::new(DidOpenTextDocument::METHOD.to_owned(), open));
    assert_eq!(rule_codes(&diagnostics(&out)), 0);
    assert!(server.rules_due());
    let out = server.idle();
    assert!(rule_codes(&diagnostics(&out)) > 0);
    assert!(!server.rules_due());
    assert!(server.idle().is_empty());
}

/// The text of every token with its type and modifiers, decoded as a client does.
fn decoded(server: &mut Server, path: &str) -> Option<Vec<(String, String)>> {
    let uri = uri(&format!("file:///proj/{path}"));
    let params = SemanticTokensParams {
        text_document: TextDocumentIdentifier::new(uri.clone()),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: lsp_types::PartialResultParams::default(),
    };
    let request = Request::new(
        RequestId::from(3),
        SemanticTokensFullRequest::METHOD.to_owned(),
        params,
    );
    let value = server.handle_request(request).response_result.unwrap();
    let tokens: Option<lsp_types::SemanticTokens> = serde_json::from_value(value).unwrap();
    let text = server
        .workspace()
        .text(server.workspace().file_of(&uri).unwrap())
        .unwrap();
    let lines: Vec<Vec<u16>> = text.lines().map(|l| l.encode_utf16().collect()).collect();
    let legend = crate::lsp::handlers::semantic_tokens_options().legend;
    let (mut line, mut column) = (0, 0);
    let decode = |t: lsp_types::SemanticToken| {
        if t.delta_line > 0 {
            column = 0;
        }
        line += t.delta_line as usize;
        column += t.delta_start as usize;
        let word = String::from_utf16(&lines[line][column..column + t.length as usize]).unwrap();
        let mut kind = legend.token_types[t.token_type as usize].as_str().to_owned();
        for (bit, modifier) in legend.token_modifiers.iter().enumerate() {
            if t.token_modifiers_bitset & (1 << bit) != 0 {
                kind = format!("{kind}.{}", modifier.as_str());
            }
        }
        (word, kind)
    };
    Some(tokens?.data.into_iter().map(decode).collect())
}

#[test]
fn a_project_has_semantic_tokens() {
    let main = "use std::electrical::Net\nuse std::passive::TestPoint\nboard Main() {\n  \
                port µa: Net // Ω\n  let t = TestPoint() { p: µa }\n}\n";
    let files = vec![
        ("zap.toml".to_owned(), b"[package]\n".to_vec()),
        ("main.zap".to_owned(), main.as_bytes().to_vec()),
    ];
    let std = zap_lang::project::stdlib::embedded();
    let ws = Workspace::with_std("file:///proj", files, std, None).unwrap();
    let tokens = decoded(&mut Server::new(ws), "main.zap").unwrap();
    let kinds = |word: &str| -> Vec<&str> {
        tokens
            .iter()
            .filter(|(w, _)| w == word)
            .map(|(_, k)| k.as_str())
            .collect()
    };
    assert_eq!(kinds("Main"), ["class.module"]);
    assert_eq!(kinds("TestPoint"), ["class.component"; 2]);
    assert_eq!(kinds("µa"), ["variable.port"; 2]);
    assert_eq!(kinds("p"), ["variable.port"]);
    assert_eq!(kinds("t"), ["variable.instance"]);
    assert_eq!(kinds("// Ω"), ["comment"]);
}

/// Arguments for the queries that need some, on the project of the test below.
fn arguments(name: &str) -> serde_json::Value {
    match name {
        "explain" => serde_json::json!({"path": "r1.value"}),
        "headlines" => serde_json::json!({"codes": ["erc.no_driver"], "language": "en"}),
        "inspect" => serde_json::json!({"path": "r1"}),
        "where_used" => serde_json::json!({"part": "Resistor"}),
        "part" => serde_json::json!({"source": "std", "id": "std::passive::Resistor"}),

        "parts" => serde_json::json!({"words": "resistor", "source": "std"}),
        "route" => serde_json::json!({"from": "r1.b", "to": "r2.a", "layer": "top"}),
        "route_drag" => {
            serde_json::json!({"tool": "route", "from": ["r1.b"], "to": "r2.a", "layer": "top"})
        }
        "tokens" => serde_json::json!({"path": "src/main.zap"}),
        "drawing" => serde_json::json!({"path": "logo.svg"}),
        "model" => serde_json::json!({"path": "usb.step"}),
        "document" | "document_pdf" => serde_json::json!({"path": "docs/note.typ"}),
        "document_page" => serde_json::json!({"path": "docs/note.typ", "page": 1}),
        "document_place" => serde_json::json!({"path": "docs/note.typ", "page": 1, "x_um": 0, "y_um": 0}),
        "provenance" => serde_json::json!({"sheet": "", "name": "r1"}),
        "made_by" => serde_json::json!({"file": "src/main.zap", "byte": 100}),
        _ => serde_json::Value::Null,
    }
}

#[test]
fn every_query_of_the_registry_is_a_request() {
    let source = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n\nmodule Main {\n  \
                  net a\n  net b\n  net c\n  let r1 = Resistor(value: 10kΩ ± 1%) { a: a, b: b }\n  \
                  let r2 = Resistor(value: 10kΩ ± 1%) { a: b, b: c }\n}\n";
    let files = vec![
        ("zap.toml".to_owned(), b"[package]\nname = \"p\"\n".to_vec()),
        ("src/main.zap".to_owned(), source.as_bytes().to_vec()),
        (
            "logo.svg".to_owned(),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"4\" height=\"2\"/></svg>".to_vec(),
        ),
    ];
    let mut server = Server::new(
        Workspace::with_std("file:///proj", files, zap_lang::project::stdlib::embedded(), None).unwrap(),
    );
    let offered = super::capabilities().experimental.unwrap();
    let mut ask = |name: &str, params: serde_json::Value| {
        let method = format!("zap/query/{name}");
        assert!(
            offered["zapQueries"]
                .as_array()
                .unwrap()
                .contains(&method.clone().into()),
            "{method}"
        );
        server.handle_request(Request::new(RequestId::from(1), method, params))
    };
    for query in zap_protocol::query::QUERIES {
        // Without footprints nothing can be routed; that is an answer too.
        let response = ask(query.name, arguments(query.name));
        match (query.name, response.response_result) {
            ("route" | "route_drag", Err(error)) => assert!(error.data.is_some(), "{error:?}"),
            // The language server has no CAD kernel, and says so.
            ("model", Err(error)) => assert_eq!(error.data.unwrap()["code"], "session.no_models"),
            // Nor does it lay out Typst; the session and the command line do.
            ("document" | "document_page" | "document_place" | "document_pdf", Err(error)) => {
                assert_eq!(error.data.unwrap()["code"], "session.bad_query");
            }
            // The files of this server are in no repository.
            ("diff" | "revisions", Err(error)) => {
                assert_eq!(error.data.unwrap()["code"], "session.no_repository");
            }
            (name, Err(error)) => panic!("{name}: {error:?}"),
            (name, Ok(result)) => assert_eq!(result["result"]["kind"], name),
        }
    }
    let instances = ask("instances", serde_json::json!({"prefix": "r1"}))
        .response_result
        .unwrap();
    assert_eq!(instances["result"]["items"][0]["path"], "r1", "{instances}");
    let wrong = ask("explain", serde_json::json!({})).response_result.unwrap_err();
    assert_eq!(wrong.data.unwrap()["code"], "registry.argument");
}

const CONTEXTS: &str = "use std::build::*\nuse ./main::Main\ncontext Default { root: Main() }\n\
                        context Series extends Default { root: Main(n: 3) }\n";

/// A project with two contexts and a module that none uses, with `main.zap` and the module's file open.
fn with_contexts(wanted: Option<&str>) -> (Server, Vec<Notification>) {
    let main = "use std::units::*\nuse std::passive::Resistor\nmodule Main(n: Int = 1) {\n  net a\n  net b\n  \
                let r: [Resistor; n] = Resistor(value: 1kΩ) { a: a, b: b }\n}\n";
    let spare = "use std::units::*\nuse std::passive::Resistor\nmodule First() {\n  net a\n  net b\n  \
                 let one = Resistor(value: 1kΩ) { a: a, b: b }\n}\nmodule Second() {\n  net a\n  net b\n  \
                 let two = Resistor(value: 1kΩ) { a: a, b: b }\n}\n";
    let files = [
        ("zap.toml", "[package]\n"),
        ("src/main.zap", main),
        ("src/spare.zap", spare),
        ("src/contexts.zap", CONTEXTS),
    ];
    let files = files.map(|(p, t)| (p.to_owned(), t.as_bytes().to_vec()));
    let std = zap_lang::project::stdlib::embedded();
    let ws = Workspace::with_std("file:///proj", files, std, None).unwrap();
    let mut server = Server::new(ws.with_context(wanted.map(str::to_owned)));
    let mut out = Vec::new();
    for (path, text) in [("src/spare.zap", spare), ("src/main.zap", main)] {
        let open = DidOpenTextDocumentParams {
            text_document: TextDocumentItem::new(
                uri(&format!("file:///proj/{path}")),
                "zap".to_owned(),
                1,
                text.to_owned(),
            ),
        };
        out = server.handle_notification(Notification::new(DidOpenTextDocument::METHOD.to_owned(), open));
    }
    (server, out)
}

/// The instances of the design of a file.
fn instances(server: &Server, path: &str) -> Vec<String> {
    let file = server.ws.file_of(&uri(&format!("file:///proj/{path}"))).unwrap();
    let build = server.ws.build(file);
    let all = build.elaborated().design.instances().keys();
    all.filter(|p| !p.is_root()).map(ToString::to_string).collect()
}

#[test]
fn it_builds_what_the_editor_shows() {
    let (mut server, _) = with_contexts(None);
    assert_eq!(instances(&server, "src/main.zap"), ["r[0]"]);
    let out = server.set_shown(Shown::Context("Series".to_owned()));
    assert_eq!(diagnostics(&out).len(), 2, "both open files are told anew");
    assert_eq!(instances(&server, "src/main.zap").len(), 3);
    assert_eq!(instances(&server, "src/contexts.zap").len(), 3);
    assert!(server.set_shown(Shown::Context("Series".to_owned())).is_empty());

    // One the text does not have (any more) is not this file's fault.
    server.set_shown(Shown::Context("Gone".to_owned()));
    assert_eq!(instances(&server, "src/main.zap"), ["r[0]"]);

    let second = ModuleName {
        file: "src/spare.zap".to_owned(),
        name: "Second".to_owned(),
    };
    server.set_shown(Shown::Module(second));
    assert_eq!(instances(&server, "src/spare.zap"), ["two"]);
    assert_eq!(instances(&server, "src/main.zap"), ["r[0]"]);
}

#[test]
fn a_context_that_is_set_goes_before_the_one_the_editor_shows() {
    let (mut server, _) = with_contexts(Some("Series"));
    assert_eq!(instances(&server, "src/main.zap").len(), 3);
    assert!(server.set_shown(Shown::Context("Default".to_owned())).is_empty());
    assert_eq!(instances(&server, "src/main.zap").len(), 3);

    let configure = |settings: serde_json::Value| {
        let params = DidChangeConfigurationParams { settings };
        Notification::new(DidChangeConfiguration::METHOD.to_owned(), params)
    };
    // Without it the editor's counts.
    let out = server.handle_notification(configure(serde_json::json!({"zap": {"context": null}})));
    assert!(!out.is_empty());
    assert_eq!(instances(&server, "src/main.zap"), ["r[0]"]);

    let out = server.handle_notification(configure(serde_json::json!({"zap": {"context": "Pilot"}})));
    let told = diagnostics(&out);
    let codes = |path: &str| -> Vec<String> {
        let of = told.iter().find(|d| d.uri.as_str().ends_with(path)).unwrap();
        let codes = of.diagnostics.iter().filter_map(|d| match &d.code {
            Some(lsp_types::NumberOrString::String(code)) => Some(code.clone()),
            _ => None,
        });
        codes.collect()
    };
    assert!(
        codes("main.zap").contains(&"project.unknown_context".to_owned()),
        "{told:#?}"
    );
    assert!(
        !codes("spare.zap").contains(&"project.unknown_context".to_owned()),
        "{told:#?}"
    );
}

#[test]
fn a_new_day_publishes_the_waivers_that_expired() {
    let main = "use std::electrical::Net\nuse std::design::waive\n\nmodule Main {\n  port a: Net\n  \
                waive(\"erc.single_pin\", at: a, because: \"later\", until: 2027-03-01)\n}\n";
    let manifest = "[package]\nname = \"p\"\n";
    let files = [("src/main.zap", main), ("zap.toml", manifest)];
    let files = files.map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()));
    let last = zap_base::world::Date::new(2027, 3, 1).unwrap();
    let std = zap_lang::project::stdlib::embedded();
    let workspace = Workspace::with_std("file:///proj", files, std, None)
        .unwrap()
        .with_date(zap_build::date::SessionDate::Current(last));
    let mut server = Server::new(workspace);
    let open = DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(
            uri("file:///proj/src/main.zap"),
            "zap".to_owned(),
            1,
            main.to_owned(),
        ),
    };
    let expired = |out: &[Notification]| {
        let published = diagnostics(out);
        let mut codes = published
            .iter()
            .flat_map(|p| &p.diagnostics)
            .map(|d| d.code.clone());
        codes.any(|c| c == Some(lsp_types::NumberOrString::String("waive.expired".to_owned())))
    };
    let out = server.handle_notification(Notification::new(DidOpenTextDocument::METHOD.to_owned(), open));
    assert!(!expired(&out), "{out:#?}");
    assert!(server.set_time(1_803_945_599).is_empty(), "the same day");
    let out = server.set_time(1_803_945_600);
    assert!(expired(&out), "{out:#?}");
}
