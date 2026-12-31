use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use zs_derive::{Answer, Reason};
use zs_model::{ArtifactKind, Id};

use crate::services::part_world::PartWorld;

/// The kinds a surface may ask `need` for; the rest are inputs the engine derives on the way.
const NEEDABLE: [ArtifactKind; 7] = [
    ArtifactKind::Footprint,
    ArtifactKind::Symbol,
    ArtifactKind::Body,
    ArtifactKind::PinMap,
    ArtifactKind::Package,
    ArtifactKind::Model3d,
    ArtifactKind::Document,
];

#[laravel::query]
pub struct NeedRequest {
    part: Option<String>,
    kind: Option<String>,
}

pub async fn show(world: Inject<PartWorld>, Query(request): Query<NeedRequest>) -> laravel::Result<Page> {
    let kinds: Vec<&str> = NEEDABLE.iter().map(|kind| kind.name()).collect();
    let goal = match (&request.part, request.kind.as_deref().and_then(ArtifactKind::parse)) {
        (Some(part), Some(kind)) if !part.is_empty() => Some((Id(part.clone()), kind)),
        _ => None,
    };

    let (answer, artifact, label) = match goal {
        Some((part, kind)) => world.with(|engine| {
            if let Some(mention) = engine.mention(&part) {
                let reasons = vec![Reason::new("", mention.answer().as_str())];
                return (Some(Answer::Impossible { reasons }), None, Some(mention.number));
            }
            let answer = engine.need(&part, kind);
            let artifact = answer.artifact().and_then(|hash| engine.artifact(hash));
            let label = engine.part(&part).map(|view| view.label);
            (Some(answer), artifact, label)
        })?,
        None => (None, None, None),
    };

    Ok(inertia::render(
        "Need/Show",
        props! { part => request.part, kind => request.kind, kinds, answer, artifact, label },
    ))
}
