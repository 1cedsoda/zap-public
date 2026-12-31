// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Every entry of the two registries by each of the three ways into one running server: the command line, MCP and the
//! protocol (docs 20, @queryregistry and @commandregistry). [`query_args`] and [`command_args`] name every entry, so an
//! entry without arguments here fails the test.
//!
//! The query `model` needs Open CASCADE: `export ZAP_OCCT=$(tools/occt.sh)`.

use crate::common;

use common::Raw;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use rmcp::service::{RoleClient, RunningService, ServiceExt};
use serde_json::{Value, json};
use zap::api::mcp::ZapMcp;
use zap::api::{Session, registry};
use zap_geom::cad::conformance;
use zap_protocol::command::Invoke;
use zap_protocol::query::QUERIES;
use zap_protocol::registry::Args;
use zap_protocol::{CommandId, Hello, ParticipantKind, Query, Reply, Request, Role, ServerMessage};

/// With one space too many: there is something to format.
const CHAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::package::*

module Main() {
  port vin: Net
  port gnd: Net
  net mid: Net

  let r1 = Resistor(value: 10kΩ ± 1%, package:  Chip(I0402)) { a: vin, b: mid }
  let r2 = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: mid }
  let r3 = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: r2.b, b: gnd }
  let r4 = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: vin }
}
";

const CHAIN_BOARD: &str = "place(r1, at: (0mm, 0mm))
place(r2, at: (10mm, 4mm))
near(r3, r2.b, max: 4mm)
let link = track([r1.b, r2.a], width: 0.2mm)
";

const DIVIDER: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main {
  net vin
  net mid
  net gnd
  let r1 = Resistor(value: 10kΩ ± 1%) { a: vin, b: mid }
  let r2 = Resistor(value: 10kΩ ± 1%) { a: mid, b: gnd }
}
";

/// A part of the project's own, which may say what it looks like.
const PLUG: &str = "use std::electrical::Net
use std::package::Package

component Plug(package: Package = PinHeader { n: 2 }) {
  port a: Net
  port b: Net
}
";

const PLUG_BOARD: &str = "use std::electrical::Net
use ./plug::Plug

module Main() {
  net x
  net y
  let r1 = Plug() { a: x, b: y }
}
";
/// A ring of 20 mm with a hole of 10 mm.
const LOGO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
<path fill-rule="evenodd" d="M0 0H20V20H0Z M5 5H15V15H5Z"/></svg>
"#;
const NOTE: &str = "= Notes\n\nThis and that.\n";

/// Arguments every query answers with on the project of [`DIVIDER`].
fn query_args(name: &str) -> Value {
    match name {
        "instances" | "nets" | "fields" => json!({"prefix": "r1"}),
        "similar" => json!({"like": "r1", "params": ["value=10kΩ"], "param": "value"}),
        "part" => json!({"source": "std", "id": "std::passive::Resistor"}),
        "explain" => json!({"path": "r1.value"}),
        "inspect" => json!({"path": "r1", "language": "zh"}),
        "headlines" => json!({"codes": ["erc.no_driver"], "language": "zh"}),
        "obligations" | "contexts" | "netlist" | "bom" | "positions" | "layout" | "manifest_schema" => {
            json!({})
        }
        "findings" => json!({"severity": "hint", "rendered": true}),
        "where_used" => json!({"part": "Resistor"}),
        "parts" => json!({"words": "resistor", "what": "part", "source": "std", "limit": 3}),
        "route" => json!({"from": "r1.b", "to": "r2.a", "layer": "top"}),
        "route_drag" => json!({"tool": "route", "from": ["r1.b"], "to": "r2.a", "layer": "top"}),
        "tokens" => json!({"path": "src/main.zap"}),
        "document" | "document_pdf" => json!({"path": "docs/note.typ"}),
        "document_page" => json!({"path": "docs/note.typ", "page": 1, "width": 200}),
        "document_place" => json!({"path": "docs/note.typ", "page": 1, "x_um": 30_000, "y_um": 28_000}),
        "tests" => json!({"probes": ["mid"]}),
        "quote" | "ready" | "solve" | "swaps" => json!({}),

        "currents" => json!({"net": "vin", "map": true}),
        "diff" => json!({"from": "HEAD"}),
        "revisions" => json!({"count": 5}),
        "model" => json!({"path": "models/header.step", "on": "r1"}),
        "drawing" => {
            json!({"path": "assets/logo.svg", "fit_width_nm": 6_000_000, "fit_height_nm": 6_000_000})
        }
        "provenance" => json!({"sheet": "", "name": "r1"}),
        "made_by" => json!({"file": "src/main.zap", "byte": 100}),
        "sources" => json!({"sheet": ""}),
        _ => panic!("give the query `{name}` arguments here"),
    }
}

/// Arguments with which every command does something on the project of [`DIVIDER`].
fn command_args(command: CommandId) -> Value {
    let screen = || json!({"to": "ada"});
    match command {
        CommandId::Check | CommandId::RunTests | CommandId::Undo | CommandId::Redo => json!({}),
        CommandId::InsertPart => {
            json!({"component": "std::passive::Resistor", "name": "r_new", "value": "1kΩ ± 1%"})
        }
        CommandId::AddPort | CommandId::AddNet => json!({"name": "extra"}),
        CommandId::AddCheck => json!({"condition": "r1.value <= 20kΩ"}),
        CommandId::RotateSelection
        | CommandId::MirrorSelection
        | CommandId::FlipSide
        | CommandId::RotateParts
        | CommandId::ToggleLock => json!({"paths": ["r1"]}),
        CommandId::DeleteSelection => json!({"paths": ["r2"]}),
        CommandId::Rename => json!({"path": "r1", "name": "r_first"}),
        CommandId::NameNet => json!({"net": "r2.b", "name": "low"}),
        CommandId::JoinNets => json!({"net": "r2.b", "with": "mid"}),
        CommandId::LabelNet => json!({"net": "mid", "style": "output"}),
        CommandId::FindSimilar => json!({"like": "r1", "param": "value"}),
        CommandId::EditParts => json!({"paths": ["r1", "r2"], "param": "value", "value": "22kΩ ± 1%"}),
        CommandId::SymbolStyle => json!({"style": "iec"}),
        CommandId::SetOrder => json!({"fab": "JlcpcbStandard2L", "quantity": 5}),
        CommandId::Solve => json!({"of": "board"}),
        CommandId::FetchOffers => json!({}),
        CommandId::ChoosePart => json!({"path": "r1", "to": "ada"}),
        CommandId::AlignX | CommandId::AlignY | CommandId::Row | CommandId::Column => {
            json!({"paths": ["r1", "r2"]})
        }
        CommandId::NoConnect => json!({"pin": "r4.b"}),
        CommandId::ExpandBlock => json!({"path": "x", "on": true}),
        CommandId::RemoveTracks => json!({"net": "mid"}),
        CommandId::FormatFile => json!({"path": "src/main.zap"}),
        CommandId::ActiveLayer => json!({"layer": "bottom", "to": "ada"}),
        CommandId::GoToCopper => json!({"net": "mid", "to": "ada"}),
        CommandId::RouteMode => json!({"mode": "hug", "to": "ada"}),
        CommandId::RouteWidth => json!({"width": "0.3mm", "to": "ada"}),
        CommandId::ViaSize => json!({"size": "0.6mm 0.3mm", "to": "ada"}),
        CommandId::TuneLength => json!({"length": "42mm", "to": "ada"}),
        CommandId::TuneTolerance => json!({"tolerance": "0.1mm", "to": "ada"}),
        CommandId::TuneShape => json!({"shape": "trombone", "to": "ada"}),
        CommandId::LookFrom => json!({"side": "front", "to": "ada"}),
        CommandId::Section => json!({"axis": "x", "percent": 40, "to": "ada"}),
        CommandId::Explode => json!({"percent": 50, "to": "ada"}),
        CommandId::GridStep | CommandId::SnapStep => json!({"step": "0.5mm", "to": "ada"}),
        CommandId::Toggle3d | CommandId::ToggleGrid | CommandId::FollowFocus | CommandId::FlipBend => {
            json!({"on": true, "to": "ada"})
        }
        CommandId::GenerateDocumentation => json!({"template": "review"}),
        CommandId::AddPart => json!({"source": "kicad", "id": "Regulator_Linear:AP2112K-3.3"}),
        CommandId::ExportFab => json!({}),
        CommandId::RouteNetAuto => json!({"net": "mid", "width": "0.2mm", "clearance": "0.15mm"}),
        CommandId::RemoveConstraints => json!({"path": "r3"}),
        CommandId::MoveToModule => json!({"path": "ch[0]"}),
        CommandId::SwapPins => json!({"path": "j", "a": "pin[0]", "b": "pin[1]"}),
        CommandId::SetOutline => json!({"size": "40mm 30mm 1mm"}),
        CommandId::SetModel => {
            json!({"path": "r1", "file": "models/header.step", "at": "0 0 1.5", "turn": "90 0 0"})
        }
        CommandId::ImportDrawing => json!({
            "path": "assets/logo.svg", "as": "silkscreen", "fit": "6mm 6mm", "at": "10mm 4mm", "name": "logo",
        }),
        CommandId::ImportBoard => json!({"data": "PHgvPg==", "name": "case.idx"}),
        CommandId::OpenFile => json!({"path": "src/main.zap", "to": "ada"}),
        CommandId::FocusSelection => json!({"path": "r1", "to": "ada"}),
        CommandId::ShowContext => json!({"name": "Default", "to": "ada"}),
        CommandId::SingleLayer => json!({"on": true, "to": "ada"}),
        CommandId::ShowLayers => json!({"layers": ["L1"], "to": "ada"}),
        CommandId::LayerSet | CommandId::SaveLayerSet | CommandId::RemoveLayerSet => {
            json!({"name": "Front", "to": "ada"})
        }
        CommandId::ShowDesignators => json!({"role": "assembly", "to": "ada"}),
        CommandId::ShowSchematic => json!({"sheet": "", "to": "ada"}),
        CommandId::Probe => json!({"net": "mid", "on": true, "to": "ada"}),
        CommandId::Waves => json!({"run": 1, "to": "ada"}),
        CommandId::WireTool
        | CommandId::SelectTool
        | CommandId::MeasureTool
        | CommandId::RouteTool
        | CommandId::MultiRouteTool
        | CommandId::DragTool
        | CommandId::TuneTool
        | CommandId::GlossTool
        | CommandId::SwitchLayer
        | CommandId::NextTrack
        | CommandId::PreviousTrack
        | CommandId::NextNet
        | CommandId::PreviousNet
        | CommandId::NextPad
        | CommandId::PreviousPad
        | CommandId::ZoneTool
        | CommandId::NearTool
        | CommandId::PreviousModel
        | CommandId::NextModel
        | CommandId::CopperByLayer
        | CommandId::CopperByNet
        | CommandId::CopperMixed
        | CommandId::EndFocus
        | CommandId::GoToView
        | CommandId::ShowBoard
        | CommandId::ShowCode
        | CommandId::Fit
        | CommandId::GridStyle
        | CommandId::RulerUnit
        | CommandId::ClearGuides
        | CommandId::ToggleTheme
        | CommandId::SwitchLanguage
        | CommandId::ToggleLeft
        | CommandId::ToggleRight
        | CommandId::PanelProject
        | CommandId::PanelOutline
        | CommandId::PanelSearch
        | CommandId::PanelLibrary
        | CommandId::PanelInspector
        | CommandId::PanelFindings
        | CommandId::PanelLayers
        | CommandId::PanelSession
        | CommandId::PanelQuote
        | CommandId::PanelReady
        | CommandId::PanelCurrent
        | CommandId::PanelTests
        | CommandId::ClearProbes
        | CommandId::SplitRight
        | CommandId::SplitDown
        | CommandId::CloseTab
        | CommandId::CodeBeside
        | CommandId::SwitchRenderer
        | CommandId::RendererBeside
        | CommandId::GoToSource
        | CommandId::FindingsTable
        | CommandId::MergeConflicts
        | CommandId::Compare
        | CommandId::WasmModules
        | CommandId::NextRegion
        | CommandId::PrevRegion
        | CommandId::OpenPalette => screen(),
    }
}

fn args_of(args: &Value) -> Args {
    serde_json::from_value(args.clone()).unwrap()
}

type Mcp = RunningService<RoleClient, ClientConfig>;

/// A project, `zap edit` on it, and a participant for each way in.
struct World {
    dir: PathBuf,
    /// Who opens the project's address: the owner.
    url: String,
    mcp: Mcp,
    raw: Raw,
    _server: common::Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Cli,
    Mcp,
    Protocol,
}

const WAYS: [Way; 3] = [Way::Cli, Way::Mcp, Way::Protocol];

/// The project with a model to lay on a part.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = common::project(name, files);
    let header = conformance::cases()
        .into_iter()
        .find(|c| c.name == "header_inch")
        .unwrap();
    fs::create_dir_all(dir.join("models")).unwrap();
    fs::write(dir.join("models/header.step"), header.step).unwrap();
    dir
}

fn zap(dir: &Path, args: &[String]) -> Result<String, String> {
    let run = common::zap(dir, args);
    match run.code {
        0 => Ok(run.out),
        _ => Err(run.err),
    }
}

/// `zap q nets --prefix r1 --json`.
fn command_line(registry: &str, name: &str, args: &Value) -> Vec<String> {
    let mut line = vec![registry.to_owned(), name.to_owned(), "--json".to_owned()];
    for (name, value) in args.as_object().unwrap() {
        match value {
            Value::Bool(false) => {}
            Value::Bool(true) => line.push(format!("--{name}")),
            Value::Array(items) => {
                let items: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
                line.extend([format!("--{name}"), items.join(",")]);
            }
            Value::String(text) => line.extend([format!("--{name}"), text.clone()]),
            other => line.extend([format!("--{name}"), other.to_string()]),
        }
    }
    line
}

impl World {
    async fn new(name: &str, files: &[(&str, &str)]) -> World {
        let dir = project(name, files);
        common::repository(&dir);
        let server = common::serve(&dir);
        let running = zap::server::running(&dir).unwrap();
        let ws = |token: &str| format!("ws://{}/session?token={token}", running.address);
        let owner = running.token.clone().unwrap();
        // A person's program: what an agent changes would wait for a person, and an agent has nothing to undo.
        let mut issued = ureq::post(format!("http://{}/api/participants", running.address))
            .header("authorization", format!("Bearer {owner}"))
            .header("content-type", "application/json")
            .send(json!({"name": "claude", "kind": "human", "level": "write"}).to_string())
            .unwrap();
        let issued: Value = serde_json::from_str(&issued.body_mut().read_to_string().unwrap()).unwrap();
        let session = Session::Remote(ws(issued["token"].as_str().unwrap()));
        let (server_side, client_side) = tokio::io::duplex(1 << 22);
        tokio::spawn(async move {
            let running = ZapMcp::new(session).serve(server_side).await.unwrap();
            let _ = running.waiting().await;
        });
        let mcp = ClientConfig::new(ClientCapabilities::default(), Implementation::new("agent", "1.0"))
            .serve(client_side)
            .await
            .unwrap();
        // Not a person, or the commands for a window would come here.
        let hello = Hello {
            kind: ParticipantKind::Cli,
            ..Hello::new("raw", Role::Writer)
        };
        World {
            raw: Raw::join(&ws(&owner), hello),
            url: ws(&owner),
            dir,
            mcp,
            _server: server,
        }
    }

    async fn tool(&self, id: String, args: &Value) -> Result<Value, String> {
        let call = json!({ "id": id, "arguments": args })
            .as_object()
            .unwrap()
            .clone();
        let params = CallToolRequestParams::new("run_tool").with_arguments(call);
        let result = self.mcp.call_tool(params).await.map_err(|e| e.to_string())?;
        let text: Vec<&str> = result
            .content
            .iter()
            .filter_map(|c| c.as_text().map(|t| t.text.as_str()))
            .collect();
        let text = text.join("\n");
        match result.is_error {
            Some(true) => Err(text),
            _ => Ok(serde_json::from_str(&text).unwrap_or(Value::String(text))),
        }
    }

    async fn query(&mut self, way: Way, name: &str, args: &Value) -> Result<Value, String> {
        match way {
            Way::Cli => {
                let out = zap(&self.dir, &command_line("q", name, args))?;
                serde_json::from_str(&out).map_err(|e| format!("{e}: {out}"))
            }
            Way::Mcp => self.tool(format!("query.{name}"), args).await,
            Way::Protocol => {
                let query = Query::read(name, &args_of(args)).map_err(|e| e.message().to_owned())?;
                match self.raw.ask(Request::Query(query)) {
                    ServerMessage::Answer { answer, .. } => Ok(serde_json::to_value(answer).unwrap()),
                    other => Err(format!("{other:?}")),
                }
            }
        }
    }

    /// The answer once the server has nothing newer to compute for it.
    async fn settled(&mut self, way: Way, name: &str, args: &Value) -> Value {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let answer = self.query(way, name, args).await;
            let answer = answer.unwrap_or_else(|e| panic!("{name} by {way:?}: {e}"));
            if answer["current"] == true {
                return answer["result"].clone();
            }
            assert!(
                Instant::now() < deadline,
                "{name} by {way:?} never settles: {answer}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn command(&mut self, way: Way, id: &str, args: &Value) -> Result<Value, String> {
        match way {
            Way::Cli => {
                let out = zap(&self.dir, &command_line("command", id, args))?;
                serde_json::from_str(&out).map_err(|e| format!("{e}: {out}"))
            }
            Way::Mcp => self.tool(format!("command.{id}"), args).await,
            Way::Protocol => {
                let (command, read) =
                    CommandId::read(id, &args_of(args)).map_err(|e| e.message().to_owned())?;
                match command.spec().invoke {
                    Invoke::Screen => {
                        let mut args = read;
                        let to = args.remove("to").and_then(|t| t.as_str().map(str::to_owned));
                        let request = Request::Command {
                            command: id.to_owned(),
                            args,
                            to,
                        };
                        match self.raw.ask(request) {
                            ServerMessage::Reply {
                                reply: Reply::Done { .. },
                                ..
                            } => Ok(Value::Null),
                            other => Err(format!("{other:?}")),
                        }
                    }
                    Invoke::Query(name) => self.query(way, name, &json!(read)).await,
                    // The change is made of the scene and the texts a client holds: the client core over the protocol.
                    Invoke::Edit => {
                        let hello = Hello {
                            kind: ParticipantKind::Cli,
                            ..Hello::new("core", Role::Writer)
                        };
                        let agent = Session::Remote(self.url.clone()).join_as(hello);
                        let agent = agent.map_err(|e| e.message)?;
                        let outcome = zap::api::agent::lock(&agent).perform(command, &read);
                        outcome
                            .map(|o| serde_json::to_value(o).unwrap())
                            .map_err(|e| format!("{}: {}", e.code, e.message))
                    }
                }
            }
        }
    }

    /// The source files with something in them. The lock is none: the server writes places and numbers by itself.
    fn sources(&self) -> BTreeMap<String, String> {
        let files = zap::server::load_dir(&self.dir).unwrap();
        let files = files
            .into_iter()
            .filter(|(p, t)| p.ends_with(".zap") && !t.is_empty());
        files.collect()
    }

    fn close(self) {
        let dir = self.dir.clone();
        drop(self);
        let _ = fs::remove_dir_all(dir);
    }
}

/// Every query by every way; the three say the same.
async fn every_query(world: &mut World, skip: &[&str]) {
    let mut problems = Vec::new();
    for spec in QUERIES.iter().filter(|q| !skip.contains(&q.name)) {
        let args = query_args(spec.name);
        let mut answers = Vec::new();
        for way in WAYS {
            answers.push(world.settled(way, spec.name, &args).await);
        }
        for (way, answer) in WAYS.iter().zip(&answers) {
            if answer != &answers[0] {
                problems.push(format!(
                    "{} by {way:?}: {answer}\nby Cli: {}",
                    spec.name, answers[0]
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_query_answers_the_same_by_every_way() {
    let files = [
        ("zap.toml", "[package]\nname = \"three\"\n"),
        ("src/main.zap", CHAIN),
        ("src/main.pcb.zap", CHAIN_BOARD),
        ("assets/logo.svg", LOGO),
        ("docs/note.typ", NOTE),
    ];
    let mut world = World::new("registry-queries", &files).await;
    every_query(&mut world, &[]).await;
    for way in WAYS {
        let refused = world.query(way, "nets", &json!({"prefx": "r1"})).await;
        assert!(
            refused.as_ref().is_err_and(|e| e.contains("prefx")),
            "{way:?}: {refused:?}"
        );
    }
    world.close();
}

#[tokio::test(flavor = "multi_thread")]
async fn every_query_answers_on_a_project_in_language_0_4() {
    let files = [
        ("zap.toml", "[package]\nname = \"four\"\n"),
        ("src/main.zap", DIVIDER),
        ("assets/logo.svg", LOGO),
        ("docs/note.typ", NOTE),
    ];
    let mut world = World::new("registry-queries-04", &files).await;
    every_query(&mut world, &["route"]).await;
    let tokens = world.settled(Way::Cli, "tokens", &query_args("tokens")).await;
    assert_ne!(tokens["items"]["tokens"], json!([]), "{tokens}");
    let instances = world.settled(Way::Cli, "instances", &json!({})).await;
    let paths: Vec<&Value> = instances["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["path"])
        .collect();
    assert!(paths.contains(&&json!("r1")), "{instances}");
    world.close();
}

/// Runs a command that changes the sources, then takes it back, does it again and takes it back.
async fn edit_and_undo(world: &mut World, way: Way, command: CommandId, args: &Value) -> Result<(), String> {
    let before = world.sources();
    world.command(way, command.id(), args).await?;
    let after = world.sources();
    if after == before {
        return Err("changed nothing".to_owned());
    }
    for (step, want) in [
        ("edit.undo", &before),
        ("edit.redo", &after),
        ("edit.undo", &before),
    ] {
        let done = world.command(way, step, &json!({})).await;
        done.map_err(|e| format!("{step}: {e}"))?;
        if &world.sources() != want {
            return Err(format!("{step} left {:?}", world.sources()));
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn every_command_runs_by_every_way() {
    let files = [
        ("zap.toml", "[package]\nname = \"three\"\n"),
        ("src/main.zap", CHAIN),
        ("src/main.pcb.zap", CHAIN_BOARD),
    ];
    // Those that take a file have their tests below; a new document and a fab folder are no steps of the history.
    let other = [
        CommandId::SetModel,
        CommandId::SwapPins,
        CommandId::MoveToModule,
        CommandId::GenerateDocumentation,
        CommandId::ExportFab,
        CommandId::AddPart,
        CommandId::ImportDrawing,
        CommandId::ImportBoard,
        CommandId::ExpandBlock,
        CommandId::FetchOffers,
        CommandId::Solve,
    ];
    let commands = CommandId::ALL.into_iter().filter(|c| !other.contains(c));
    every_command(World::new("registry-commands", &files).await, commands).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_block_is_opened_and_closed_by_one_fact_by_every_way() {
    const BLOCK: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Half() {
  port a: Net
  port b: Net
  let r = Resistor(value: 10kΩ ± 1%) { a: a, b: b }
}

module Main() {
  port vin: Net
  port gnd: Net
  net mid
  let x = Half() { a: vin, b: mid }
  let y = Half() { a: mid, b: gnd }
}
";
    const PLACED: &str = "place(x, at: (0mm, 0mm))\nplace(y, at: (40.64mm, 0mm))\n";
    let files = [
        ("zap.toml", "[package]\nname = \"blocks\"\n"),
        ("src/main.zap", BLOCK),
        ("src/main.sch.zap", PLACED),
    ];
    let mut world = World::new("registry-expand", &files).await;
    let command = CommandId::ExpandBlock;
    let id = command.id();
    let before = world.sources();
    for way in WAYS {
        let done = edit_and_undo(&mut world, way, command, &command_args(command)).await;
        assert_eq!(done, Ok(()), "{way:?}");

        world
            .command(way, id, &json!({"path": "x", "on": true}))
            .await
            .unwrap();
        let mut want = before.clone();
        want.insert("src/main.sch.zap".to_owned(), format!("{PLACED}expand(x)\n"));
        assert_eq!(world.sources(), want, "{way:?}: one fact and nothing else");
        // Without `on` it is the other state.
        world.command(way, id, &json!({"path": "x"})).await.unwrap();
        assert_eq!(world.sources(), before, "{way:?}: the fact is gone");

        let refused = world.command(way, id, &json!({"path": "x.r"})).await;
        assert!(refused.is_err(), "{way:?}: a part has no sheet: {refused:?}");
        assert_eq!(world.sources(), before, "{way:?}");
    }
    world.close();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fab_folder_is_made_and_refused_by_every_way() {
    const PAIR: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main {
  net vin
  net mid
  net gnd
  let r1 = Resistor(value: 10kΩ ± 1%, package: Chip(I0603)) { a: vin, b: mid }
  let r2 = Resistor(value: 10kΩ ± 1%, package: Chip(I0603)) { a: mid, b: gnd }
}
";
    const PLACED: &str =
        "place(r1, at: (0mm, 0mm))\nplace(r2, at: (10mm, 0mm))\nboard_outline(fits(all, margin: 1mm))\n";
    let open = [
        ("zap.toml", "[package]\nname = \"pair\"\n"),
        ("src/main.zap", PAIR),
        ("src/main.pcb.zap", PLACED),
    ];
    let mut world = World::new("registry-export-open", &open).await;
    for way in WAYS {
        let refused = world.command(way, "design.export", &json!({})).await;
        let why = refused.expect_err("a net is open");
        assert!(why.contains("session.not_made"), "{way:?}: {why}");
        assert!(!world.dir.join("out").exists(), "{way:?}");
    }
    let hello = Hello {
        kind: ParticipantKind::Agent,
        ..Hello::new("bot", Role::Writer)
    };
    let mut agent = Raw::join(&world.url, hello);
    let refused = agent.ask(Request::Export { with_errors: true });
    assert!(
        format!("{refused:?}").contains("session.human_only"),
        "{refused:?}"
    );
    let args = json!({"with_errors": true});
    for way in WAYS {
        let made = world.command(way, "design.export", &args).await;
        made.unwrap_or_else(|e| panic!("{way:?}: {e}"));
        std::fs::remove_dir_all(world.dir.join("out")).unwrap();
    }

    let routed = format!("{PLACED}route(all, width: 0.25mm)\n");
    let files = [open[0], open[1], ("src/main.pcb.zap", routed.as_str())];
    let mut world = World::new("registry-export", &files).await;
    for way in WAYS {
        let made = world.command(way, "design.export", &json!({})).await;
        let made = made.unwrap_or_else(|e| panic!("{way:?}: {e}"));
        assert!(made.to_string().contains("out/fab"), "{way:?}: {made}");
        assert!(world.dir.join("out/pair-fab.zip").is_file(), "{way:?}");
        std::fs::remove_dir_all(world.dir.join("out")).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn solving_pins_the_copper_by_every_way() {
    let files = [
        ("zap.toml", "[package]\nname = \"three\"\n"),
        ("src/main.zap", CHAIN),
        ("src/main.pcb.zap", CHAIN_BOARD),
    ];
    let mut world = World::new("registry-solve", &files).await;
    let copper = world.dir.join("zap.lock/route/Main.toml");
    let command = CommandId::Solve;
    for way in WAYS {
        assert!(!copper.exists(), "{way:?}: nobody asked for it");
        let shown = world.settled(way, "solve", &json!({})).await;
        assert!(
            shown.to_string().contains("zap.lock/route/Main.toml"),
            "{way:?}: {shown}"
        );
        let done = world.command(way, command.id(), &command_args(command)).await;
        done.unwrap_or_else(|e| panic!("{way:?}: {e}"));
        assert!(copper.exists(), "{way:?}");
        world.command(way, "edit.undo", &json!({})).await.unwrap();
    }
    world.close();
}
/// Of a design that buys nothing no distributor is asked: the file says so, and no network is needed.
#[tokio::test(flavor = "multi_thread")]
async fn fetching_offers_runs_by_every_way() {
    let files = [
        ("zap.toml", "[package]\nname = \"four\"\n"),
        ("src/main.zap", PLUG_BOARD),
        ("src/plug.zap", PLUG),
    ];
    let mut world = World::new("registry-fetch", &files).await;
    let command = CommandId::FetchOffers;
    for way in WAYS {
        let offers = world.dir.join("supply");
        let written = || fs::read_dir(&offers).map_or(0, |files| files.count());
        // The undo of the way before is answered before the writer took its file off the disk.
        for _ in 0..200 {
            if written() == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(written(), 0, "{way:?}");
        let done = world.command(way, command.id(), &command_args(command)).await;
        done.unwrap_or_else(|e| panic!("{way:?}: {e}"));
        assert_eq!(written(), 1, "{way:?}");
        world.command(way, "edit.undo", &json!({})).await.unwrap();
    }
    world.close();
}

#[tokio::test(flavor = "multi_thread")]
async fn setting_a_model_runs_by_every_way() {
    let files = [
        ("zap.toml", "[package]\nname = \"four\"\n"),
        ("src/main.zap", PLUG_BOARD),
        ("src/plug.zap", PLUG),
    ];
    every_command(
        World::new("registry-set-model", &files).await,
        [CommandId::SetModel],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pins_swap_by_every_way() {
    const HEADER: &str = "use std::units::*
use std::electrical::*
use std::connector::PinHeader

module Main {
  net a
  net b
  let j = PinHeader(n: 2) { pin: [a, b] }
  swappable(j.pin)
}
";
    let files = [
        ("zap.toml", "[package]\nname = \"header\"\n"),
        ("src/main.zap", HEADER),
    ];
    let world = World::new("registry-swap-pins", &files).await;
    every_command(world, [CommandId::SwapPins]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_layout_moves_into_its_module_by_every_way() {
    const CHANNELS: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor
use ./channel::Channel

module Main {
  net a
  net b
  let ch: [Channel; 2] = Channel() { a: a, b: b }
}
";
    const CHANNEL: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Channel() {
  port a: Net
  port b: Net
  let r = Resistor(value: 10kΩ ± 1%) { a: a, b: b }
}
";
    let layout = "place(ch, at: [(0mm, 0mm), (20mm, 0mm)])\nplace(ch[0].r, at: (1mm, 2mm))\n";
    let files = [
        ("zap.toml", "[package]\nname = \"channels\"\n"),
        ("src/main.zap", CHANNELS),
        ("src/main.pcb.zap", layout),
        ("src/channel.zap", CHANNEL),
    ];
    let world = World::new("registry-move-to-module", &files).await;
    every_command(world, [CommandId::MoveToModule]).await;
}
async fn every_command(mut world: World, commands: impl IntoIterator<Item = CommandId>) {
    // A second person only watches: one writes at a time.
    let mut window = Raw::join(&world.url, Hello::new("ada", Role::Viewer));
    let mut problems = Vec::new();
    for command in commands {
        let args = command_args(command);
        let id = command.id();
        for way in WAYS {
            let mut problem = |what: String| problems.push(format!("{id} by {way:?}: {what}"));
            match command.spec().invoke {
                Invoke::Query(name) => {
                    let answer = world.command(way, id, &args).await;
                    if !answer.as_ref().is_ok_and(|a| a["result"]["kind"] == name) {
                        problem(format!("{answer:?}"));
                    }
                }
                Invoke::Screen => {
                    if let Err(e) = world.command(way, id, &args).await {
                        problem(e);
                        continue;
                    }
                    let mut want = args.clone();
                    want.as_object_mut().unwrap().remove("to");
                    let (_, told, given) = window.told();
                    if (told.as_str(), &given) != (id, &want) {
                        problem(format!("the window was told {told} {given}"));
                    }
                }
                // These two need a change of the same participant before them, which the arm below gives.
                Invoke::Edit if matches!(command, CommandId::Undo | CommandId::Redo) => {}
                Invoke::Edit => {
                    if let Err(e) = edit_and_undo(&mut world, way, command, &args).await {
                        problem(e);
                    }
                }
            }
        }
    }
    // Pointing at nothing is said to whoever points, not to the window.
    for way in WAYS {
        let args = json!({"path": "r99", "to": "ada"});
        let refused = world.command(way, CommandId::FocusSelection.id(), &args).await;
        if !refused.as_ref().is_err_and(|e| e.contains("r99")) {
            problems.push(format!("a focus on nothing by {way:?}: {refused:?}"));
        }
        let args = json!({"sheet": "r1", "to": "ada"});
        let refused = world.command(way, CommandId::ShowSchematic.id(), &args).await;
        if !refused.as_ref().is_err_and(|e| e.contains("no sheet `r1`")) {
            problems.push(format!("a sheet that is none by {way:?}: {refused:?}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    world.close();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drawing_is_imported_by_every_way_and_from_a_file_elsewhere() {
    let files = [
        ("zap.toml", "[package]\nname = \"four\"\n"),
        ("src/main.zap", DIVIDER),
        ("assets/logo.svg", LOGO),
        ("docs/note.typ", NOTE),
    ];
    let mut world = World::new("registry-drawing", &files).await;
    let command = CommandId::ImportDrawing;
    for way in WAYS {
        let done = edit_and_undo(&mut world, way, command, &command_args(command)).await;
        assert_eq!(done, Ok(()), "{way:?}");
    }

    let elsewhere = project("registry-drawing-elsewhere", &[("Mark.svg", LOGO)]);
    let file = elsewhere.join("Mark.svg").to_string_lossy().into_owned();
    let line = |target: &str| -> Vec<String> {
        let line = ["import", "drawing", &file, "--as", target, "--fit", "6mm 6mm"];
        line.map(str::to_owned).to_vec()
    };
    zap(&world.dir, &line("silkscreen")).unwrap();
    assert_eq!(
        fs::read_to_string(world.dir.join("assets/Mark.svg")).unwrap(),
        LOGO
    );
    // The same file again is not copied again; its shape has another name.
    zap(&world.dir, &line("copper")).unwrap();
    let source = world.sources().into_values().collect::<Vec<_>>().join("\n");
    let call = "import_shape(\"/assets/Mark.svg\", fit: (6mm, 6mm)).painted()";
    for want in [
        format!("let mark_silk = marking(on: silk(top), shape: {call})"),
        format!("let mark_copper = marking(on: top, shape: {call})"),
    ] {
        assert!(source.contains(&want), "{want}\n{source}");
    }
    // A picture is traced; its settings are in the statement.
    let logo = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../io/zap-io/tests/fixtures/drawings/logo.png"
    );
    let picture = [
        "import",
        "drawing",
        logo,
        "--as",
        "silkscreen",
        "--picture_width",
        "12mm",
        "--trace",
        "centerline",
        "--threshold",
        "40",
        "--name",
        "art",
    ];
    zap(&world.dir, &picture.map(str::to_owned)).unwrap();
    assert_eq!(
        fs::read(world.dir.join("assets/logo.png")).unwrap(),
        fs::read(logo).unwrap()
    );
    let source = world.sources().into_values().collect::<Vec<_>>().join("\n");
    let want = "let art = marking(on: silk(top), shape: import_raster(\"/assets/logo.png\", width: 12mm, \
                trace: centerline, threshold: 40%).painted())";
    assert!(source.contains(want), "{source}");
    let refused = zap(
        &world.dir,
        &line("outline")
            .into_iter()
            .chain(["--side".to_owned(), "bottom".to_owned()])
            .collect::<Vec<_>>(),
    );
    assert!(
        refused.as_ref().is_err_and(|e| e.contains("no side")),
        "{refused:?}"
    );
    let _ = fs::remove_dir_all(elsewhere);
    world.close();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_from_mechanical_design_is_proposed_by_every_way() {
    use zap_base::num::{Nm, Point2};
    use zap_geom::mech::exchange::{Contour, Exchange};
    let at = |x: i64, y: i64| Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000));
    let outline = zap_geom::poly::Shape::rect(at(0, 0), at(50, 30)).unwrap();
    let board = Exchange {
        outline: Contour::of(&outline).into_iter().next(),
        ..Exchange::default()
    };
    let case = zap_io::idx::baseline(&board, &zap_io::idx::Options::default());
    let files = [
        ("zap.toml", "[package]\nname = \"four\"\n"),
        ("src/main.zap", PLUG_BOARD),
        (
            "src/main.pcb.zap",
            "place(r1, at: (5mm, 5mm))\nboard_outline(rect(20mm, 20mm))\n",
        ),
        ("src/plug.zap", PLUG),
        ("mech/case.idx", &case),
    ];
    let mut world = World::new("registry-board", &files).await;
    let before = world.sources();
    let id = CommandId::ImportBoard.id();
    for way in WAYS {
        let done = world
            .command(way, id, &json!({"path": "mech/case.idx"}))
            .await
            .unwrap();
        assert!(done["proposal"].is_u64(), "{way:?}: {done}");
    }
    assert_eq!(world.sources(), before);
    assert!(!world.dir.join("mech/board.idx").exists());
    world.close();
}

#[test]
fn a_query_without_a_server_answers_from_the_files_the_same() {
    let files = [
        ("zap.toml", "[package]\nname = \"three\"\n"),
        ("src/main.zap", CHAIN),
        ("src/main.pcb.zap", CHAIN_BOARD),
        ("assets/logo.svg", LOGO),
        ("docs/note.typ", NOTE),
    ];
    let dir = project("registry-cold", &files);
    common::repository(&dir);
    let all = |dir: &Path| -> Vec<(&str, Value)> {
        // What solving changes goes by the pins, which a server writes and a command line does not.
        let specs = QUERIES.iter().filter(|q| !["tokens", "solve"].contains(&q.name));
        let answers = specs.map(|spec| {
            let line = command_line("q", spec.name, &query_args(spec.name));
            let answer = common::until(spec.name, || {
                let out = zap(dir, &line).unwrap_or_else(|e| panic!("{}: {e}", spec.name));
                let answer: Value = serde_json::from_str(&out).unwrap();
                (answer["current"] == true).then_some(answer)
            });
            (spec.name, answer["result"].clone())
        });
        answers.collect()
    };
    let cold = all(&dir);
    let server = common::serve(&dir);
    let attached = all(&dir);
    drop(server);
    for ((name, cold), (_, attached)) in cold.iter().zip(&attached) {
        assert_eq!(cold, attached, "{name}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn names_are_unique_and_every_entry_is_a_tool() {
    let queries: BTreeSet<&str> = QUERIES.iter().map(|q| q.name).collect();
    assert_eq!(queries.len(), QUERIES.len());
    let commands: BTreeSet<&str> = CommandId::ALL.iter().map(|c| c.id()).collect();
    assert_eq!(commands.len(), CommandId::ALL.len());
    for command in CommandId::ALL {
        if let Invoke::Query(name) = command.spec().invoke {
            assert!(queries.contains(name), "{} asks `{name}`", command.id());
        }
    }
    let tools = registry::queries().chain(registry::commands());
    assert_eq!(tools.count(), QUERIES.len() + CommandId::ALL.len());
}

/// The data for Typst documents: each query that needs no argument is a file that says what the query says.
#[test]
fn the_typst_data_set_has_a_file_for_every_query_about_the_design() {
    let dir = project(
        "registry-typst",
        &[
            ("zap.toml", "[package]\nname = \"p\"\n"),
            ("src/main.zap", PLUG_BOARD),
            ("src/plug.zap", PLUG),
        ],
    );
    let line = ["export", "--typst"].map(str::to_owned);
    zap(&dir, &line).unwrap();
    let data = dir.join("out/typst/default");
    let read = |file: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(data.join(file)).unwrap()).unwrap()
    };
    let manifest = read("zap.json");
    assert_eq!(manifest["format"], 1);
    assert_eq!(manifest["project"], "p");
    let queries = manifest["queries"].as_object().unwrap();
    for spec in zap_protocol::query::QUERIES {
        let open = spec.args.iter().any(|a| a.required);
        let wanted = spec.about == zap_protocol::query::About::Design && !open;
        assert_eq!(queries.contains_key(spec.name), wanted, "{}", spec.name);
        if wanted {
            let answer = zap(&dir, &command_line("q", spec.name, &json!({}))).unwrap();
            let answer: Value = serde_json::from_str(&answer).unwrap();
            let file = queries[spec.name].as_str().unwrap();
            assert_eq!(read(file), answer["result"], "{}", spec.name);
        }
    }
    assert!(queries.contains_key("bom") && queries.contains_key("nets"));
    let _ = std::fs::remove_dir_all(dir);
}
