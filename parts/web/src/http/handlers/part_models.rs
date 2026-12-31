use laravel::prelude::*;
use serde::Serialize;
use zs_model::{ArtifactKind, Id};

use crate::services::part_world::ask;
use crate::views::answer::{ModelAnswer, done};

#[laravel::input]
#[validate(anyone)]
pub struct MakeModel {
    #[validate(required, one_of(["symbol", "footprint", "body"]))]
    kind: String,
    /// Run one waiting job before asking again.
    #[serde(default)]
    work: bool,
}

#[derive(Serialize)]
pub struct Progress {
    #[serde(flatten)]
    answer: ModelAnswer,
    /// What was just finished, for the list of steps.
    finished: Vec<String>,
}

/// Asks for a missing model. While the answer is `working`, the page asks again with `work`, so every step
/// is one request and can be shown.
pub async fn store(Params(id): Params<String>, Valid(form): Valid<MakeModel>) -> laravel::Result<Json<Progress>> {
    let id = Id(id);
    let kind = ArtifactKind::parse(&form.kind).or_abort(422)?;

    let progress = ask(move |engine| {
        if let Some(mention) = engine.mention(&id) {
            return Some(Progress {
                finished: vec![],
                answer: ModelAnswer::mentioned(&mention),
            });
        }
        engine.part(&id)?;
        let jobs = if form.work { engine.work_for(&id, 1) } else { vec![] };
        let answer = engine.need(&id, kind);
        Some(Progress {
            finished: jobs.iter().map(done).collect(),
            answer: ModelAnswer::new(&form.kind, answer, engine.pin_proposal(&id).is_some()),
        })
    })
    .await?;

    Ok(Json(progress.or_abort(404)?))
}
