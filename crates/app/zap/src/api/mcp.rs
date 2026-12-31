//! The MCP server (docs 12, "MCP"): a thin layer over [`crate::api::calls`] with tools at the granularity a model
//! thinks in, and the project files as resources (`zap://files/src/main.zap`). Served over Streamable
//! HTTP at `/mcp` ([`service`]) and over stdio (`zap mcp`, [`serve_stdio`]). Every MCP session is one
//! agent of the editor session, named after the MCP client (`clientInfo.name`), so the person sees it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use rmcp::handler::server::router::tool::{ToolRoute, ToolRouter};
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, Implementation, InitializeRequestParams, InitializeResult,
    ListResourcesResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse,
    ReadResourceResult, Resource, ResourceContents, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use serde::{Deserialize, Serialize};
use zap_protocol::ProposalId;
use zap_protocol::registry::Args;

use crate::api::ApiError;
use crate::api::access::Credential;
use crate::api::agent::{Agent, Failure, Key, Session, Shared, lock};
use crate::api::calls as api;
use crate::api::calls::{ApplyRequest, RenderRequest, TextRequest};
use crate::api::registry;
use crate::api::render::Format;
use crate::server::HostHandle;

/// The path of the Streamable HTTP endpoint.
pub const MCP_PATH: &str = "/mcp";

/// The URI prefix of the file resources.
pub const FILE_URI: &str = "zap://files/";

const INSTRUCTIONS: &str = "\
You are a participant of a live ZapDesigner editor session: a circuit board as source text in the language Zap. Read \
the files, change the text with `edit_text`, and see what `findings` and `ready` say. `parts` finds what can be placed \
and which parts fit an instance; the query `part` has the pins of one and the statement that places it. Each change is a proposal that somebody accepts, mostly at once. Making it is your work and needs \
nobody's leave: never stop because a change has to be accepted. Until then files and answers do not show it, so do not send it again. The answer of a change already has the findings it would cause. \
Everything else the editor can do or tell is behind `find_tool` and `run_tool`. Design paths leave out the root \
component (`r_top.value`). Your token may be limited to some files or operations; a refusal says so.";

/// One MCP session: one agent of the editor session.
#[derive(Clone)]
pub struct ZapMcp {
    session: Session,
    agent: Arc<Mutex<Option<Shared>>>,
    client_name: Arc<Mutex<Option<String>>>,
}

impl std::fmt::Debug for ZapMcp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZapMcp")
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PathsArg {
    /// Project files (`src/main.zap`), `documents` of `get_project`, or modules of the standard library (`std/parts.zap`).
    pub paths: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProposalsArg {
    /// Takes back this proposal of yours.
    #[serde(default)]
    pub withdraw: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct FindArg {
    /// Words from its name or description; without any, the ids of all.
    #[serde(default)]
    pub words: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RunArg {
    /// As `find_tool` names it (`query.nets`, `command.board.flip`).
    pub id: String,
    #[serde(default)]
    pub arguments: serde_json::Map<String, serde_json::Value>,
}

/// A component to compare with its datasheet.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct DraftArg {
    /// The project file it is in or will be in (`src/parts.zap`).
    pub path: String,
    pub component: String,
    /// The whole text of that file, where it differs from the project's: a draft that was not proposed yet.
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct DatasheetArg {
    /// The SHA-256 of the PDF, which `zap datasheet add <file or address>` printed.
    pub hash: String,
    /// Pages to read, as the PDF counts them; without any, how many there are and how a draft is written.
    #[serde(default)]
    pub pages: Vec<u32>,
    /// Pictures of the pages too: for drawings, and where the text is not enough.
    #[serde(default)]
    pub pictures: bool,
    /// Compares this component with the pages it names.
    #[serde(default)]
    pub check: Option<DraftArg>,
}

impl ZapMcp {
    pub fn new(session: Session) -> ZapMcp {
        ZapMcp {
            session,
            agent: Arc::new(Mutex::new(None)),
            client_name: Arc::new(Mutex::new(None)),
        }
    }

    /// Runs `f` on this session's agent (joining it on first use) off the async threads.
    async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Agent) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let slot = self.agent.clone();
        let session = self.session.clone();
        let name = self
            .client_name
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_else(|| "agent".to_owned());
        tokio::task::spawn_blocking(move || {
            let agent = {
                let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
                match slot.as_ref() {
                    Some(agent) => agent.clone(),
                    None => {
                        let agent = session.join(&name)?;
                        *slot = Some(agent.clone());
                        agent
                    }
                }
            };
            let mut agent = lock(&agent);
            f(&mut agent)
        })
        .await
        .map_err(|e| Failure::new("api.internal", e.to_string()))?
    }

    /// `f`'s result as JSON text, or its failure as a tool error.
    async fn json<T: Serialize + Send + 'static>(
        &self,
        f: impl FnOnce(&mut Agent) -> Result<T, Failure> + Send + 'static,
    ) -> CallToolResult {
        match self.run(f).await {
            Ok(value) => CallToolResult::success(vec![ContentBlock::text(compact(&value))]),
            Err(failure) => refused(&failure),
        }
    }
}

/// Without the spaces that people like: they are a third of an answer, and a model pays for each.
fn compact<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|e| format!("{{\"error\": \"{e}\"}}"))
}

fn refused(failure: &Failure) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(compact(failure))])
}

/// The queries that are tools of their own: what a task needs nearly every time. A model reads the list of the tools with
/// every step, so all others are behind `find_tool` and `run_tool`.
const TOOLS: [&str; 4] = ["findings", "ready", "parts", "positions"];

/// The tools: the ones about files, operations and pictures below, and [`TOOLS`].
fn router() -> &'static ToolRouter<ZapMcp> {
    static ROUTER: OnceLock<ToolRouter<ZapMcp>> = OnceLock::new();
    ROUTER.get_or_init(|| {
        let mut router = ZapMcp::tool_router();
        for entry in registry::queries().filter(|e| TOOLS.contains(&e.name)) {
            let name = entry.name;
            router.add_route(route(&entry, move |agent, args| {
                registry::query(agent, name, args)
            }));
        }

        router
    })
}

/// The tool of `entry`, which `call` answers.
fn route<T: Serialize + Send + 'static>(
    entry: &registry::Entry,
    call: impl Fn(&mut Agent, &Args) -> Result<T, Failure> + Clone + Send + Sync + 'static,
) -> ToolRoute<ZapMcp> {
    let tool = Tool::new(entry.name, entry.doc.clone(), Arc::new(entry.input()));
    ToolRoute::new_dyn(tool, move |context: ToolCallContext<'_, ZapMcp>| {
        let args: Args = context.arguments.unwrap_or_default().into_iter().collect();
        let (server, call) = (context.service, call.clone());
        Box::pin(async move { Ok(server.json(move |agent| call(agent, &args)).await.into()) })
    })
}
#[tool_router]
impl ZapMcp {
    #[tool(
        description = "The project: name, root, contexts, who is here, how many proposals wait, the files with their size, \
                          and how many findings there are."
    )]
    async fn get_project(&self) -> Result<CallToolResult, ErrorData> {
        Ok(self.json(|a| Ok(api::project(a))).await)
    }

    #[tool(description = "The current text of one or more files. Read all you need in one call.")]
    async fn read_files(&self, Parameters(arg): Parameters<PathsArg>) -> Result<CallToolResult, ErrorData> {
        if arg.paths.is_empty() {
            return Ok(refused(&Failure::bad_request("no paths")));
        }
        let read = self.run(move |a| {
            Ok(arg
                .paths
                .iter()
                .map(|path| api::read_file(a, path))
                .collect::<Vec<_>>())
        });
        let read = match read.await {
            Ok(read) => read,
            Err(failure) => return Ok(refused(&failure)),
        };
        let none = read.iter().all(Result::is_err);
        let mut blocks = Vec::new();
        for file in read {
            match file {
                Ok(file) => {
                    blocks.push(ContentBlock::text(format!(
                        "{} (revision {})",
                        file.path, file.revision.0
                    )));
                    blocks.push(ContentBlock::text(file.text));
                }
                Err(failure) => blocks.push(ContentBlock::text(compact(&failure))),
            }
        }
        Ok(match none {
            true => CallToolResult::error(blocks),
            false => CallToolResult::success(blocks),
        })
    }

    #[tool(
        description = "Changes text, in any number of places and files, as one proposal for a person to accept: put what \
                          belongs together into one call. Returns the number of the proposal and the findings it would \
                          cause; with `dry_run` only those."
    )]
    async fn edit_text(
        &self,
        Parameters(request): Parameters<TextRequest>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(self.json(move |a| api::edit_text(a, &request)).await)
    }

    #[tool(
        description = "Proposes operations as one transaction, for a person to accept, or with `dry_run` \
                          only checks them; returns the findings they would cause. Operations: set_argument, \
                          set_arguments (one value for many `instances`; `query.similar` finds them), \
                          set_field, rename, add_instance, remove_instance, connect, disconnect, place \
                          (x_mm, y_mm, rotation_deg as decimal text), add_override, add_note, add_todo, \
                          add_waiver. Values are Zap expressions (`22kΩ ± 1%`). Instance paths may leave \
                          out the root component (`r_top`)."
    )]
    async fn apply_operation(
        &self,
        Parameters(request): Parameters<ApplyRequest>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(self.json(move |a| api::apply(a, &request)).await)
    }

    #[tool(
        description = "The changes that wait for a person to accept or reject them, with what each would change; `withdraw` \
                          takes back one of yours."
    )]
    async fn proposals(
        &self,
        Parameters(arg): Parameters<ProposalsArg>,
    ) -> Result<CallToolResult, ErrorData> {
        let left = move |a: &mut Agent| {
            if let Some(id) = arg.withdraw {
                api::reject(a, ProposalId(id))?;
            }
            Ok(api::proposals(a))
        };
        Ok(self.json(left).await)
    }

    #[tool(
        description = "Finds further queries (nets, instances, fields and how each got its value, bill of materials, \
                          currents, quote, diff, tests, ..) and the commands of the editor (align, flip, route, export, \
                          show something on a person's screen, ..), with their arguments, for `run_tool`."
    )]
    async fn find_tool(&self, Parameters(arg): Parameters<FindArg>) -> Result<CallToolResult, ErrorData> {
        Ok(CallToolResult::success(vec![ContentBlock::text(compact(
            &registry::find(&arg.words),
        ))]))
    }

    #[tool(
        description = "Reads a part's datasheet (PDF): text and pictures of its pages, how a component is drafted from it, \
                          and a check of such a draft against the pages. A draft counts as unknown until a person confirms it."
    )]
    async fn datasheet(
        &self,
        Parameters(arg): Parameters<DatasheetArg>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(
            match self.run(move |a| crate::api::datasheet::answer(a, &arg)).await {
                Ok(parts) => CallToolResult::success(
                    parts
                        .into_iter()
                        .map(|part| match part {
                            crate::api::datasheet::Part::Text(text) => ContentBlock::text(text),
                            crate::api::datasheet::Part::Picture(png) => {
                                use base64::Engine as _;
                                let data = base64::engine::general_purpose::STANDARD.encode(&png);
                                ContentBlock::image(data, "image/png")
                            }
                        })
                        .collect(),
                ),
                Err(failure) => refused(&failure),
            },
        )
    }

    #[tool(description = "Runs a query or command that `find_tool` found.")]
    async fn run_tool(&self, Parameters(arg): Parameters<RunArg>) -> Result<CallToolResult, ErrorData> {
        let args: Args = arg.arguments.into_iter().collect();
        Ok(self.json(move |a| registry::run(a, &arg.id, &args)).await)
    }

    #[tool(
        description = "Draws the schematic (a sheet) or the board as the person sees it: PNG (default \
                          for looking at it) or SVG text, which has hundreds of kilobytes for a board."
    )]
    async fn render(
        &self,
        Parameters(request): Parameters<RenderRequest>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(
            match self.run(move |a| api::render(a, &request, Format::Png)).await {
                Ok(image) if image.mime == "image/png" => {
                    use base64::Engine as _;
                    let data = base64::engine::general_purpose::STANDARD.encode(&image.bytes);
                    CallToolResult::success(vec![ContentBlock::image(data, image.mime)])
                }
                Ok(image) => CallToolResult::success(vec![ContentBlock::text(
                    String::from_utf8_lossy(&image.bytes).into_owned(),
                )]),
                Err(failure) => refused(&failure),
            },
        )
    }
}

#[tool_handler(router = router())]
impl ServerHandler for ZapMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new("zap", env!("CARGO_PKG_VERSION")))
        .with_instructions(INSTRUCTIONS)
    }

    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        let name = request.client_info.name.trim();
        if !name.is_empty() {
            *self.client_name.lock().unwrap_or_else(PoisonError::into_inner) = Some(name.to_owned());
        }
        context.peer.set_peer_info(request.clone());
        self.negotiate_initialize(&request)
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let files = self
            .run(|a| Ok(api::files(a)))
            .await
            .map_err(|f| ErrorData::internal_error(f.message, None))?;
        Ok(ListResourcesResult::with_all_items(
            files
                .into_iter()
                .map(|f| {
                    Resource::new(format!("{FILE_URI}{}", f.path), f.path.clone())
                        .with_mime_type("text/x-zap")
                        .with_description("a project file")
                })
                .collect(),
        ))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let Some(path) = request.uri.strip_prefix(FILE_URI).map(str::to_owned) else {
            return Err(ErrorData::resource_not_found(
                format!("`{}` is not a zap resource", request.uri),
                None,
            ));
        };
        let file = self
            .run(move |a| api::read_file(a, &path))
            .await
            .map_err(|f| ErrorData::resource_not_found(f.message, None))?;
        Ok(ReadResourceResult::new(vec![ResourceContents::text(file.text, request.uri)]).into())
    }
}

/// The Streamable HTTP endpoint: one [`ZapMcp`] (one agent) per MCP session, for loopback hosts.
pub fn service(session: Session) -> StreamableHttpService<ZapMcp, LocalSessionManager> {
    service_with(session, &crate::api::Access::local())
}

/// [`service`] accepting the hosts `access` allows.
/// [`service`] accepting the hosts `access` allows.
pub fn service_with(
    session: Session,
    access: &crate::api::Access,
) -> StreamableHttpService<ZapMcp, LocalSessionManager> {
    service_on(session, access, Arc::default())
}

fn service_on(
    session: Session,
    access: &crate::api::Access,
    sessions: Arc<LocalSessionManager>,
) -> StreamableHttpService<ZapMcp, LocalSessionManager> {
    StreamableHttpService::new(
        move || Ok(ZapMcp::new(session.clone())),
        sessions,
        StreamableHttpServerConfig::default().with_allowed_hosts(access.mcp_hosts()),
    )
}

/// [`MCP_PATH`] behind a guard that adds the [`Credential`]. Every token has a service of its own, so the id of an MCP
/// session, which travels in a header, is worth nothing with another token.
pub fn routes(handle: HostHandle, access: &crate::api::Access) -> axum::Router {
    axum::Router::new()
        .route(MCP_PATH, axum::routing::any(serve))
        .with_state(Services {
            handle,
            access: access.clone(),
            open: Arc::default(),
        })
}

type Service = StreamableHttpService<ZapMcp, LocalSessionManager>;

/// The MCP sessions of one token.
#[derive(Clone)]
struct Endpoint {
    service: Service,
    sessions: Arc<LocalSessionManager>,
}

/// MCP sessions one token has at a time. A client that forgets to close them reconnects a few times, not without end.
const MOST_SESSIONS: usize = 32;

#[derive(Clone)]
struct Services {
    handle: HostHandle,
    access: crate::api::Access,
    open: Arc<Mutex<BTreeMap<Key, Endpoint>>>,
}

impl Services {
    fn of(&self, credential: Credential) -> Endpoint {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let key = Key::new(credential, "");
        if let Some(endpoint) = open.get(&key) {
            return endpoint.clone();
        }
        // Those of tokens that ended meanwhile go with their sessions.
        open.retain(|key, _| key.is_live(&self.handle));
        let session = Session::As(self.handle.clone(), credential.authority());
        let sessions = Arc::new(LocalSessionManager::default());
        let endpoint = Endpoint {
            service: service_on(session, &self.access, Arc::clone(&sessions)),
            sessions,
        };
        open.insert(key, endpoint.clone());
        endpoint
    }
}

async fn serve(
    axum::extract::State(services): axum::extract::State<Services>,
    axum::Extension(credential): axum::Extension<Credential>,
    request: axum::extract::Request,
) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    // Making one asks the core and waits for it.
    match tokio::task::spawn_blocking(move || services.of(credential)).await {
        Ok(endpoint) => {
            let begins = request.method() == axum::http::Method::POST
                && !request.headers().contains_key("mcp-session-id");
            if begins && endpoint.sessions.sessions.read().await.len() >= MOST_SESSIONS {
                let message =
                    "api.too_many_sessions: this token has as many MCP sessions as it may; end some\n";
                return (axum::http::StatusCode::TOO_MANY_REQUESTS, message).into_response();
            }
            endpoint.service.handle(request).await.into_response()
        }
        Err(_) => axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Serves MCP on stdin and stdout until the client closes them.
pub async fn serve_stdio(session: Session) -> Result<(), ApiError> {
    let running = ZapMcp::new(session)
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| ApiError::mcp(e.to_string()))?;
    running
        .waiting()
        .await
        .map_err(|e| ApiError::mcp(e.to_string()))?;
    Ok(())
}
