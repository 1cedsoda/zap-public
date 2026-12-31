// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The three ways of working on the facts: every function of std that states a fact is called in the
//! project `vocabulary`, and the operations of the UI and the MCP tools write that text, byte for byte, into the same
//! project without its facts. Read back, every fact is found again by its identity alone.

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use serde_json::{Value, json};
use zap::api::Session;
use zap::api::mcp::ZapMcp;
use zap::server::{Host, load_dir};
use zap_base::diag::FileId;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design;
use zap_lang::query::world::World as Values;
use zap_lang::{Checked, DefKind, Ty, check};
use zap_protocol::op::{LayoutStatement, ObjectPath, Operation, Side};
use zap_protocol::{Apply, Query, QueryResult, Reply, Request, ServerMessage};
use zap_session::editor::{Editor, ProjectFiles};
use zap_session::ops::{Project, apply_transaction};
use zap_syntax::ast::{Expr, ExprKind, Stmt, StmtKind};

const MAIN: &str = "main.zap";
const FACETS: [(&str, &str); 4] = [
    ("layout", "main.pcb.zap"),
    ("schematic", "main.sch.zap"),
    ("body", "main.mech.zap"),
    ("doc", "main.doc.zap"),
];
/// Functions of facts that no module states: an obligation stands in the body of a meaning, a finding in the code of a
/// check as `keep_apart` does, and `purposes_on` asks for facts stated elsewhere.
const ELSEWHERE: [&str; 4] = ["needs", "finding", "keep_apart", "purposes_on"];

fn vocabulary() -> BTreeMap<String, String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vocabulary");
    load_dir(&dir).unwrap().into_iter().collect()
}

fn checked(files: &BTreeMap<String, String>) -> Checked {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file(path.clone(), text.clone());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), embedded());
    let root = world.resolve(&Root::Project, &VPath::new(MAIN).unwrap()).unwrap();
    check(&world, root, &ProjectLinks::default())
}

/// The functions of std that state facts, by module (`layout::place`).
fn functions(checked: &Checked) -> BTreeSet<String> {
    let program = &checked.program;
    let states = |ty: &Ty| {
        let mut ty = ty;
        while let Ty::List(of) | Ty::Option(of) = ty {
            ty = of;
        }
        let Ty::Struct(def, _) = ty else { return false };
        checked
            .signatures
            .structs
            .get(def)
            .is_some_and(|s| s.fact.is_some())
    };
    let functions = program.def_ids().filter(|d| {
        let def = program.def(*d);
        // The files in directories of std hold the helpers of its land patterns and symbols.
        let depth = program.file(def.file).path.path.components().count();
        def.kind == DefKind::Fn && program.is_std(def.file) && depth == 2
    });
    functions
        .filter(|d| {
            checked
                .signatures
                .functions
                .get(d)
                .is_some_and(|f| states(&f.result))
        })
        .map(|d| {
            format!(
                "{}::{}",
                program.file(program.def(d).file).stem(),
                program.def(d).name
            )
        })
        .collect()
}

/// The call that a statement is, or that its `let` binds.
fn call(stmt: &Stmt) -> Option<(&Expr, &str)> {
    let value = match &stmt.kind {
        StmtKind::Expr(e) => e,
        StmtKind::Let(l) => &l.value,
        _ => return None,
    };
    let ExprKind::Call { callee, .. } = &value.kind else {
        return None;
    };
    Some((value, &callee.as_name()?.name))
}

/// A fact as text: where it stands and what it says.
struct Stated {
    facet: Option<&'static str>,
    module: String,
    function: String,
    text: String,
}

fn stated(files: &BTreeMap<String, String>, functions: &BTreeSet<String>) -> Vec<Stated> {
    let names: BTreeSet<&str> = functions.iter().filter_map(|f| f.split("::").nth(1)).collect();
    let mut out = Vec::new();
    let mut take = |text: &str, stmts: &[Stmt], facet, module: &str| {
        for stmt in stmts {
            if let Some((_, function)) = call(stmt).filter(|(_, f)| names.contains(f)) {
                out.push(Stated {
                    facet,
                    module: module.to_owned(),
                    function: function.to_owned(),
                    text: text[stmt.span.start as usize..stmt.span.end as usize].to_owned(),
                });
            }
        }
    };
    let parse = |text: &str| zap_syntax::parse(FileId(0), text).ast();
    for stmt in &parse(&files[MAIN]).stmts {
        if let StmtKind::Module(module) = &stmt.kind {
            take(&files[MAIN], module.body.stmts(), None, &module.name.name);
        }
    }
    for (facet, file) in FACETS {
        take(&files[file], &parse(&files[file]).stmts, Some(facet), "Main");
    }
    out
}

/// The project without its facts.
fn blank(files: &BTreeMap<String, String>, facts: &[Stated]) -> BTreeMap<String, String> {
    let said: BTreeSet<&str> = facts.iter().map(|f| f.text.as_str()).collect();
    let circuit = files[MAIN].lines().filter(|l| !said.contains(l.trim()));
    let circuit: String = circuit.map(|l| format!("{l}\n")).collect();
    BTreeMap::from([
        ("zap.toml".to_owned(), files["zap.toml"].clone()),
        (MAIN.to_owned(), zap_syntax::format::format(&circuit).unwrap()),
    ])
}

fn blank_project(name: &str) -> (PathBuf, Host, Vec<Stated>) {
    let files = vocabulary();
    let facts = stated(&files, &functions(&checked(&files)));
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for (path, text) in blank(&files, &facts) {
        fs::write(dir.join(path), text).unwrap();
    }
    let editor = Editor::open(ProjectFiles {
        name: "vocabulary".to_owned(),
        root: MAIN.to_owned(),
        files: load_dir(&dir).unwrap(),
        std: embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    let host = Host::start(editor, Some(dir.clone()));
    (dir, host, facts)
}

#[track_caller]
fn assert_same_as_text(dir: &Path, way: &str) {
    let got: BTreeMap<String, String> = load_dir(dir).unwrap().into_iter().collect();
    for (file, want) in vocabulary() {
        let got = got.get(&file).map_or("", String::as_str);
        assert!(got == want, "{way}: {file} differs from the text way:\n{got}");
    }
}

/// What the UI sends for a fact: the operation of the gesture where there is one.
fn by_hand(fact: &Stated) -> Operation {
    const MM: i64 = 1_000_000;
    let path = ObjectPath::parse;
    match (fact.facet, fact.function.as_str(), fact.text.as_str()) {
        (Some("layout"), "place", "place(r, at: (10mm, 0mm), rot: 90deg)") => Operation::SetPlacement {
            instance: path("Main.r"),
            x_nm: 10 * MM,
            y_nm: 0,
            rot_udeg: 90 * MM,
            side: Side::Top,
            locked: false,
        },
        (Some("schematic"), "place", _) => Operation::SetSymbolPlacement {
            instance: path("Main.r"),
            x_nm: 20 * MM,
            y_nm: 40 * MM,
            rot_udeg: Some(270 * MM),
            mirror: false,
        },
        (_, "label", _) => Operation::SetLabel {
            in_component: None,
            target: "gnd".to_owned(),
            style: "ground".to_owned(),
        },
        (_, "wire", _) => Operation::SetWire {
            in_component: None,
            a: "r.b".to_owned(),
            b: "c.a".to_owned(),
            via_nm: vec![(20 * MM, 30 * MM)],
        },
        (_, "note", _) => Operation::AddNote {
            anchor: path("Main.r"),
            text: "check the value after the first prototype".to_owned(),
        },
        (_, "todo", _) => Operation::AddTodo {
            anchor: path("Main.a"),
            assignee: "charlie".to_owned(),
            due: Some("2099-01-15".to_owned()),
            text: "measure the inrush current".to_owned(),
        },
        (_, "zone" | "near" | "dist" | "align" | "board_outline", text) => Operation::SetLayout {
            in_component: None,
            replace: None,
            statement: LayoutStatement::Text(text.to_owned()),
        },
        _ => Operation::SetFact {
            in_component: Some(fact.module.clone()),
            facet: fact.facet.map(str::to_owned),
            statement: fact.text.clone(),
        },
    }
}

/// The same as an agent says it.
fn by_agent(fact: &Stated) -> Value {
    match (fact.facet, fact.function.as_str(), fact.text.as_str()) {
        (Some("layout"), "place", "place(r, at: (10mm, 0mm), rot: 90deg)") => {
            json!({"op": "place", "instance": "r", "x_mm": "10", "y_mm": "0", "rotation_deg": "90"})
        }
        (Some("schematic"), "place", _) => {
            json!({"op": "place_symbol", "instance": "r", "x_mm": "20", "y_mm": "40", "rotation_deg": "270"})
        }
        (_, "label", _) => json!({"op": "label", "target": "gnd", "style": "ground"}),
        (_, "wire", _) => json!({"op": "wire", "a": "r.b", "b": "c.a", "via_mm": [["20", "30"]]}),
        (_, "note", _) => {
            json!({"op": "add_note", "anchor": "r", "text": "check the value after the first prototype"})
        }
        (_, "todo", _) => json!({"op": "add_todo", "anchor": "a", "assignee": "charlie", "due": "2099-01-15",
            "text": "measure the inrush current"}),
        _ => {
            json!({"op": "set_fact", "statement": fact.text, "facet": fact.facet, "in_component": fact.module})
        }
    }
}

#[test]
fn the_text_states_every_fact_of_std() {
    let files = vocabulary();
    let checked = checked(&files);
    let functions = functions(&checked);
    assert!(functions.len() > 70, "{functions:?}");
    let mut missing: Vec<&String> = Vec::new();
    let facts = stated(&files, &functions);
    for function in &functions {
        let (module, name) = function.split_once("::").unwrap();
        // `place` and `style` are one function each of several facets.
        let facet = match module {
            "layout" | "schematic" => Some(module),
            "mech" => Some("body"),
            _ => None,
        };
        let is_here =
            |f: &Stated| f.function == name && (f.facet.is_none() || facet.is_none() || f.facet == facet);
        if !ELSEWHERE.contains(&name) && !facts.iter().any(is_here) {
            missing.push(function);
        }
    }
    assert!(missing.is_empty(), "not in vocabulary: {missing:?}");
    for (path, text) in files.iter().filter(|(p, _)| p.ends_with(".zap")) {
        assert_eq!(
            zap_syntax::format::format(text).as_ref(),
            Some(text),
            "{path} is not canonical"
        );
    }
    let w = Values::new(&checked);
    let design = design::build(&w).unwrap();
    let lowered = zap_lang::facts::lower(&w, &design, &zap_geom::footprint::Options::default(), None);
    let found: Vec<_> = checked.diagnostics.iter().chain(&lowered.diagnostics).collect();
    assert_eq!(found, Vec::<&_>::new());
}

#[test]
fn by_hand_the_operations_write_the_text() {
    let (dir, host, facts) = blank_project("vocabulary-hand");
    let mut ada = common::Person::new(&host);
    let ops = facts.iter().map(by_hand).collect();
    match ada.ask(Request::Apply(Apply::new(ops))) {
        ServerMessage::Reply {
            reply: Reply::Done { .. },
            ..
        } => {}
        other => panic!("refused: {other:?}"),
    }
    assert_same_as_text(&dir, "hand");
}

#[tokio::test(flavor = "multi_thread")]
async fn by_agent_the_mcp_tools_write_the_text() {
    let (dir, host, facts) = blank_project("vocabulary-agent");
    let mut ada = common::Person::new(&host);
    let (server_side, client_side) = tokio::io::duplex(1 << 20);
    let mcp_server = ZapMcp::new(Session::Local(host.handle()));
    tokio::spawn(async move {
        let running = mcp_server.serve(server_side).await.unwrap();
        let _ = running.waiting().await;
    });
    let client = ClientConfig::new(ClientCapabilities::default(), Implementation::new("agent", "1.0"))
        .serve(client_side)
        .await
        .unwrap();
    let operations: Vec<Value> = facts.iter().map(by_agent).collect();
    let arguments = json!({"operations": operations}).as_object().unwrap().clone();
    let result = client
        .call_tool(CallToolRequestParams::new("apply_operation").with_arguments(arguments))
        .await
        .unwrap();
    let text: Vec<String> = result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect();
    let text = text.join("\n");
    assert_ne!(result.is_error, Some(true), "{text}");
    ada.accept(&serde_json::from_str(&text).unwrap());
    assert_same_as_text(&dir, "agent");
}

/// Every fact is found by its identity: its arguments said again change nothing, and all removed leave the project
/// without facts.
#[test]
fn a_fact_is_written_back_by_its_identity() {
    let files = vocabulary();
    let checked = checked(&files);
    let functions = functions(&checked);
    let w = Values::new(&checked);
    let design = design::build(&w).unwrap();
    let mut project = files.clone();
    project.extend(embedded().into_iter().map(|(p, t)| (format!("std/{p}"), t)));
    let project: Vec<(&str, &str)> = project.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let project = Project::from_files(&project, MAIN).unwrap();

    let main = design.instances.iter().find(|i| i.path.is_root()).unwrap();
    let mut removals = Vec::new();
    for fact in main.fragment.facts.iter().filter(|f| f.by.is_none()) {
        let span = fact.loc.span(&checked.program);
        let file = &checked.program.file(fact.loc.file);
        let parsed = zap_syntax::parse(FileId(0), &file.text).ast();
        let bodies = parsed.stmts.iter().flat_map(|s| match &s.kind {
            StmtKind::Module(m) => m.body.stmts(),
            _ => std::slice::from_ref(s),
        });
        let around = |s: &&Stmt| s.span.start <= span.start && span.end <= s.span.end;
        let stmt = bodies.into_iter().find(around).unwrap();
        let (value, _) = call(stmt).unwrap();
        let ExprKind::Call { args, .. } = &value.kind else {
            unreachable!()
        };
        let id = format!(
            "{}::{}",
            fact.facet,
            fact.identity.to_string().trim_start_matches('#')
        );
        let remove = Operation::RemoveFact {
            in_component: None,
            fact: id.clone(),
        };
        // The meanings of a net need parts, which the statement of the net does not say itself.
        if fact.identity.to_string().starts_with("#needs@") {
            let refusal = apply_transaction(&project, &[remove]).unwrap_err();
            assert_eq!(
                refusal.code.as_str(),
                "ops.read_only",
                "{id}: {}",
                refusal.message
            );
            continue;
        }
        for arg in args {
            let Some(name) = &arg.name else { continue };
            let text = &file.text[arg.value.span.start as usize..arg.value.span.end as usize];
            let op = Operation::SetFactArgument {
                in_component: None,
                fact: id.clone(),
                param: name.name.clone(),
                value_text: Some(text.to_owned()),
            };
            let edits = apply_transaction(&project, &[op]).unwrap_or_else(|d| panic!("{id}: {}", d.message));
            assert!(
                edits.files.is_empty(),
                "{id}: `{}: {text}` said again writes {edits:?}",
                name.name
            );
        }
        removals.push(remove);
    }
    let facts = stated(&files, &functions);
    assert_eq!(
        removals.len(),
        facts.iter().filter(|f| f.module == "Main").count()
    );
    // What refers to a track goes with it, so the last goes first.
    removals.reverse();
    let edits = apply_transaction(&project, &removals).unwrap_or_else(|d| panic!("{}", d.message));
    let left = project.with_edits(&edits).unwrap();
    for (_, file) in FACETS {
        assert_eq!(
            left.text(&VPath::new(file).unwrap()).unwrap_or_default().trim(),
            "",
            "{file}"
        );
    }
}

/// What the layout panel shows as the text of a statement names it for the operations that change it.
#[test]
fn a_statement_of_the_layout_is_edited_by_the_text_the_editor_shows() {
    let (dir, host, facts) = blank_project("vocabulary-panel");
    let mut ada = common::Person::new(&host);
    let done = |ada: &mut common::Person, ops: Vec<Operation>| match ada.ask(Request::Apply(Apply::new(ops)))
    {
        ServerMessage::Reply {
            reply: Reply::Done { .. },
            ..
        } => {}
        other => panic!("refused: {other:?}"),
    };
    let named = ["let dp", "near(c", "zone(", "dist(", "board_outline("];
    let ops: Vec<Operation> = facts
        .iter()
        .filter(|f| f.facet == Some("layout") && named.iter().any(|n| f.text.starts_with(n)))
        .map(by_hand)
        .collect();
    assert_eq!(ops.len(), named.len());
    done(&mut ada, ops);
    let before = fs::read_to_string(dir.join("main.pcb.zap")).unwrap();
    let query = |ada: &mut common::Person, query: Query| match ada.ask(Request::Query(query)) {
        ServerMessage::Answer { answer, .. } => answer.result,
        other => panic!("no answer: {other:?}"),
    };
    let QueryResult::Layout(shown) = query(&mut ada, Query::Layout) else {
        panic!("no layout");
    };
    let texts: Vec<&str> = shown.statements.iter().map(|s| s.text.as_str()).collect();
    for want in [
        "near(c, r, max: 6mm)",
        "dist(t[0], t[1], eq: 5mm)",
        "zone(gnd, on: top)",
        "board_outline(rect(60mm, 40mm), radius: 1mm)",
    ] {
        assert!(texts.contains(&want), "{want} in {texts:?}");
    }
    assert_eq!(shown.tracks[0].name, "dp");

    let near = shown
        .statements
        .iter()
        .find(|s| s.text.starts_with("near("))
        .unwrap();
    assert_eq!(near.value_nm, Some(6_000_000));
    done(
        &mut ada,
        vec![Operation::SetLayout {
            in_component: None,
            replace: Some(near.text.clone()),
            statement: LayoutStatement::Text(zap_syntax::layout::with_length(&near.text, 4_000_000).unwrap()),
        }],
    );
    let after = fs::read_to_string(dir.join("main.pcb.zap")).unwrap();
    assert_eq!(after, before.replace("max: 6mm", "max: 4mm"));
    done(
        &mut ada,
        vec![Operation::RemoveLayout {
            in_component: None,
            statement: "near(c, r, max: 4mm)".to_owned(),
        }],
    );
    let gone = fs::read_to_string(dir.join("main.pcb.zap")).unwrap();
    assert_eq!(gone, before.replace("near(c, r, max: 6mm)\n", ""));
    ada.undo();
    ada.undo();
    assert_eq!(fs::read_to_string(dir.join("main.pcb.zap")).unwrap(), before);

    // What the palette offers.
    let args = [("words", "resistor"), ("what", "part")];
    let args = args.map(|(name, text)| (name.to_owned(), text.into())).into();
    let QueryResult::Parts(found) = query(&mut ada, Query::read("parts", &args).unwrap()) else {
        panic!("no parts");
    };
    let mut paths = found.hits.iter().filter_map(|hit| hit.import.as_deref());
    assert!(paths.any(|path| path == "std::passive::Resistor"), "{found:?}");
}
