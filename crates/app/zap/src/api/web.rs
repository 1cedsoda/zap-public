//! The web client served by the editor server itself (`zap edit --web`): the files of the `zap-web` bundle
//! next to the WebSocket, so there is one origin. The bundle is compiled in (feature `embed-web`, `build.rs`)
//! or read from a directory (`--ui DIR`, a development build).

use std::path::{Component, Path as FilePath, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};

use crate::api::login::Logins;

/// `POST` here answers new login links (a JSON array of URLs, [`Logins::links`]); for who has the owner token.
pub const LINKS_PATH: &str = "/api/login-links";

const INDEX: &str = "index.html";

#[cfg(feature = "embed-web")]
include!(concat!(env!("OUT_DIR"), "/web_client.rs"));
#[cfg(not(feature = "embed-web"))]
static EMBEDDED: &[(&str, &[u8])] = &[];

/// Where the files of the web client come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assets(Source);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Embedded,
    Dir(PathBuf),
}

impl Assets {
    /// The client compiled into this program; `None` when it was built without the feature `embed-web`.
    pub fn embedded() -> Option<Assets> {
        (!EMBEDDED.is_empty()).then_some(Assets(Source::Embedded))
    }

    /// The client in `dir`, read on every request, so a rebuild shows on reload; `None` when `dir` has no
    /// `index.html`.
    pub fn dir(dir: &FilePath) -> Option<Assets> {
        dir.join(INDEX)
            .is_file()
            .then(|| Assets(Source::Dir(dir.to_owned())))
    }

    fn read(&self, name: &str) -> Option<Bytes> {
        match &self.0 {
            Source::Embedded => EMBEDDED
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, bytes)| Bytes::from_static(bytes)),
            Source::Dir(dir) => {
                let inside = FilePath::new(name)
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)));
                if !inside {
                    return None;
                }
                std::fs::read(dir.join(name)).ok().map(Bytes::from)
            }
        }
    }

    /// trunk puts a content hash into every name but the index's.
    fn cache_control(&self, name: &str) -> &'static str {
        if self.0 == Source::Embedded && name != INDEX {
            "private, max-age=31536000, immutable"
        } else {
            "no-store"
        }
    }
}

/// The web client of one server and who is logged in to it.
#[derive(Debug)]
pub struct Web {
    pub assets: Assets,
    pub logins: Logins,
}

/// The routes of the web client: its files at `/` and [`LINKS_PATH`].
pub fn routes(web: Arc<Web>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/{*path}", get(file))
        .route(
            LINKS_PATH,
            post(links).layer(axum::middleware::from_fn(crate::api::participants::owner_only)),
        )
        .with_state(web)
}

async fn index(State(web): State<Arc<Web>>) -> Response {
    asset(web, INDEX.to_owned()).await
}

async fn file(State(web): State<Arc<Web>>, Path(path): Path<String>) -> Response {
    asset(web, path).await
}

async fn asset(web: Arc<Web>, name: String) -> Response {
    let kind = content_type(&name);
    let cache = web.assets.cache_control(&name);
    let read = tokio::task::spawn_blocking(move || web.assets.read(&name)).await;
    match read {
        Ok(Some(bytes)) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, cache),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::X_FRAME_OPTIONS, "DENY"),
                (header::REFERRER_POLICY, "no-referrer"),
            ],
            bytes,
        )
            .into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn links(State(web): State<Arc<Web>>) -> Response {
    match web.logins.links() {
        Ok(links) => ([(header::CACHE_CONTROL, "no-store")], Json(links)).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{error}\n")).into_response(),
    }
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map_or("", |(_, extension)| extension) {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}
