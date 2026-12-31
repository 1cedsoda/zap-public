use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use zs_model::Id;

use crate::services::part_world::PartWorld;
use crate::views::mentions::MentionPage;

/// The page of a number only a datasheet names, or the part it has become. A review or a look-up leads back
/// here, so this is also where a confirmed number turns into its part.
pub async fn show(world: Inject<PartWorld>, Params(id): Params<String>) -> laravel::Result<Result<Page, Redirect>> {
    let id = Id(id);
    let (part, page) = world.with(|engine| {
        let page = engine.mention(&id).map(|mention| MentionPage::new(engine, mention));
        (engine.part(&id).map(|part| part.id), page)
    })?;
    if let Some(part) = part {
        return Ok(Err(Redirect::to(format!("/parts/{part}"))));
    }
    let page = page.or_abort(404)?;

    Ok(Ok(inertia::render("Mentions/Show", props! { page })))
}

/// Asks the distributors for the number. One that lists it makes it a part.
pub async fn look_up(world: Inject<PartWorld>, Params(id): Params<String>) -> laravel::Result<Redirect> {
    let id = Id(id);
    let answer = world.with(|engine| engine.mention(&id).map(|_| engine.look_up(&id)))?;

    match answer.or_abort(404)? {
        Ok(found) => {
            if let Some(part) = found.part {
                inertia::flash("toast", format!("{} is a part now", found.mention.number))?;
                return Ok(Redirect::to(format!("/parts/{part}")));
            }
            inertia::flash("asked", found.asked)?;
        }
        Err(error) => invalid!(look_up => error),
    }

    Ok(Redirect::to(format!("/mentions/{id}")))
}
