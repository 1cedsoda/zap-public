//! Serving one client over standard input and output: the body of `zap-lsp`.

use std::path::PathBuf;

use inception::Inceptioned;
use lsp_server::Connection;
use lsp_types::InitializeParams;

use crate::lsp::{ServerError, Workspace, project, server, shown};
use crate::server::watch::watch_dependencies;

/// Serves the client on standard input and output until it exits.
pub fn serve() -> Result<(), ServerError> {
    let (connection, io_threads) = Connection::stdio();
    let capabilities = serde_json::to_value(server::capabilities()).map_err(|e| ServerError::json(e))?;
    let params = connection
        .initialize(capabilities)
        .map_err(|e| ServerError::protocol(e))?;
    let params: InitializeParams = serde_json::from_value(params).map_err(|e| ServerError::json(e))?;
    let root_uri = root_uri(&params)?;
    let zap_std = std::env::var_os("ZAP_STD")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let date =
        crate::date::of_session(crate::date::from_process().as_deref()).map_err(|e| ServerError::date(e))?;
    let (told, dependencies) = crossbeam_channel::unbounded();
    let (seen, shown) = crossbeam_channel::unbounded();
    let mut _follower = None;
    let mut _watcher = None;
    let workspace = match project::dir_of_uri(&root_uri) {
        Some(dir) => {
            let loaded = project::open(&dir, zap_std.as_deref())?;
            let told = told.clone();
            // The diagnostics are worth having without it.
            _watcher = watch_dependencies(&loaded.dir, move |now| {
                let _ = told.send(now);
            })
            .ok();
            let seen = seen.clone();
            _follower = shown::follow(&loaded.dir, move |now| {
                let _ = seen.send(now);
            })
            .ok();
            // The client's own spelling of the URI, unless the project is further up.
            let root_uri = if loaded.dir == dir {
                root_uri
            } else {
                project::uri_of_dir(&loaded.dir)
            };
            Workspace::with_std(&root_uri, loaded.files, loaded.std.files, loaded.std.uri)
                .map(|ws| ws.with_dependencies(loaded.dependencies))
                .map(|ws| ws.with_code(crate::code::for_preview(&loaded.dir)))
                .map(|ws| ws.with_releases(loaded.releases))
                .map(|ws| ws.with_date(date))
        }
        None => Workspace::new(&root_uri, Vec::new()),
    }
    .map_err(|e| ServerError::world(e))?;
    let wanted = params.initialization_options.as_ref().and_then(shown::configured);
    let workspace = workspace.with_context(wanted);
    server::run(
        &connection,
        workspace,
        &params.capabilities,
        &dependencies,
        &shown,
    )?;
    drop(connection);
    io_threads
        .join()
        .map_err(|e| ServerError::io("<stdio>".to_owned(), Inceptioned::new(e)))
}

/// The first workspace folder, else the (deprecated) root URI, else the current directory.
fn root_uri(params: &InitializeParams) -> Result<String, ServerError> {
    if let Some(folder) = params.workspace_folders.as_ref().and_then(|f| f.first()) {
        return Ok(folder.uri.as_str().to_owned());
    }
    #[expect(deprecated, reason = "older clients send only `root_uri`")]
    let root = params.root_uri.as_ref();
    if let Some(uri) = root {
        return Ok(uri.as_str().to_owned());
    }
    let dir = std::env::current_dir().map_err(|e| ServerError::io(".".to_owned(), Inceptioned::new(e)))?;
    Ok(project::uri_of_dir(&dir))
}
