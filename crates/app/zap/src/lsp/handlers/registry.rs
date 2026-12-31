//! The queries of the registry as requests of the protocol: `zap/query/<name>` with the query's arguments as parameters
//! (docs 20, "The query registry"). They are about the design of the project's root file with the open buffers in place
//! of the files.

use lsp_server::{ErrorCode, Request, Response, ResponseError};
use serde_json::{Value, json};
use std::sync::Arc;
use zap_build::Build;
use zap_protocol::query::QUERIES;
use zap_protocol::registry::Args;
use zap_protocol::{Answer, Query, Revision};

use crate::api::Failure;
use crate::lsp::project;
use crate::lsp::workspace::Workspace;
use crate::sim::{Settings, Simulation};

/// What the methods begin with.
pub const PREFIX: &str = "zap/query/";

/// The methods, for `ServerCapabilities::experimental`.
pub fn capability() -> Value {
    let methods = QUERIES.iter().map(|q| format!("{PREFIX}{}", q.name));
    json!({ "zapQueries": methods.collect::<Vec<_>>() })
}

/// The response to `zap/query/<name>`; a refusal carries the code of the finding as data.
pub fn respond(ws: &Workspace, name: &str, request: Request) -> Response {
    prepare(ws, name, request)()
}

/// Whether the method takes too long to answer between two messages of the client: it simulates.
pub fn is_slow(method: &str) -> bool {
    method.strip_prefix(PREFIX) == Some("tests")
}

/// What makes the response to `zap/query/<name>` from the texts as they are now, on any thread.
pub fn prepare(ws: &Workspace, name: &str, request: Request) -> Box<dyn FnOnce() -> Response + Send> {
    let build = ws.root_file().map(|root| ws.build(root)).ok_or_else(|| {
        let main = ws.manifest().main();
        Failure::new(
            "session.no_design",
            format!("the project has no root file `{main}`"),
        )
    });
    let settings = Settings::from_process();
    let settings = match project::dir_of_uri(ws.root_uri()) {
        Some(dir) => settings.in_project(&dir),
        None => settings,
    };
    let name = name.to_owned();
    Box::new(move || response(build, &settings, &name, request))
}

fn response(
    build: Result<Arc<Build>, Failure>,
    settings: &Settings,
    name: &str,
    request: Request,
) -> Response {
    let args: Args = match request.params {
        Value::Null => Args::new(),
        params => match serde_json::from_value(params) {
            Ok(args) => args,
            Err(e) => {
                let message = format!("the parameters of a query are an object: {e}");
                return Response::new_err(request.id, ErrorCode::InvalidParams as i32, message);
            }
        },
    };
    match answer(build, settings, name, &args) {
        Ok(answer) => Response::new_ok(request.id, answer),
        Err(failure) => {
            let wrong = failure.code.starts_with("registry.");
            let code = match wrong {
                true => ErrorCode::InvalidParams,
                false => ErrorCode::RequestFailed,
            };
            Response {
                id: request.id,
                response_result: Err(ResponseError {
                    code: code as i32,
                    message: failure.message,
                    data: Some(json!({ "code": failure.code })),
                }),
            }
        }
    }
}

fn answer(
    build: Result<Arc<Build>, Failure>,
    settings: &Settings,
    name: &str,
    args: &Args,
) -> Result<Answer, Failure> {
    let query = Query::read(name, args)?;
    let engine = Simulation::new(settings).engine_of_tests();
    let result = zap_session::editor::query::answer(&*build?, &query, Some(&engine))
        .map_err(|no| Failure::new(no.code, no.message))?;
    Ok(Answer {
        revision: Revision(0),
        current: true,
        result,
    })
}
