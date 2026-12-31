use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::services::part_world::PartWorld;

pub async fn index(world: Inject<PartWorld>) -> laravel::Result<Page> {
    let conflicts = world.with(|engine| engine.conflicts())?;

    Ok(inertia::render("Conflicts/Index", props! { conflicts }))
}
