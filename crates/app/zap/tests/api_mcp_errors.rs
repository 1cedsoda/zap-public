// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Every MCP tool with arguments it must refuse: each answers an error (a tool error or a protocol
//! error), nothing changes, and the session keeps answering.

use crate::common;

use rmcp::ServiceExt;
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation, ReadResourceRequestParams,
};
use serde_json::{Value, json};
use zap::api::Session;
use zap::api::mcp::ZapMcp;

#[tokio::test(flavor = "multi_thread")]
async fn every_tool_refuses_bad_arguments_and_the_session_survives() {
    let dir = common::copy_example("mcp-errors");
    let host = common::host(&dir);
    let (server_side, client_side) = tokio::io::duplex(1 << 20);
    let server = ZapMcp::new(Session::Local(host.handle()));
    tokio::spawn(async move {
        let running = server.serve(server_side).await.unwrap();
        let _ = running.waiting().await;
    });
    let client = ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("tester", "1.0"),
    )
    .serve(client_side)
    .await
    .unwrap();

    // `Ok(true)`: a tool error; `Ok(false)`: a normal answer; `Err`: a protocol error.
    let call = |name: &str, arguments: Value| {
        let client = &client;
        let name = name.to_owned();
        async move {
            let mut params = CallToolRequestParams::new(name);
            if let Value::Object(map) = arguments {
                params = params.with_arguments(map);
            }
            client
                .call_tool(params)
                .await
                .map(|r| r.is_error == Some(true))
                .map_err(|e| e.to_string())
        }
    };
    let before = std::fs::read_to_string(dir.join("src/main.zap")).unwrap();
    let refused = [
        ("read_files", json!({"paths": ["src/absent.zap"]})),
        ("read_files", json!({"paths": ["../../etc/passwd"]})),
        ("read_files", json!({"paths": []})),
        ("read_files", json!({})),
        ("read_files", json!({"paths": 42})),
        ("edit_text", json!({"changes": []})),
        ("edit_text", json!({"changes": [{"path": "src/main.zap"}]})),
        (
            "edit_text",
            json!({"changes": [{"path": "src/main.zap", "old_text": "no such text anywhere", "new_text": "x"}]}),
        ),
        (
            "edit_text",
            json!({"changes": [{"path": "src/main.zap", "old_text": "", "new_text": "x"}]}),
        ),
        (
            "edit_text",
            json!({"changes": [{"path": "src/absent.zap", "old_text": "a", "new_text": "b"}]}),
        ),
        (
            "edit_text",
            json!({"changes": [{"path": "zap.lock/select/Main.toml", "text": "garbage"}]}),
        ),
        // Two changes of the same place, and one file both deleted and changed.
        (
            "edit_text",
            json!({"changes": [
                {"path": "src/main.zap", "old_text": "board Main()", "new_text": "board Other()"},
                {"path": "src/main.zap", "old_text": "Main()", "new_text": "Third()"},
            ]}),
        ),
        (
            "edit_text",
            json!({"changes": [
                {"path": "src/main.zap", "old_text": "board Main()", "new_text": "board Other()"},
                {"path": "src/main.zap", "delete": true},
            ]}),
        ),
        ("proposals", json!({"withdraw": 99})),
        ("apply_operation", json!({"operations": [{"op": "teleport"}]})),
        ("apply_operation", json!({"operations": "not a list"})),
        (
            "apply_operation",
            json!({"operations": [{"op": "set_field", "instance": "no_such_part", "field": "value", "value": "1k"}]}),
        ),
        (
            "apply_operation",
            json!({"operations": [{"op": "rename", "path": "Main.no_such", "new_name": "x"}]}),
        ),
        (
            "apply_operation",
            json!({"operations": [{"op": "rename", "path": "Main.r_sda", "new_name": "not a name"}]}),
        ),
        ("run_tool", json!({"id": "query.everything"})),
        (
            "run_tool",
            json!({"id": "query.nets", "arguments": {"what": "everything"}}),
        ),
        ("run_tool", json!({"id": "nets"})),
        ("run_tool", json!({})),
        (
            "run_tool",
            json!({"id": "query.explain", "arguments": {"path": "no_such_part.value"}}),
        ),
        (
            "run_tool",
            json!({"id": "query.explain", "arguments": {"path": ""}}),
        ),
        ("render", json!({"view": "schematic", "sheet": "no_such_block"})),
        ("render", json!({"view": "hologram"})),
        ("findings", json!({"severity": 3})),
        ("findings", json!({"context": "NoSuchContext"})),
        ("ready", json!({"context": "NoSuchContext"})),
        ("run_tool", json!({"id": "command.edit.nothing"})),
        ("run_tool", json!({"id": "command.board.flip"})),
        (
            "run_tool",
            json!({"id": "command.board.flip", "arguments": {"paths": ["no_such_part"]}}),
        ),
        ("no_such_tool", json!({})),
    ];
    for (tool, arguments) in &refused {
        let result = call(tool, arguments.clone()).await;
        assert!(!matches!(result, Ok(false)), "{tool} {arguments} was accepted");
    }
    // Nothing above changed a file or the session; undo and redo with nothing to do refuse or do nothing.
    for tool in ["command.edit.undo", "command.edit.redo"] {
        let _ = call("run_tool", json!({"id": tool})).await;
    }
    let resource = client
        .read_resource(ReadResourceRequestParams::new("zap://files/src/absent.zap"))
        .await;
    assert!(resource.is_err());
    let resource = client
        .read_resource(ReadResourceRequestParams::new("http://example.com/x"))
        .await;
    assert!(resource.is_err());
    assert_eq!(call("get_project", json!({})).await, Ok(false));
    assert_eq!(std::fs::read_to_string(dir.join("src/main.zap")).unwrap(), before);
    assert_eq!(
        call(
            "run_tool",
            json!({"id": "query.instances", "arguments": {"prefix": "no_such"}})
        )
        .await,
        Ok(false)
    );
    assert!(call("findings", json!({"severity": "nonsense"})).await.is_ok());
}
