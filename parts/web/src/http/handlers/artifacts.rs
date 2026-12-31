use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::models::User;
use crate::services::part_world::{PartWorld, artifact_hash, audience};

/// Kinds whose bytes are IR JSON a renderer can draw.
const DRAWABLE: [&str; 3] = ["footprint", "symbol", "body"];

pub async fn show(world: Inject<PartWorld>, auth: Auth<User>, Params(hash): Params<String>) -> laravel::Result<Page> {
    let audience = audience(auth.user().await?.as_ref());
    let hash = artifact_hash(&hash);
    let (artifact, lineage, bytes) = world.with(|engine| {
        let artifact = engine.artifact_for(&hash, &audience);
        let drawable = artifact
            .as_ref()
            .is_some_and(|artifact| DRAWABLE.contains(&artifact.kind.as_str()));
        let bytes = drawable.then(|| engine.artifact_bytes(&hash, &audience));
        (artifact, engine.lineage(&hash), bytes)
    })?;
    let artifact = artifact.or_abort(404)?;

    let (content, refusal) = match bytes {
        Some(Ok(bytes)) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(json) => (Some(json), None),
            Err(error) => (None, Some(format!("not IR JSON: {error}"))),
        },
        Some(Err(refusal)) => (None, Some(refusal)),
        None => (None, None),
    };

    Ok(inertia::render(
        "Artifacts/Show",
        props! { artifact, lineage, content, refusal },
    ))
}
