//! The MCP server over stdio: JSON-RPC 2.0, one JSON message per line. Only responses go to stdout; logs
//! go to stderr, since anything else on stdout would corrupt the stream.

use crate::ops::{self, Found};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use zs_engine::Engine;
use zs_engine::view::{ReviewDecision, SearchQuery};
use zs_terms::Audience;

pub const PROTOCOL_VERSION: &str = "2025-06-18";

const MAX_LIMIT: u64 = 200;

pub fn serve(engine: &mut Engine, audience: &Audience) -> Result<(), String> {
    eprintln!(
        "zs mcp: serving {} over stdio (protocol {PROTOCOL_VERSION})",
        engine.home.display()
    );
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("reading stdin: {e}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(request) => handle(engine, audience, request),
            Err(e) => Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(response) = response {
            writeln!(stdout, "{response}")
                .and_then(|()| stdout.flush())
                .map_err(|e| format!("writing stdout: {e}"))?;
        }
    }
    eprintln!("zs mcp: stdin closed, exiting");
    Ok(())
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// One incoming message to its response; `None` for notifications and for responses from the client.
pub fn handle(engine: &mut Engine, audience: &Audience, request: Value) -> Option<Value> {
    let Some(obj) = request.as_object() else {
        // Batches were removed from the protocol in 2025-06-18.
        return Some(error(
            Value::Null,
            -32600,
            "a message must be a single JSON object",
        ));
    };
    let id = obj.get("id").cloned();
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        if obj.contains_key("result") || obj.contains_key("error") {
            return None;
        }
        return Some(error(id.unwrap_or(Value::Null), -32600, "missing method"));
    };
    let id = id?;
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => Ok(initialize()),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call(engine, audience, &params),
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => error(id, code, &message),
    })
}

fn initialize() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "zapsourcing", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "ZapSourcing part library. search_parts finds parts; get_part, get_card, get_offers and \
                    get_alternates describe one; need_artifact makes a drawing; export_part writes CAD files; \
                    price_list finds and prices the parts of a parts list.",
    })
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

/// The tools with their input schemas.
pub fn tools() -> Vec<Value> {
    let part = json!({ "type": "string", "description": "Part id (part_…), LCSC code or MPN" });
    let targets = ops::targets();
    let ids: Vec<&str> = targets.iter().map(|d| d.id.as_str()).collect();
    let formats: Vec<String> = targets
        .iter()
        .map(|d| format!("{}: {}, {}", d.id, d.label, ops::target_state(d)))
        .collect();
    let formats = formats.join("; ");
    vec![
        tool(
            "search_parts",
            "Search parts by text (MPN, LCSC code, description) and filters: hits, total, and facets to narrow by. \
             `mentions` are numbers only a datasheet names: nothing confirms that they are parts.",
            json!({
                "query": { "type": "string", "description": "Free text" },
                "package": { "type": "string", "description": "Package name, such as SOT-23-5" },
                "category": { "type": "string" },
                "manufacturer": { "type": "string", "description": "Exactly as in the facets" },
                                "in_stock": { "type": "boolean", "default": false },
                                "offset": { "type": "integer", "minimum": 0, "default": 0 },
                "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": 20 },
            }),
            &["query"],
        ),
        tool(
            "get_part",
            "A part with identity, keys, orderables, current values with status and why, conflicts, \
             candidates, artifacts with licences and notices. pin_proposal holds pins no person has \
             confirmed yet: never use them as the pinout.",
            json!({ "id": part.clone() }),
            &["id"],
        ),
        tool(
            "need_artifact",
            "Ask for an artifact of a part. Answers ready, degraded, pending (a job is queued) or impossible \
             (with reasons). With wait, runs queued jobs until the answer is no longer pending.",
            json!({
                "part": part.clone(),
                "kind": { "type": "string", "enum": ops::kind_names() },
                "wait": { "type": "boolean", "default": false },
            }),
            &["part", "kind"],
        ),
        tool(
            "export_part",
            "Export a part for a CAD tool after the licence check: the files with hashes, what the format loses, \
                         and the licence notices. With out_dir the files are written there.",
            json!({
                "part": part.clone(),
                "target": { "type": "string", "enum": ids, "description": formats },
                "out_dir": { "type": "string", "description": "Directory to write the files to" },
            }),
            &["part", "target"],
        ),
        tool(
            "get_card",
            "The quality card of a part: each check with its status, what it was compared with, and the numbers.",
            json!({ "part": part.clone() }),
            &["part"],
        ),
        tool(
            "get_alternates",
            "Parts that can stand in for a part, best first, with every difference; rejected ones are worse in \
                         at least one property.",
            json!({
                "part": part.clone(),
                "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": 10 },
            }),
            &["part"],
        ),
        tool(
            "price_list",
            "Find the parts of a parts list (CSV, TSV or plain lines) and price it for a number of boards.",
            json!({
                "text": { "type": "string", "description": "The list itself" },
                "quantity": { "type": "integer", "minimum": 1, "default": 1, "description": "Boards" },
                "currency": { "type": "string", "default": "USD" },
            }),
            &["text"],
        ),
        tool(
            "get_offers",
            "One answer per distributor that lists the part: its offers with stock, price breaks and history, or \
                         why there is none. Fetched live when stale or when force is set.",
            json!({ "part": part, "force": { "type": "boolean", "default": false } }),
            &["part"],
        ),
        tool(
            "look_up_mention",
            "Ask the distributors for a number that only a datasheet names (an answer `mention`). What one of \
             them lists becomes a part.",
            json!({ "number": { "type": "string", "description": "The number, or the id of the mention" } }),
            &["number"],
        ),
        tool(
            "review_mention",
            "Record a person's decision about a number that only a datasheet names: confirm makes it a part, \
             reject says there is none. Only on that person's word, who is the author.",
            json!({
                "number": { "type": "string", "description": "The number, or the id of the mention" },
                "decision": { "type": "string", "enum": ["confirm", "reject"] },
                "author": { "type": "string" },
                "reason": { "type": "string" },
            }),
            &["number", "decision", "author", "reason"],
        ),
        tool(
            "stats",
            "Counts of identities, mentions, claims, artifacts, open candidates, conflicts and jobs.",
            json!({}),
            &[],
        ),
    ]
}

fn call(engine: &mut Engine, audience: &Audience, params: &Value) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602_i64, "tools/call needs a name".to_owned()))?;
    if !tools().iter().any(|t| t["name"] == name) {
        return Err((-32602, format!("unknown tool: {name}")));
    }
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    if let Err(e) = engine.refresh() {
        eprintln!("zs mcp: refresh failed: {e}");
    }
    // The engine panics on unimplemented paths; one tool must not take the whole server down.
    let outcome = catch_unwind(AssertUnwindSafe(|| run_tool(engine, audience, name, &args)))
        .unwrap_or_else(|panic| Err(format!("engine panicked: {}", panic_message(panic.as_ref()))));
    Ok(match outcome {
        Ok(value) => json!({
            "content": [{ "type": "text", "text": value.to_string() }],
            "structuredContent": value,
            "isError": false,
        }),
        Err(message) => {
            json!({ "content": [{ "type": "text", "text": message }], "isError": true })
        }
    })
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string argument `{key}`"))
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn flag(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn number(args: &Value, key: &str, default: u64) -> u64 {
    args.get(key).and_then(Value::as_u64).unwrap_or(default)
}
fn to_json<T: serde::Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

fn run_tool(engine: &mut Engine, audience: &Audience, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "search_parts" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, MAX_LIMIT) as usize;
            let query = SearchQuery {
                text: str_arg(args, "query")?.to_owned(),
                package: opt_str(args, "package"),
                category: opt_str(args, "category"),
                manufacturer: opt_str(args, "manufacturer"),
                in_stock: flag(args, "in_stock"),
                offset: number(args, "offset", 0) as usize,
                limit,
                ..Default::default()
            };
            let page = engine.search_page(&query)?;
            Ok(json!({
                "parts": page.hits,
                "total": page.total,
                "facets": page.facets,
                "mentions": engine.search_mentions(&query),
            }))
        }
        "get_part" => {
            let id = match ops::find(engine, str_arg(args, "id")?)? {
                Found::Part(id) => id,
                Found::Mention(m) => return Ok(ops::mention_answer(&m)),
            };
            let part = engine.part(&id).ok_or_else(|| format!("{id}: no such part"))?;
            to_json(&part)
        }
        "need_artifact" => {
            let kind = ops::kind(str_arg(args, "kind")?)?;
            let id = match ops::find(engine, str_arg(args, "part")?)? {
                Found::Part(id) => id,
                Found::Mention(m) => return Ok(ops::mention_answer(&m)),
            };
            let wait = args.get("wait").and_then(Value::as_bool).unwrap_or(false);
            let waited = ops::need_wait(engine, &id, kind, if wait { ops::DEFAULT_ROUNDS } else { 0 });
            Ok(json!({
                "part": id,
                "kind": kind.name(),
                "answer": waited.answer,
                "rounds": waited.rounds,
                "jobs": waited.jobs,
            }))
        }
        "export_part" => {
            let id = ops::resolve(engine, str_arg(args, "part")?)?;
            let target = str_arg(args, "target")?;
            let emission = engine.emit(&id, target, audience)?;
            let state = ops::targets()
                .iter()
                .find(|d| d.id == target)
                .map(ops::target_state);
            let written = match opt_str(args, "out_dir") {
                Some(dir) => ops::write_files(engine, &emission.files, dir.as_ref(), audience)?,
                None => vec![],
            };
            let mut out = to_json(&emission)?;
            out["state"] = json!(state);
            out["written"] = json!(written);
            Ok(out)
        }
        "get_card" => {
            let id = ops::resolve(engine, str_arg(args, "part")?)?;
            Ok(json!({ "part": id, "items": ops::card(engine, &id).items }))
        }
        "get_alternates" => {
            let id = ops::resolve(engine, str_arg(args, "part")?)?;
            let limit = number(args, "limit", 10).clamp(1, MAX_LIMIT) as usize;
            let mut found = engine.alternates(&id)?;
            found.alternates.truncate(limit);
            found.rejected.truncate(limit);
            let mut out = to_json(&found)?;
            out["part"] = json!(id);
            Ok(out)
        }
        "price_list" => {
            let currency = opt_str(args, "currency").unwrap_or_else(|| "USD".into());
            to_json(&engine.price_list(
                str_arg(args, "text")?,
                &Default::default(),
                number(args, "quantity", 1),
                &currency.to_uppercase(),
            )?)
        }
        "get_offers" => {
            let id = ops::resolve(engine, str_arg(args, "part")?)?;
            let answers = engine.offers(&id, flag(args, "force"));
            Ok(json!({ "part": id, "distributors": answers }))
        }
        "look_up_mention" => {
            let id = ops::mention(engine, str_arg(args, "number")?)?.id;
            to_json(&engine.look_up(&id)?)
        }
        "review_mention" => {
            let id = ops::mention(engine, str_arg(args, "number")?)?.id;
            let action = match str_arg(args, "decision")? {
                "confirm" => "accept",
                "reject" => "reject",
                other => return Err(format!("unknown decision {other} (confirm, reject)")),
            };
            let said = |key: &str| {
                let text = str_arg(args, key)?.trim();
                (!text.is_empty())
                    .then(|| text.to_owned())
                    .ok_or_else(|| format!("empty `{key}`"))
            };
            let claim = engine.review(ReviewDecision {
                subject: id.clone(),
                property: "mention".into(),
                action: action.into(),
                claim: None,
                value: None,
                author: said("author")?,
                reason: said("reason")?,
            })?;
            Ok(json!({ "claim": claim, "part": engine.part(&id) }))
        }
        "stats" => to_json(&engine.stats()),
        _ => Err(format!("unknown tool: {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> (tempfile::TempDir, Engine) {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open(dir.path()).unwrap();
        (dir, engine)
    }

    fn request(id: u64, method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    #[test]
    fn initialize_list_and_unknown_method() {
        let (_dir, mut engine) = engine();
        let anyone = Audience::Anyone;
        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "0" },
        });
        let r = handle(&mut engine, &anyone, request(1, "initialize", init)).unwrap();
        assert_eq!(r["jsonrpc"], "2.0");
        assert_eq!(r["id"], 1);
        assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(r["result"]["serverInfo"]["name"], "zapsourcing");
        assert!(r["result"]["capabilities"]["tools"].is_object());

        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle(&mut engine, &anyone, note).is_none());

        let r = handle(&mut engine, &anyone, request(2, "tools/list", json!({}))).unwrap();
        let names: Vec<&str> = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "search_parts",
                "get_part",
                "need_artifact",
                "export_part",
                "get_card",
                "get_alternates",
                "price_list",
                "get_offers",
                "look_up_mention",
                "review_mention",
                "stats"
            ]
        );

        let r = handle(&mut engine, &anyone, request(3, "ping", Value::Null)).unwrap();
        assert_eq!(r["result"], json!({}));

        let r = handle(
            &mut engine,
            &anyone,
            request(4, "resources/frobnicate", json!({})),
        )
        .unwrap();
        assert_eq!(r["id"], 4);
        assert_eq!(r["error"]["code"], -32601);
        assert!(r.get("result").is_none());

        let r = handle(
            &mut engine,
            &anyone,
            request(5, "tools/call", json!({ "name": "nope" })),
        )
        .unwrap();
        assert_eq!(r["error"]["code"], -32602);

        let r = handle(&mut engine, &anyone, json!([1, 2])).unwrap();
        assert_eq!(r["error"]["code"], -32600);
        assert!(
            handle(
                &mut engine,
                &anyone,
                json!({ "jsonrpc": "2.0", "id": 9, "result": {} })
            )
            .is_none()
        );
    }

    #[test]
    fn tool_schemas_are_closed_objects() {
        for t in tools() {
            let schema = &t["inputSchema"];
            assert_eq!(schema["type"], "object", "{}", t["name"]);
            assert_eq!(schema["additionalProperties"], false);
            assert!(t["description"].as_str().is_some_and(|d| !d.is_empty()));
            for required in schema["required"].as_array().unwrap() {
                assert!(
                    schema["properties"].get(required.as_str().unwrap()).is_some(),
                    "{}: {required}",
                    t["name"]
                );
            }
        }
    }

    #[test]
    fn tools_call_returns_structured_content() {
        let (_dir, mut engine) = engine();
        let anyone = Audience::Anyone;
        let r = handle(
            &mut engine,
            &anyone,
            request(1, "tools/call", json!({ "name": "stats", "arguments": {} })),
        )
        .unwrap();
        assert_eq!(r["result"]["isError"], false);
        assert!(r["result"]["structuredContent"]["head"].is_u64());
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            r["result"]["structuredContent"]
        );

        let args = json!({ "name": "search_parts", "arguments": { "query": "AP2112K", "limit": 5 } });
        let r = handle(&mut engine, &anyone, request(2, "tools/call", args)).unwrap();
        assert_eq!(r["result"]["isError"], false);
        assert!(r["result"]["structuredContent"]["parts"].is_array());

        let args = json!({ "name": "get_part", "arguments": { "id": "part-999999" } });
        let r = handle(&mut engine, &anyone, request(3, "tools/call", args)).unwrap();
        assert_eq!(r["result"]["isError"], true);
    }
}
