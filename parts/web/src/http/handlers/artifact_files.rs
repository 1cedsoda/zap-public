use laravel::auth::Auth;
use laravel::prelude::*;
use zs_engine::view::ArtifactView;

use crate::models::User;
use crate::services::part_world::{PartWorld, artifact_hash, audience};

#[laravel::query]
pub struct FileOptions {
    #[default]
    download: bool,
}

/// The bytes of an artifact, for downloads and for renderers that load files (3D models, page images).
pub async fn show(
    world: Inject<PartWorld>,
    auth: Auth<User>,
    Params(hash): Params<String>,
    Query(options): Query<FileOptions>,
) -> laravel::Result<Response> {
    let hash = artifact_hash(&hash);
    let audience = audience(auth.user().await?.as_ref());
    let (artifact, public, bytes) = world.with(|engine| {
        let artifact = engine.artifact_for(&hash, &audience);
        let bytes = artifact.as_ref().map(|_| engine.artifact_bytes(&hash, &audience));
        (artifact, engine.artifact(&hash).is_some(), bytes)
    })?;
    let artifact = artifact.or_abort(404)?;

    let bytes = match bytes.or_abort(404)? {
        Ok(bytes) => bytes,
        Err(refusal) => return Ok((StatusCode::FORBIDDEN, refusal).into_response()),
    };

    let media_type = if artifact.media_type.is_empty() {
        "application/octet-stream".to_owned()
    } else {
        artifact.media_type.clone()
    };
    // Content-addressed: the bytes behind a hash never change. A user's own file must not stay in a cache
    // that others share, nor in a browser after signing out.
    let caching = if public {
        "public, max-age=31536000, immutable"
    } else {
        "private, no-store"
    };
    let response = bytes
        .with_header("content-type", media_type)
        .with_header("cache-control", caching);

    if options.download {
        let disposition = format!("attachment; filename=\"{}\"", file_name(&artifact));
        return Ok(response.with_header("content-disposition", disposition));
    }

    Ok(response)
}

fn file_name(artifact: &ArtifactView) -> String {
    let extension = match artifact.media_type.as_str() {
        "application/pdf" => "pdf",
        "application/json" => "json",
        "model/step" | "application/step" => "step",
        "model/vrml" => "wrl",
        "model/gltf-binary" => "glb",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/svg+xml" => "svg",
        _ => "bin",
    };

    format!("{}-{}.{extension}", artifact.kind, artifact.hash.short())
}
