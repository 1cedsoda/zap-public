use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use zs_engine::view::{ArtifactView, BundleView};
use zs_model::{Hash, Id};

use crate::models::User;
use crate::services::part_world::{PartWorld, artifact_hash, ask, audience};
use crate::support::Outcome;

#[laravel::query]
pub struct DetailOptions {
    lineage: Option<String>,
}

/// Where the values and models of a part come from: claims, lineage, licences, and models compared.
pub async fn show(
    world: Inject<PartWorld>,
    auth: Auth<User>,
    Params(id): Params<String>,
    Query(options): Query<DetailOptions>,
) -> laravel::Result<Page> {
    let id = Id(id);
    let audience = audience(auth.user().await?.as_ref());
    let part = world.with(|engine| engine.part_for(&id, &audience))?.or_abort(404)?;

    let lineage_root = options
        .lineage
        .as_deref()
        .map(artifact_hash)
        .or_else(|| default_lineage_root(&part.artifacts));
    let lineage = match &lineage_root {
        Some(hash) => world.with(|engine| engine.artifact_for(hash, &audience).map(|_| engine.lineage(hash)))?,
        None => None,
    };

    Ok(inertia::render(
        "Parts/Details",
        props! {
            part,
            lineage,
            lineageRoot => lineage_root,
            bundle => inertia::defer(async move || -> laravel::Result<Outcome<BundleView>> {
                Ok(ask(move |engine| engine.bundle(&id, &audience)).await?.into())
            })
            .rescue(),
        },
    ))
}

/// What the lineage opens with: the drawing a reader most likely came for.
fn default_lineage_root(artifacts: &[ArtifactView]) -> Option<Hash> {
    ["footprint", "symbol", "body"]
        .iter()
        .find_map(|kind| artifacts.iter().find(|artifact| artifact.kind == *kind))
        .or_else(|| artifacts.first())
        .map(|artifact| artifact.hash.clone())
}
