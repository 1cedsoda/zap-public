use serde_json::json;
use zap_protocol::op::Operation;
use zap_protocol::registry::Args;
use zap_protocol::{
    ClientMessage, CommandId, Exchange, FileData, FileState, Request, RequestId, Revision, ServerMessage,
    SessionInfo, Snapshot,
};

use super::perform;
use crate::{Client, Connection, ConnectionError};

#[derive(Debug, Default)]
struct Recorder(Vec<ClientMessage>);

impl Connection for Recorder {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError> {
        self.0.push(message);
        Ok(())
    }
}

/// A client of a project whose root file is `text`.
fn client(text: &str) -> Client<Recorder> {
    let mut client = Client::new(Recorder::default());
    let info: SessionInfo = serde_json::from_value(json!({
        "protocol":10, "project": "p", "root": "src/main.zap", "root_component": "Main",
        "revision": 0, "participants": [],
        "you": { "name": "me", "role": "writer", "color": { "r": 0, "g": 0, "b": 0, "a": 255 }, "presence": {} },
    }))
    .unwrap();
    client.receive(ServerMessage::Welcome {
        id: RequestId(0),
        info: Box::new(info),
    });
    client.receive(ServerMessage::Snapshot {
        id: RequestId(0),
        snapshot: Snapshot {
            revision: Revision(0),
            files: Some(vec![FileState {
                path: "src/main.zap".to_owned(),
                text: text.to_owned(),
            }]),
            ..Snapshot::default()
        },
    });
    client
}

/// What `command` sends for a project whose root file is `text`.
fn sent(text: &str, command: CommandId, args: serde_json::Value) -> Vec<Operation> {
    let mut client = client(text);
    let given: Args = serde_json::from_value(args).unwrap();
    let (command, args) = CommandId::read(command.id(), &given).unwrap();
    perform(&mut client, command, &args).unwrap();
    match &client.connection().0.last().unwrap().request {
        Request::Apply(apply) => apply.ops.clone(),
        other => panic!("{other:?}"),
    }
}

fn import(path: &str) -> Operation {
    Operation::AddImport {
        path: path.to_owned(),
        in_component: None,
    }
}

#[test]
fn the_forms_send_the_operations_of_the_hand_recording() {
    let blank = "use std::units::*\n\nboard Main() {}\n";
    let port = |name: &str| Operation::AddPort {
        name: name.to_owned(),
        type_text: "Net".to_owned(),
        net: false,
        in_component: Some("Main".to_owned()),
    };
    assert_eq!(
        sent(blank, CommandId::AddPort, json!({ "name": " vin " })),
        [import("std::electrical::Net"), port("vin")]
    );
    let with_net = "use std::units::*\nuse std::electrical::Net\n\nboard Main() {\n  port vin: Net\n}\n";
    assert_eq!(
        sent(with_net, CommandId::AddPort, json!({ "name": "vout" })),
        [port("vout")]
    );
    let part = |name: &str, value: Option<&str>| Operation::AddInstance {
        component: "Resistor".to_owned(),
        name: name.to_owned(),
        args: value
            .map(|v| ("value".to_owned(), v.to_owned()))
            .into_iter()
            .collect(),
        in_component: Some("Main".to_owned()),
    };
    let resistor = "std::passive::Resistor";
    assert_eq!(
        sent(
            with_net,
            CommandId::InsertPart,
            json!({ "component": resistor, "name": "r_top", "value": "1kΩ" })
        ),
        [import(resistor), part("r_top", Some("1kΩ"))]
    );
    assert_eq!(
        sent(with_net, CommandId::InsertPart, json!({ "component": resistor })),
        [import(resistor), part("r1", None)]
    );
}

#[test]
fn a_board_is_a_path_or_a_content() {
    let requests = |args: serde_json::Value| {
        let mut client = client(BOARD);
        let args: Args = serde_json::from_value(args).unwrap();
        match perform(&mut client, CommandId::ImportBoard, &args) {
            Ok(_) => Ok(client.connection().0.last().unwrap().request.clone()),
            Err(e) => Err(e.message()),
        }
    };
    let exchange = |name: &str, data: Option<&[u8]>| {
        Ok(Request::Exchange(Exchange {
            name: name.to_owned(),
            data: data.map(|d| FileData(d.to_vec())),
        }))
    };
    assert_eq!(
        requests(json!({"path": "mech/case.idx"})),
        exchange("mech/case.idx", None)
    );
    assert_eq!(
        requests(json!({"data": "PHgvPg==", "name": "case.idx"})),
        exchange("case.idx", Some(b"<x/>"))
    );
    let one = Err("either `path` or `data` names the file".to_owned());
    assert_eq!(requests(json!({})), one);
    assert_eq!(requests(json!({"path": "a.idx", "data": "PHgvPg=="})), one);
    assert_eq!(
        requests(json!({"data": "?"})),
        Err("`data` is no base64".to_owned())
    );
}
const BOARD: &str = "use std::units::*\n\nboard Main() {}\n";

/// The statement `design.import_drawing` writes, with the module and facet it goes into.
fn drawn(args: serde_json::Value) -> (String, String, String) {
    let ops = sent(BOARD, CommandId::ImportDrawing, args);
    match ops.last().unwrap() {
        Operation::SetFact {
            in_component,
            facet,
            statement,
        } => (
            in_component.clone().unwrap(),
            facet.clone().unwrap(),
            statement.clone(),
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_drawing_becomes_the_statement_of_its_target() {
    let statement = |args| {
        let (module, facet, statement) = drawn(args);
        assert_eq!((module.as_str(), facet.as_str()), ("Main", "layout"));
        statement
    };
    assert_eq!(
        statement(json!({"path": "mech/edge.dxf", "as": "outline", "layer": "BOARD", "unit": "1in"})),
        "board_outline(import_shape(\"/mech/edge.dxf\", layer: \"BOARD\", unit: 1inch).closed())"
    );
    // An SVG is drawn as it is painted, a DXF as lines; on the bottom it is read from below.
    assert_eq!(
        statement(
            json!({"path": "assets/My Logo.svg", "as": "silkscreen", "fit": "12mm, 6", "at": "26 31",
            "side": "bottom"})
        ),
        "let my_logo_silk = marking(on: silk(bottom), shape: import_shape(\"/assets/My Logo.svg\", \
         fit: (12mm, 6mm)).painted().mirror(axis: y).translate(by: (26mm, 31mm)))"
    );
    assert_eq!(
        statement(json!({"path": "a.dxf", "as": "silkscreen", "block": "say \"{x}\""})),
        "let a_silk = line(on: silk(top), shape: import_shape(\"/a.dxf\", block: \"say \\\"{{x}}\\\"\"), \
         width: 0.15mm)"
    );
    assert_eq!(
        statement(json!({"path": "a.dxf", "as": "copper", "draw": "closed", "net": "gnd", "name": "pour"})),
        "let pour = copper(gnd, on: top, shape: import_shape(\"/a.dxf\").closed())"
    );
    // A picture is traced, and painted as an SVG is; what does not matter to the way it is traced is not written.
    assert_eq!(
        statement(json!({"path": "assets/logo.PNG", "as": "silkscreen", "picture_width": "15"})),
        "let logo_silk = marking(on: silk(top), shape: import_raster(\"/assets/logo.PNG\", width: 15mm).painted())"
    );
    assert_eq!(
        statement(
            json!({"path": "a.jpg", "as": "copper", "name": "art", "picture_width": "15mm",
            "trace": "centerline", "threshold": 40, "invert": true, "tolerance": "20um", "min_area": "0.05",
            "pitch": "1mm"})
        ),
        "let art = marking(on: top, shape: import_raster(\"/a.jpg\", width: 15mm, trace: centerline, \
         threshold: 40%, invert: true, tolerance: 20um, min_area: 0.05mm2).painted())"
    );
    assert_eq!(
        statement(
            json!({"path": "a.jpeg", "as": "silkscreen", "name": "art", "picture_width": "15mm",
            "trace": "halftone", "threshold": "40", "angle": "30"})
        ),
        "let art = marking(on: silk(top), shape: import_raster(\"/a.jpeg\", width: 15mm, \
         trace: halftone(pitch: 0.5mm, smallest: 0.16mm, angle: 30deg)).painted())"
    );
    let ops = sent(
        BOARD,
        CommandId::ImportDrawing,
        json!({"path": "a.svg", "as": "symbol", "in": "Wave", "width": "0.2mm"}),
    );
    assert_eq!(
        ops,
        [
            import("std::geometry::import_shape"),
            Operation::SetFact {
                in_component: Some("Wave".to_owned()),
                facet: Some("schematic".to_owned()),
                statement: "stroke(import_shape(\"/a.svg\"), width: 0.2mm)".to_owned(),
            }
        ]
    );
}

#[test]
fn a_drawing_says_what_is_wrong_with_its_arguments() {
    let client = Client::new(Recorder::default());
    let refused = |args: serde_json::Value| {
        let args: Args = serde_json::from_value(args).unwrap();
        client.drawing_statement(&args).unwrap_err().message().to_string()
    };
    for (args, want) in [
        (json!({"path": "a.svg", "as": "poster"}), "not `poster`"),
        (
            json!({"path": "a.svg", "as": "outline", "side": "bottom"}),
            "has no side",
        ),
        (
            json!({"path": "a.svg", "as": "silkscreen", "net": "gnd"}),
            "only copper",
        ),
        (
            json!({"path": "a.svg", "as": "copper", "draw": "lines", "net": "gnd"}),
            "is an area",
        ),
        (
            json!({"path": "a.svg", "as": "copper", "unit": "1mm", "fit": "1 1"}),
            "one of the two",
        ),
        (
            json!({"path": "a.svg", "as": "copper", "unit": "wide"}),
            "`wide` is no length",
        ),
        (
            json!({"path": "a.svg", "as": "copper", "at": "1mm"}),
            "`1mm` is no position",
        ),
    ] {
        let got = refused(args);
        assert!(got.contains(want), "{got}\nwant {want}");
    }
}

#[test]
fn the_preview_of_a_drawing_asks_for_what_the_command_imports() {
    let args: Args =
        serde_json::from_value(json!({"path": "a.dxf", "layer": "TOP", "fit": "1in 50mil"})).unwrap();
    let query = |data| serde_json::to_value(crate::drawing::drawing_query(&args, data).unwrap()).unwrap();
    let asked = query(None);
    assert_eq!(
        [
            &asked["path"],
            &asked["layer"],
            &asked["fit_width_nm"],
            &asked["fit_height_nm"]
        ],
        [
            &json!("a.dxf"),
            &json!("TOP"),
            &json!(25_400_000),
            &json!(1_270_000)
        ]
    );
    // A file that is not in the project yet travels itself.
    let asked = query(Some(b"0\nEOF\n".to_vec()));
    assert_eq!(
        (&asked["path"], &asked["data"]),
        (&json!(null), &json!("MApFT0YK"))
    );
}
