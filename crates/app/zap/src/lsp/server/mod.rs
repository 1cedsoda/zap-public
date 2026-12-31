//! The protocol loop: open buffers into the workspace, diagnostics out after every change, requests to the
//! handlers. Everything but [`run`] works on messages as values, so it is testable without a transport.

use std::collections::BTreeMap;

use crossbeam_channel::{Receiver, after, never, select, tick};
use inception::Inceptioned;
use lsp_server::{Connection, ErrorCode, ExtractError, Message, Notification, Request, Response};
use lsp_types::notification::{
    DidChangeConfiguration, DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument,
    DidSaveTextDocument, Notification as _, PublishDiagnostics,
};
use lsp_types::request::{
    CodeActionRequest, Completion, DocumentSymbolRequest, Formatting, GotoDefinition, HoverRequest,
    References, Request as _, SemanticTokensFullRequest,
};
use lsp_types::{
    ClientCapabilities, CodeActionProviderCapability, CompletionOptions, CompletionResponse,
    DocumentSymbolResponse, GotoDefinitionResponse, HoverProviderCapability, OneOf, PositionEncodingKind,
    PublishDiagnosticsParams, ServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind, Uri,
};
use zap_base::diag::FileId;
use zap_base::world::{VPath, World};
use zap_protocol::Shown;
use zap_session::editor::Dependencies;

use crate::lsp::error::ServerError;
use crate::lsp::handlers;
use crate::lsp::shown;
use crate::lsp::workspace::{Analysis, Workspace};

#[cfg(test)]
mod tests;

/// What the server offers: full text sync, diagnostics with quick fixes, formatting, hover, go to
/// definition, references, document symbols, completion, semantic tokens. Positions in UTF-16.
pub fn capabilities() -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(PositionEncodingKind::UTF16),
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        completion_provider: Some(CompletionOptions::default()),
        definition_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(CodeActionProviderCapability::Simple(true)),
        document_formatting_provider: Some(OneOf::Left(true)),
        semantic_tokens_provider: Some(handlers::semantic_tokens_options().into()),
        experimental: Some(handlers::registry::capability()),
        ..ServerCapabilities::default()
    }
}

/// The server's state: the workspace, the open documents and the analyses of the current texts.
#[derive(Debug)]
pub struct Server {
    ws: Workspace,
    /// Open documents by URI text.
    open: BTreeMap<String, Uri>,
    /// Analyses of the current workspace state, dropped on every change.
    analyses: BTreeMap<FileId, Analysis>,
    /// Whether `analyses` include the design rules. A change analyses without them (they lay out the
    /// board, far slower than a keystroke); [`Server::idle`] adds them once the client is quiet.
    rules: bool,
    /// The client inserts snippets.
    snippets: bool,
}

impl Server {
    pub fn new(ws: Workspace) -> Server {
        Server {
            ws,
            open: BTreeMap::new(),
            analyses: BTreeMap::new(),
            rules: true,
            snippets: false,
        }
    }

    /// Goes by what the client says it can do.
    pub fn with_client(mut self, client: &ClientCapabilities) -> Server {
        let completion = client.text_document.as_ref().and_then(|t| t.completion.as_ref());
        let item = completion.and_then(|c| c.completion_item.as_ref());
        self.snippets = item.and_then(|i| i.snippet_support).unwrap_or(false);
        self
    }

    pub fn workspace(&self) -> &Workspace {
        &self.ws
    }

    fn analysis(&mut self, uri: &Uri) -> Option<&Analysis> {
        let file = self.ws.file_of(uri)?;
        if !self.analyses.contains_key(&file) {
            let analysis = self.ws.analyze(file, self.rules)?;
            self.analyses.insert(file, analysis);
        }
        self.analyses.get(&file)
    }

    /// Applies a notification; returns the notifications to send (diagnostics).
    pub fn handle_notification(&mut self, notification: Notification) -> Vec<Notification> {
        match notification.method.as_str() {
            DidOpenTextDocument::METHOD => {
                let Ok(params) =
                    notification.extract::<lsp_types::DidOpenTextDocumentParams>(DidOpenTextDocument::METHOD)
                else {
                    return Vec::new();
                };
                let doc = params.text_document;
                self.set_text(&doc.uri, &doc.text);
                self.open.insert(doc.uri.as_str().to_owned(), doc.uri);
                self.publish_all()
            }
            DidChangeTextDocument::METHOD => {
                let Ok(params) = notification
                    .extract::<lsp_types::DidChangeTextDocumentParams>(DidChangeTextDocument::METHOD)
                else {
                    return Vec::new();
                };
                // Full sync: the last change holds the whole text.
                let Some(change) = params.content_changes.last() else {
                    return Vec::new();
                };
                self.set_text(&params.text_document.uri, &change.text);
                self.publish_all()
            }
            DidSaveTextDocument::METHOD => {
                let Ok(params) =
                    notification.extract::<lsp_types::DidSaveTextDocumentParams>(DidSaveTextDocument::METHOD)
                else {
                    return Vec::new();
                };
                match params.text {
                    Some(text) => {
                        self.set_text(&params.text_document.uri, &text);
                        self.publish_all()
                    }
                    None => Vec::new(),
                }
            }
            DidChangeConfiguration::METHOD => {
                let Ok(params) = notification
                    .extract::<lsp_types::DidChangeConfigurationParams>(DidChangeConfiguration::METHOD)
                else {
                    return Vec::new();
                };
                self.configure(&params.settings)
            }
            DidCloseTextDocument::METHOD => {
                let Ok(params) = notification
                    .extract::<lsp_types::DidCloseTextDocumentParams>(DidCloseTextDocument::METHOD)
                else {
                    return Vec::new();
                };
                let uri = params.text_document.uri;
                self.open.remove(uri.as_str());
                vec![publish(uri, Vec::new())]
            }
            _ => Vec::new(),
        }
    }

    fn set_text(&mut self, uri: &Uri, text: &str) {
        if self.ws.set_text(uri, text).is_some() {
            self.forget();
        }
    }

    /// The analyses are of another state now.
    fn forget(&mut self) {
        self.analyses.clear();
        self.rules = false;
    }

    /// Builds what the running editor builds `now`; returns the diagnostics that come of it.
    pub fn set_shown(&mut self, now: Shown) -> Vec<Notification> {
        if !self.ws.set_shown(now) {
            return Vec::new();
        }
        self.forget();
        self.publish_all()
    }

    /// Builds the context the client's `settings` name.
    fn configure(&mut self, settings: &serde_json::Value) -> Vec<Notification> {
        if !self.ws.set_context(shown::configured(settings)) {
            return Vec::new();
        }
        self.forget();
        self.publish_all()
    }

    /// Takes the projects this one depends on as they are now; returns the diagnostics that come of it.
    pub fn set_dependencies(&mut self, now: Dependencies) -> Vec<Notification> {
        if !self.ws.set_dependencies(now) {
            return Vec::new();
        }
        self.analyses.clear();
        self.publish_all()
    }

    /// Tells the time, in seconds since 1970; returns the diagnostics that come of a new day.
    pub fn set_time(&mut self, now: u64) -> Vec<Notification> {
        if !self.ws.set_time(now) {
            return Vec::new();
        }
        self.analyses.clear();
        self.publish_all()
    }

    /// Whether [`Server::idle`] has work: the design rules of the current texts are not checked yet.
    pub fn rules_due(&self) -> bool {
        !self.rules
    }

    /// The client was quiet for a while: checks the design rules of the current texts and publishes the
    /// diagnostics with them; nothing when they are checked already.
    pub fn idle(&mut self) -> Vec<Notification> {
        if self.rules {
            return Vec::new();
        }
        self.rules = true;
        self.analyses.clear();
        self.publish_all()
    }

    /// Diagnostics of every open document, in URI order.
    fn publish_all(&mut self) -> Vec<Notification> {
        let uris: Vec<Uri> = self.open.values().cloned().collect();
        let manifest = self.ws.world().manifest();
        let mut out = Vec::new();
        for uri in uris {
            let file = self.ws.file_of(&uri);
            if file.is_some() && file == manifest {
                out.push(publish(uri, handlers::manifest_diagnostics(&self.ws)));
                continue;
            }
            if !is_zap(&self.ws, &uri) {
                continue;
            }
            let diagnostics = self.diagnostics_of(&uri);
            out.push(publish(uri, diagnostics));
        }
        out
    }

    fn diagnostics_of(&mut self, uri: &Uri) -> Vec<lsp_types::Diagnostic> {
        let Some(file) = self.ws.file_of(uri) else {
            return Vec::new();
        };
        if self.analysis(uri).is_none() {
            return Vec::new();
        }
        match self.analyses.get(&file) {
            Some(analysis) => handlers::diagnostics(&self.ws, analysis),
            None => Vec::new(),
        }
    }

    /// Answers a request (not `shutdown`, which [`run`] handles).
    pub fn handle_request(&mut self, request: Request) -> Response {
        match request.method.as_str() {
            HoverRequest::METHOD => self.respond::<HoverRequest>(request, |s, p| {
                let at = p.text_document_position_params;
                let analysis = s.analysis(&at.text_document.uri)?;
                handlers::hover(analysis, at.position)
            }),
            GotoDefinition::METHOD => self.respond::<GotoDefinition>(request, |s, p| {
                let at = p.text_document_position_params;
                let file = s.ws.file_of(&at.text_document.uri)?;
                s.analysis(&at.text_document.uri)?;
                let analysis = s.analyses.get(&file)?;
                handlers::definition(&s.ws, analysis, at.position).map(GotoDefinitionResponse::Scalar)
            }),
            References::METHOD => self.respond::<References>(request, |s, p| {
                let at = p.text_document_position;
                let file = s.ws.file_of(&at.text_document.uri)?;
                s.analysis(&at.text_document.uri)?;
                let analysis = s.analyses.get(&file)?;
                Some(handlers::references(
                    &s.ws,
                    analysis,
                    at.position,
                    p.context.include_declaration,
                ))
            }),
            Formatting::METHOD => self.respond::<Formatting>(request, |s, p| {
                let file = s.ws.file_of(&p.text_document.uri)?;
                let text = s.ws.text(file)?;
                handlers::formatting(&text, s.ws.spelling())
            }),
            DocumentSymbolRequest::METHOD => self.respond::<DocumentSymbolRequest>(request, |s, p| {
                let analysis = s.analysis(&p.text_document.uri)?;
                Some(DocumentSymbolResponse::Nested(handlers::document_symbols(
                    analysis,
                )))
            }),
            SemanticTokensFullRequest::METHOD => {
                self.respond::<SemanticTokensFullRequest>(request, |s, p| {
                    let file = s.ws.file_of(&p.text_document.uri)?;
                    let tokens = s.ws.tokens(file);
                    let text = s.ws.text(file)?;
                    Some(handlers::semantic_tokens(&text, &tokens).into())
                })
            }
            Completion::METHOD => self.respond::<Completion>(request, |s, p| {
                let snippets = s.snippets;

                let at = p.text_document_position;
                let analysis = s.analysis(&at.text_document.uri)?;
                Some(CompletionResponse::Array(handlers::completion(
                    analysis,
                    at.position,
                    snippets,
                )))
            }),
            CodeActionRequest::METHOD => self.respond::<CodeActionRequest>(request, |s, p| {
                let file = s.ws.file_of(&p.text_document.uri)?;
                s.analysis(&p.text_document.uri)?;
                let analysis = s.analyses.get(&file)?;
                Some(handlers::code_actions(&s.ws, analysis, p.range))
            }),
            method if let Some(name) = method.strip_prefix(handlers::registry::PREFIX) => {
                let name = name.to_owned();
                handlers::registry::respond(&self.ws, &name, request)
            }
            _ => Response::new_err(
                request.id,
                ErrorCode::MethodNotFound as i32,
                format!("unhandled method `{}`", request.method),
            ),
        }
    }

    fn respond<R: lsp_types::request::Request>(
        &mut self,
        request: Request,
        answer: impl FnOnce(&mut Server, R::Params) -> R::Result,
    ) -> Response {
        let id = request.id.clone();
        match request.extract::<R::Params>(R::METHOD) {
            Ok((id, params)) => Response::new_ok(id, answer(self, params)),
            Err(ExtractError::JsonError { method, error }) => Response::new_err(
                id,
                ErrorCode::InvalidParams as i32,
                format!("invalid parameters of `{method}`: {error}"),
            ),
            Err(ExtractError::MethodMismatch(request)) => Response::new_err(
                id,
                ErrorCode::MethodNotFound as i32,
                format!("unhandled method `{}`", request.method),
            ),
        }
    }
}

fn is_zap(ws: &Workspace, uri: &Uri) -> bool {
    ws.path_of(uri)
        .is_some_and(|p: VPath| p.extension() == Some("zap"))
}

fn publish(uri: Uri, diagnostics: Vec<lsp_types::Diagnostic>) -> Notification {
    Notification::new(
        PublishDiagnostics::METHOD.to_owned(),
        PublishDiagnosticsParams {
            uri,
            diagnostics,
            version: None,
        },
    )
}

/// Serves `connection` until the client shuts the server down. The handshake (`initialize`) is the
/// caller's, so that it can build the workspace from the initialization parameters. `dependencies` brings what the
/// projects this one depends on are like when they change, `shown` what the running editor builds; their senders must
/// live as long as this runs.
pub fn run(
    connection: &Connection,
    ws: Workspace,
    client: &ClientCapabilities,
    dependencies: &Receiver<Dependencies>,
    shown: &Receiver<Shown>,
) -> Result<(), ServerError> {
    let mut server = Server::new(ws).with_client(client);
    let clock = tick(crate::date::CLOCK);
    loop {
        let quiet = match server.rules_due() {
            true => after(RULES_AFTER),
            false => never(),
        };
        let message = select! {
            recv(connection.receiver) -> message => match message {
                Ok(message) => message,
                Err(_) => return Ok(()),
            },
            recv(dependencies) -> now => {
                for out in now.map(|now| server.set_dependencies(now)).unwrap_or_default() {
                    send(connection, out.into())?;
                }
                continue;
            },
            recv(shown) -> now => {
                for out in now.map(|now| server.set_shown(now)).unwrap_or_default() {
                    send(connection, out.into())?;
                }
                continue;
            },
            recv(clock) -> _ => {
                for out in server.set_time(crate::date::now()) {
                    send(connection, out.into())?;
                }
                continue;
            },
            recv(quiet) -> _ => {
                for out in server.idle() {
                    send(connection, out.into())?;
                }
                continue;
            },
        };
        match message {
            Message::Request(request) => {
                if connection
                    .handle_shutdown(&request)
                    .map_err(|e| ServerError::protocol(e))?
                {
                    return Ok(());
                }
                if handlers::registry::is_slow(&request.method) {
                    let name = request
                        .method
                        .trim_start_matches(handlers::registry::PREFIX)
                        .to_owned();
                    let work = handlers::registry::prepare(server.workspace(), &name, request);
                    let sender = connection.sender.clone();
                    // Without a thread it is answered here; the client is gone when nobody receives.
                    let spawned = std::thread::Builder::new()
                        .name("zap-tests".to_owned())
                        .spawn(move || {
                            let _ = sender.send(work().into());
                        });
                    spawned.map_err(|e| ServerError::io("<thread>".to_owned(), Inceptioned::new(e)))?;
                    continue;
                }
                let response = server.handle_request(request);
                send(connection, response.into())?;
            }
            Message::Notification(notification) => {
                for out in server.handle_notification(notification) {
                    send(connection, out.into())?;
                }
            }
            Message::Response(_) => {}
        }
    }
}

/// How long the client must be quiet before the design rules are checked (they lay out the board).
const RULES_AFTER: std::time::Duration = std::time::Duration::from_millis(400);

fn send(connection: &Connection, message: Message) -> Result<(), ServerError> {
    connection
        .sender
        .send(message)
        .map_err(|_| ServerError::disconnected())
}
